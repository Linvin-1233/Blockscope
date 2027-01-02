// The 96 bits index the (coverage, leaf) pairs written by drag_bins.
// A tile is either complete or ignored; overflow never drops geometry.
override TILED_CLUSTERS: bool = false;
var<private> tile_mask:vec3<u32>;
var<private> tile_base:u32;
var<private> tile_count:u32;

fn covered(at:u32, required:u32, z:u32)->u32 {
    let v=vec4(grid.words[at],grid.words[at+2u],grid.words[at+4u],grid.words[at+6u]);
    let keep=((v&vec4(required))==vec4(required)) & ((v>>vec4(16u))<=vec4(z));
    return dot(vec4<u32>(keep),vec4(1u,2u,4u,8u));
}

fn select_tile(xy:vec2<u32>, tail:u32, clip:f32)->bool {
    let tiles=(vec2<u32>(camera.size.xy)+7u)/8u;
    let first=(max(tiles,vec2(256u))-256u)/2u;
    let local=(xy>>vec2(3u))-first;
    let base=tail+grid.words[grid.size.w+62u];
    if(any(local>=vec2(256u)) || grid.words[base]!=0u){return false;}
    let tile=local.x+256u*local.y;
    let count=grid.words[base+1u+tile];
    if(count>96u){return false;}
    tile_base=base+65537u+192u*tile;
    tile_count=count;
    let required=(1u<<(xy.x&7u))|(256u<<(xy.y&7u));
    let z=u32(clamp(clip*16.+32768.,0.,65535.));
    // Keep the mixed pass's shorter batches. The opaque pipeline can issue
    // more independent coverage reads without the live transparency state.
    let batch=select(8u,16u,OPAQUE_BLOCKS);
    for(var i=0u;i<count;i+=batch){
        let at=tile_base+2u*i;
        var bits=covered(at,required,z)|(covered(at+8u,required,z)<<4u);
        if(OPAQUE_BLOCKS){
            bits|=(covered(at+16u,required,z)<<8u)|(covered(at+24u,required,z)<<12u);
        }
        tile_mask[i>>5u]|=bits<<(i&31u);
    }
    return true;
}

// The screen and depth masks only reject misses. Check the original slabs
// against the latest depth before doing any triangle work. Bits are consumed
// in increasing order, so stale slots in the final batch can never be used.
fn tile_leaf(end:u32, origin:vec3<f32>, inv:vec3<f32>, slack:vec3<f32>, clip:f32)->vec2<u32> {
    while(any(tile_mask!=vec3(0u))){
        let k=select(select(1u,2u,tile_mask.y==0u),0u,tile_mask.x!=0u);
        let slot=32u*k+firstTrailingBit(tile_mask[k]);
        tile_mask[k]&=tile_mask[k]-1u;
        if(slot>=tile_count){break;}
        let node=grid.words[tile_base+2u*slot+1u];
        let a=(triple(node)-origin-vec3(0.0005))*inv;
        let b=(triple(node+3u)-origin+vec3(0.0005))*inv;
        let near=min(a,b)-slack;
        let far=max(a,b)+slack;
        if(max(near.x,max(near.y,near.z))<=min(clip,min(far.x,min(far.y,far.z)))){
            return vec2(node+8u,grid.words[node+7u]&255u);
        }
    }
    return vec2(end,0u);
}
