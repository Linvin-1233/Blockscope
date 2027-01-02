fn entry_word(i: u32) -> vec3<u32> {
    return vec3(grid.words[i],grid.words[i+1u],grid.words[i+2u]);
}

// Re-evaluate each boundary from the original ray. Adding a rounded
// reciprocal once per cell can move the interval past a distant face.
fn boundary_times(cell:vec3<i32>, anchor:vec3<i32>, residue:vec3<f32>,
                  step:vec3<i32>, inv:vec3<f32>, parallel:vec3<bool>) -> vec3<f32> {
    let edge = cell - anchor + max(step,vec3<i32>(0));
    return select((vec3<f32>(edge) - residue) * inv, vec3(1e30), parallel);
}

struct AirExit { edge:vec3<f32>, side:vec3<bool>, travel:f32 }

// Fold the ray into the positive octant. Only short grids (<=1024 planes)
// use these boxes. At a transverse edge floor(pos) can choose the wrong side
// of a tie; compare the nearest plane with the original DDA time instead.
fn leave_air(edge:vec3<f32>, runs:vec3<u32>, origin:vec3<f32>,
             inverse:vec3<f32>, dir:vec3<f32>)->AirExit {
    let border=edge+vec3<f32>(runs);
    let far_t=(border-origin)*inverse;
    let travel=min(far_t.x,min(far_t.y,far_t.z));
    let plane=round(origin+abs(dir)*travel);
    let times=(plane-origin)*inverse;
    let side=(times==vec3(travel)) & (plane>=edge);
    let next=clamp(plane+vec3<f32>(times<=vec3(travel)),edge,border+1.);
    return AirExit(next,side,travel);
}

struct RayStart {
    valid: bool, enter: f32, cell: vec3<i32>, anchor: vec3<i32>, residue: vec3<f32>,
    inv: vec3<f32>, parallel: vec3<bool>, side: vec3<bool>
}

fn start_ray(pixel: vec4<f32>) -> RayStart {
    let plane = (pixel.xy - camera.size.xy * 0.5) / camera.right.w;
    var pos = camera.center.xyz - grid.base.xyz + plane.x * camera.right.xyz - plane.y * camera.up.xyz;
    if (OVERVIEW) {pos /= grid.base.w;}
    let size = vec3<f32>(grid.size.xyz);
    let dir = camera.forward.xyz;
    let parallel = abs(dir) < vec3(1e-8);
    if (any(parallel & ((pos < vec3(0.)) | (pos >= size)))) { return RayStart(); }
    let inv = 1. / select(dir, vec3(1.), parallel);
    let a = -pos * inv;
    let b = (size - pos) * inv;
    let near = select(min(a,b), vec3(-1e30), parallel);
    let far = select(max(a,b), vec3(1e30), parallel);
    let entry_plane = max(near.x, max(near.y, near.z));
    let enter = max(entry_plane, camera.center.w);
    if (enter >= min(far.x, min(far.y, far.z))) { return RayStart(); }
    block_entry=enter;
    // Keep the original entry for depth ties and transparent sorting. A
    // lone block need not make every entity ray walk the entire air grid.
    if(DETAILS && !SPARSE && !CLUSTERS){
        let bounds=bitcast<u32>(grid.base.w)+1u;
        let lo=triple(bounds)-pos;
        let hi=triple(bounds+3u)-pos;
        let l=lo*inv;
        let h=hi*inv;
        let n=select(min(l,h),vec3(-1e30),parallel);
        let f=select(max(l,h),vec3(1e30),parallel);
        if(any(parallel & ((lo>vec3(0.)) | (hi<vec3(0.)))) ||
           max(n.x,max(n.y,n.z))>min(f.x,min(f.y,f.z))){return RayStart();}
    }
    let origin = pos + dir * enter;
    var cell = vec3<i32>(clamp(floor(origin), vec3(0.), size - 1.));
    var anchor = vec3<i32>(0);
    var residue = origin;
    if (!OVERVIEW) {
        let ax = select(select(2u,1u,near.y==enter),0u,near.x==enter);
        let ptr=grid.size.w+1u+select(0u,65536u,SPARSE)+15u*ax;
        let xy=vec2<u32>(pixel.xy);
        let fixed_point=entry_word(ptr)+entry_word(ptr+3u)*(xy.x&63u)+entry_word(ptr+6u)*(xy.y&63u)
            +entry_word(ptr+9u)*(xy.x>>6u)+entry_word(ptr+12u)*(xy.y>>6u);
        residue=vec3<f32>(bitcast<vec3<i32>>(fixed_point))*(1./4294967296.);
        // The target plane has no box-face coefficients. Use its own
        // subcell position with the same grid setup as a box entry.
        if (!DETAILS) { residue=select(residue, fract(origin), enter>entry_plane); }
        anchor=vec3<i32>(round(origin-residue));
        cell=vec3<i32>(clamp(vec3<f32>(anchor)+floor(residue),vec3(0.),size-1.));
    }
    return RayStart(true,enter,cell,anchor,residue,inv,parallel,near==vec3(enter));
}
