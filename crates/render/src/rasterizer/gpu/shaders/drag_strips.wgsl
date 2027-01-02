// Orthographic screen columns share their horizontal projection. Fold each
// direction into the positive octant and sort prisms by rank x+z. A page
// holds 16 height and 16 subcell masks followed by eight prism descriptors.
// A steep view uses one coverage word per 32 ranks instead. This compact
// form also covers viewports wider than the full-resolution strip arena.
const STRIP_WIDTH=4096u;
const STRIP_WORDS=40u;
fn strip_pages()->u32 {return (grid.size.x+grid.size.z+7u)/8u;}
fn strip_base()->u32 {
    // Two guard pages bound descriptor prefetch at the final column.
    return arrayLength(&grid.words)-(STRIP_WIDTH*strip_pages()+2u)*STRIP_WORDS;
}
fn steep_view(dir:vec3<f32>)->bool {
    let axial=min(abs(dir.x),abs(dir.z))<0.03;
    return camera.size.x>f32(STRIP_WIDTH)
        || abs(dir.y)>select(1.65,0.98,axial)*max(abs(dir.x),abs(dir.z));
}

// Six conservative masks, one per incoming face direction. Height folds
// occupancy only, never the material. Negative elevation reverses the rows.
fn visible_rows(index:u32,dir:vec3<f32>)->u32 {
    let mask=(grid.words[index]>>select(0u,16u,dir.y<0.))
             | (grid.words[index+1u]>>select(0u,16u,dir.z<0.))
             | (grid.words[index+2u]>>select(0u,16u,dir.x<0.));
    let reverse=reverseBits(mask&65535u)>>16u;
    return select(mask&65535u,((reverse|(reverse<<16u))>>((16u-grid.size.y)&15u))&65535u,dir.y<0.);
}

// Shared surface program, then entry / shape visibility and three projected
// strip masks. The last four words of each surface are written per view.
const SURFACE_WORDS=18u;
// Shape zero holds eight octant masks and the first key offset per group.
const ENTRY_MASKS=32u*SURFACE_WORDS;
const FACE_BINS=ENTRY_MASKS+4u*512u;
const FIELD_WORDS=FACE_BINS+3u*512u;
fn field_base()->u32 {return strip_base()-FIELD_WORDS;}
