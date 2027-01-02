// An immutable preorder tree and its leaf addresses precede a GPU-only
// scratch range. The following dispatch reads the completed lists as u32s.
struct Grid { base:vec4<f32>, size:vec4<u32>, words:array<atomic<u32>> };
struct Camera {
    right:vec4<f32>, up:vec4<f32>, forward:vec4<f32>, center:vec4<f32>, size:vec4<f32>
};
@group(0) @binding(0) var<storage, read_write> grid:Grid;
@group(0) @binding(1) var<uniform> camera:Camera;

fn bounds_at(i:u32)->vec3<f32> {
    return bitcast<vec3<f32>>(vec3(atomicLoad(&grid.words[i]),atomicLoad(&grid.words[i+1u]),
                                   atomicLoad(&grid.words[i+2u])));
}

@compute @workgroup_size(128)
fn bin_leaves(@builtin(global_invocation_id) id:vec3<u32>) {
    let count=atomicLoad(&grid.words[grid.size.w+62u]);
    if(id.x>=count){return;}
    let tail=atomicLoad(&grid.words[grid.size.w+47u]);
    let base=tail+count;
    let node=atomicLoad(&grid.words[tail+id.x]);
    let low=bounds_at(node);
    let high=bounds_at(node+3u);
    let mid=(low+high)*0.5-camera.center.xyz;
    // Cover the padded ray box, basis roundoff and subpixel cancellation.
    // Outside this precision envelope, invalidate the whole table, not a ray.
    if(any(max(abs(low),abs(high))>vec3(1024.)) || any(abs(camera.center.xyz)>vec3(1024.))){
        atomicStore(&grid.words[base],1u);
        return;
    }
    let radius=(high-low)*0.5+vec3(0.008);
    let center=camera.size.xy*0.5+camera.right.w*vec2(dot(mid,camera.right.xyz),-dot(mid,camera.up.xyz));
    let extent=camera.right.w*vec2(dot(radius,abs(camera.right.xyz)),dot(radius,abs(camera.up.xyz)))+vec2(0.01);
    let a=max(vec2(0),vec2<i32>(ceil(center-extent-0.5)));
    let b=min(vec2<i32>(camera.size.xy)-1,vec2<i32>(floor(center+extent-0.5)));
    if(any(a>b)){return;}
    let tiles=(vec2<u32>(camera.size.xy)+7u)/8u;
    let first=(max(tiles,vec2(256u))-256u)/2u;
    let start=max(first,vec2<u32>(a)>>vec2(3u));
    let end=min(first+255u,vec2<u32>(b)>>vec2(3u));
    if(any(start>end)){return;}
    // Keep projection work bounded at extreme zoom. Such views generally
    // have few leaves per ray and can use the original tree directly.
    if(any(end-start>vec2(7u))){atomicStore(&grid.words[base],1u);return;}
    let near=dot(mid,camera.forward.xyz)-dot(radius,abs(camera.forward.xyz));
    let depth=u32(clamp(near*16.+32768.,0.,65535.))<<16u;
    for(var y=start.y;y<=end.y;y++){
        let y0=u32(max(0,a.y-i32(y*8u)));
        let y1=u32(min(7,b.y-i32(y*8u)));
        let rows=(255u<<y0)&(255u>>(7u-y1));
        for(var x=start.x;x<=end.x;x++){
            let x0=u32(max(0,a.x-i32(x*8u)));
            let x1=u32(min(7,b.x-i32(x*8u)));
            let cols=(255u<<x0)&(255u>>(7u-x1));
            let tile=x-first.x+256u*(y-first.y);
            let slot=atomicAdd(&grid.words[base+1u+tile],1u);
            if(slot<96u){
                let at=base+65537u+2u*(tile*96u+slot);
                atomicStore(&grid.words[at],depth|(rows<<8u)|cols);
                atomicStore(&grid.words[at+1u],node);
            }
        }
    }
}
