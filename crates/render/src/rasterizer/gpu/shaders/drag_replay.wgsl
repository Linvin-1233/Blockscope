// An orthographic ray usually encounters sheets in centroid order. Restart
// only exceptions with the normal stable sorter, never with partial colour.
struct Replay { count: atomic<u32>, pixels: array<u32> };
@group(2) @binding(3) var<storage, read_write> replay: Replay;

fn enqueue_pixel(pixel:vec2<u32>) {
    let i = atomicAdd(&replay.count,1u);
    if (i < arrayLength(&replay.pixels)) {
        replay.pixels[i] = pixel.x + pixel.y*u32(camera.size.x);
    }
}

@compute @workgroup_size(GROUP_X,GROUP_Y)
fn trace_ordered(@builtin(global_invocation_id) id: vec3<u32>) {
    let pixel = id.xy + vec2<u32>(camera.size.zw);
    if (any(pixel >= vec2<u32>(camera.size.xy))) { return; }
    ordered = true;
    let background = trace_blocks(vec4(vec2<f32>(pixel)+0.5,0.,1.));
    if (sequence > 4u) {
        enqueue_pixel(pixel);
        return;
    }
    let color = accum + (1.-accum.a)*background;
    store_pixel(pixel, floor(color*255.+0.5)/255.);
}

// Save the opaque hit as raw floats, not RGBA8. An exception now needs
// just the block sorter. If the bounded queue fills, request narrower
// bands through the existing GPU work-budget protocol.
const CLIP_WORDS=6u;
var<private> replay_front:vec4<f32>;
var<private> replay_clip:f32;
fn enqueue_clip(pixel:vec2<u32>, front:vec4<f32>){
    let i=atomicAdd(&replay.count,1u)*CLIP_WORDS;
    if(i+CLIP_WORDS>arrayLength(&replay.pixels)){
        atomicOr(&status,0x4000002u);
        return;
    }
    replay.pixels[i]=pixel.x+pixel.y*u32(camera.size.x);
    replay.pixels[i+1u]=bitcast<u32>(depth_limit);
    replay.pixels[i+2u]=bitcast<u32>(front.x);
    replay.pixels[i+3u]=bitcast<u32>(front.y);
    replay.pixels[i+4u]=bitcast<u32>(front.z);
    replay.pixels[i+5u]=bitcast<u32>(front.w);
}

fn finish_surface(pixel:vec2<u32>, center:vec2<f32>, back:vec4<f32>,painted:bool){
    let clip=depth_limit;
    let roots=pair(grid.size.w+46u);
    let front=detail_tree(center,roots.x,roots.y,false);
    let closer=depth_limit<clip;
    if(sequence>1u || (!closer && front.a>0.) ||
       (closer && sequence!=0u && abs(surface_depth-depth_limit)<0.0002)){
        enqueue_clip(pixel,front);
        return;
    }
    if(painted && !closer){count_pixel();return;}
    let background=select(back,front,closer);
    let sheet=select(accum,vec4(0.),closer && surface_depth>depth_limit);
    let color=sheet+(1.-sheet.a)*background;
    store_pixel(pixel,floor(color*255.+0.5)/255.);
}

fn replay_target(id:vec3<u32>, groups:vec3<u32>)->vec2<u32> {
    if (all(id.xy==vec2(0u))) { complete(); }
    var pixel = id.xy + vec2<u32>(camera.size.zw);
    let count = atomicLoad(&replay.count);
    if(PRECLIPPED){
        let index=id.x+id.y*groups.x*GROUP_X;
        let i=CLIP_WORDS*index;
        if(index>=count || i+CLIP_WORDS>arrayLength(&replay.pixels)){return vec2(0xffffffffu);}
        let p=replay.pixels[i];
        let width=u32(camera.size.x);
        replay_clip=bitcast<f32>(replay.pixels[i+1u]);
        replay_front=bitcast<vec4<f32>>(vec4(replay.pixels[i+2u],replay.pixels[i+3u],
                                            replay.pixels[i+4u],replay.pixels[i+5u]));
        return vec2(p%width,p/width);
    }
    // Never truncate the work list. If it filled up, every invocation
    // overwrites its own pixel, including those outside the queue.
    if (count <= arrayLength(&replay.pixels)) {
        let i = id.x + id.y*groups.x*GROUP_X;
        if (i >= count) { return vec2(0xffffffffu); }
        let p = replay.pixels[i];
        let width = u32(camera.size.x);
        pixel = vec2(p%width,p/width);
    }
    return pixel;
}

@compute @workgroup_size(GROUP_X,GROUP_Y)
fn trace_replay(@builtin(global_invocation_id) id: vec3<u32>,
                @builtin(num_workgroups) groups: vec3<u32>) {
    let pixel=replay_target(id,groups);
    if(any(pixel>=vec2<u32>(camera.size.xy))){return;}
    store_pixel(pixel, ray(vec4(vec2<f32>(pixel)+0.5,0.,1.)));
}
