// Pack integer cell coordinates, not a second copy of the face's origin.
// Work saturates at 32769. The second glass hit forces replay, so only a
// single sheet needs unrounded color and depth. Stale planes are never read.
@group(2) @binding(4) var<storage, read_write> surfaces:array<vec4<u32>>;
var<immediate> band:vec2<u32>;

fn surface_pixel(id:vec2<u32>)->vec2<u32>{
    return id+band*vec2(GROUP_X,GROUP_Y)+vec2<u32>(camera.size.zw);
}

// The dense grid has at most 2^24 cells. Even rounding each axis up
// to the next bit takes at most 27 bits, without integer division.
fn cell_bits()->vec2<u32>{
    return firstLeadingBit(grid.size.xy)+vec2(1u);
}

@compute @workgroup_size(GROUP_X,GROUP_Y)
fn trace_surface(@builtin(global_invocation_id) id:vec3<u32>, @builtin(num_workgroups) groups:vec3<u32>){
    let pixel=surface_pixel(id.xy);
    if(any(pixel>=vec2<u32>(camera.size.xy))){return;}
    let i=id.x+id.y*groups.x*GROUP_X;
    let stride=arrayLength(&surfaces)/3u;
    depth_limit=1e30;
    let back=cluster_blocks(vec4(vec2<f32>(pixel)+0.5,0.,1.));
    let cell=vec3<u32>(clip_owner);
    let bits=cell_bits();
    let owner=cell.x|((cell.y|(cell.z<<bits.y))<<bits.x);
    let flags=select(sequence,u32(back.a!=0.),OPAQUE_BLOCKS);
    surfaces[i]=vec4(work|(flags<<16u),clip_face,bitcast<u32>(depth_limit),owner);
    if(!OPAQUE_BLOCKS && sequence==1u){
        surfaces[i+stride].x=bitcast<u32>(surface_depth);
        surfaces[i+2u*stride]=bitcast<vec4<u32>>(accum);
    }
    // A block winner is already final. Never read back a rounded color:
    // a nearer entity or an exception replaces the whole pixel from floats.
    let color=accum+(1.-accum.a)*back;
    write_pixel(pixel,floor(color*255.+0.5)/255.);
}

@compute @workgroup_size(GROUP_X,GROUP_Y)
fn resolve_surface(@builtin(global_invocation_id) id:vec3<u32>, @builtin(num_workgroups) groups:vec3<u32>){
    let pixel=surface_pixel(id.xy);
    if(any(pixel>=vec2<u32>(camera.size.xy))){return;}
    let i=id.x+id.y*groups.x*GROUP_X;
    let stride=arrayLength(&surfaces)/3u;
    let state=surfaces[i];
    work=state.x&65535u;
    depth_limit=bitcast<f32>(state.z);
    var back=vec4(0.);
    if(depth_limit<1e30){
        let bits=cell_bits();
        let yz=state.w>>bits.x;
        let cell=vec3(state.w&((1u<<bits.x)-1u),yz&((1u<<bits.y)-1u),yz>>bits.y);
        clip_point=grid.base.xyz+vec3<f32>(cell)+triple(state.y+3u);
        clip_normal=triple(state.y);
    }
    if(OPAQUE_BLOCKS){
        back.a=f32(state.x>>16u);
        if(i==0u && all(band==vec2(0u))){complete();}
    }else{
        sequence=state.x>>16u;
        if(sequence==1u){
            accum=bitcast<vec4<f32>>(surfaces[i+2u*stride]);
            surface_depth=bitcast<f32>(surfaces[i+stride].x);
        }
    }
    finish_surface(pixel,vec2<f32>(pixel)+0.5,back,true);
}
