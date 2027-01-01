// Canonical full cubes only (residency/cubes.rs). One word supplies all
// neighbour tests, including the four sets of three corner AO probes.
fn cube_probes(word: u32, indices: u32) -> vec4<u32> {
    let shift = (vec4(indices) >> vec4(0u,8u,16u,24u)) & vec4(31u);
    return (vec4(word) >> shift) & vec4(1u);
}

fn cube_light(word: u32, base: u32, st: vec2<f32>) -> f32 {
    let a = cube_probes(word, grid.words[base]);
    let b = cube_probes(word, grid.words[base+1u]);
    let c = cube_probes(word, grid.words[base+2u]);
    let level = select(vec4(3u)-a-b-c, vec4(0u), (a&b)!=vec4(0u));
    let low = select(vec4(ao_factor(0u)),vec4(ao_factor(1u)),level==vec4(1u));
    let high = select(vec4(ao_factor(2u)),vec4(1.),level==vec4(3u));
    let ao = select(low,high,level>=vec4(2u));
    return dot(ao,vec4(1.-max(st.x,st.y),max(0.,st.x-st.y),min(st.x,st.y),max(0.,st.y-st.x)));
}

// A single crossing can only hit the face it entered. At a tie, or when
// starting inside the grid, test all front faces in the original model
// order (-Y, +X, -Z, +Z, +Y, -X), retaining intersect's interval rules.
fn cube_hit(pos: vec3<f32>, dir: vec3<f32>, entry: vec3<bool>, word: u32,
            cell: vec3<i32>, limit: vec2<f32>) -> Hit {
    let facing = select(32u,2u,dir.x<0.) | select(1u,16u,dir.y<0.) | select(4u,8u,dir.z<0.);
    let crosses = select(select(12u,17u,entry.y),34u,entry.x);
    let unique = dot(vec3<u32>(entry),vec3(1u))==1u;
    var candidates = facing & select(63u,crosses,unique);
    var result = Hit(0u,limit.y,vec2(0.));
    loop {
        let face = firstTrailingBit(candidates);
        let x = (face==1u) | (face==5u);
        let y = (face==0u) | (face==4u);
        let origin = vec3((face==1u) | (face==3u), face==4u, (face==0u) | (face==3u) | (face==5u));
        let delta = pos-vec3<f32>(origin);
        let denom = select(select(dir.z,dir.y,y),dir.x,x);
        let valid = abs(denom)>1e-7;
        let t = -select(select(delta.z,delta.y,y),delta.x,x) / select(1.,denom,valid);
        let p = delta+dir*t;
        var st = select(p.yx,p.yz,x);
        st.y = select(st.y,-st.y,(face==3u) | (face==5u));
        st = select(st,vec2(select(p.z,-p.z,face==0u),p.x),y);
        let offset = select(select(9,3,y),1,x);
        let neighbor = u32(13+select(-offset,offset,denom<0.));
        let outside = any((st<vec2(-0.0000002)) | (st>vec2(1.0000002)));
        var visible=((word>>neighbor)&1u)==0u;
        if(TILED_CLUSTERS){
            // Mixed cubes retain direct model words, not packed AO stencils.
            let side=select(select(vec3(0,0,1),vec3(0,1,0),y),vec3(1,0,0),x);
            let other=voxel(cell+select(-side,side,denom<0.));
            visible=(other>>31u)==0u && (other&0xffffffu)!=(word&0xffffffu);
        }
        if (visible & valid & !outside & (t>=limit.x) & (t<result.t)) {
            var q=face+1u;
            var covered_face=true;
            if(TILED_CLUSTERS){
                q=grid.size.w+(word&0xffffffu)+104u+face*19u;
                let attr=grid.words[q+16u];
                covered_face=((attr>>16u)&3u)==0u || sample_face(q,attr,st).a>0.;
            }
            if(covered_face){
                result = Hit(q,t,st);
                if (t<=limit.x+0.00002) {break;}
            }
        }
        candidates &= candidates-1u;
        if (candidates==0u) {break;}
    }
    return result;
}

fn cube_color(hit: Hit, word: u32, pixel: vec2<f32>) -> vec4<f32> {
    let face = hit.q-1u;
    let st = hit.coords;
    let header = grid.size.w+1u+select(0u,65536u,SPARSE);
    let base = header+65u+face*4u;
    let q = header+2048u*65u+(word>>27u)*218u+104u+face*19u;
    let id = grid.words[q+16u]&65535u;
    let light = select(cube_light(word,base,st),1.,grid.words[q+18u]==0x18181818u);
    let shade = bitcast<f32>(grid.words[q+17u]);
    let uv = select(1.-st.yx,st.yx,(face==0u) | (face==4u));
    var color = unpack4x8unorm(grid.words[q+15u]);
    if (id<globals.texture_count) {
        let rect = rects[id];
        if (rect.w!=0u) {color *= navigation_sample(rect,uv);}
        else if (rect.z!=0u) {return sample_portal(rect,pixel);}
    }
    return vec4(color.rgb*shade*color.a*light,color.a);
}

fn cubes(pixel: vec2<f32>) -> vec4<f32> {
    let start = start_ray(vec4(pixel,0.,1.));
    if (!start.valid) {return vec4(0.);}
    let dir = camera.forward.xyz;
    let anchor = start.anchor;
    let residue = start.residue;
    let parallel = start.parallel;
    let inv = start.inv;
    let step = select(vec3(-1),vec3(1),dir>=vec3(0.));
    var cell = start.cell;
    var side = start.side;
    var travel = 0.;
    var word = 0u;
    var best = Hit(0u,0.,vec2(0.));
    var visits = 0u;
    if (!SPARSE) {
        // Jump across the empty halo. Classify transverse crossings using
        // the DDA boundary times, not floor(), including simultaneous axes.
        // Keep the original walk for an interior origin or a missed slab.
        let bound = select(vec3(1),vec3<i32>(grid.size.xyz)-1,step<vec3(0));
        let near = select((vec3<f32>(bound-anchor)-residue)*inv,vec3(-1e30),parallel);
        let t = max(near.x,max(near.y,near.z));
        let plane = round(residue+dir*t);
        let times = (plane-residue)*inv;
        let crossed = times<=vec3(t);
        let below = select(crossed,!crossed,dir>=vec3(0.));
        let transverse = anchor+vec3<i32>(plane)-vec3<i32>(below);
        let candidate = select(transverse,cell,parallel);
        let advance = (t>0.) & (t<2048.) & all(vec3<u32>(candidate)<grid.size.xyz);
        cell = select(cell,candidate,advance);
        side = select(side,!parallel & (times==vec3(t)),advance);
        travel = select(0.,t,advance);
    }
    loop {
        var next = vec3(0.);
        var end = 0.;
        loop {
            let c = vec3<u32>(cell);
            let offset = select(0u,bitcast<u32>(grid.base.w)+1u,SPARSE);
            word = grid.words[offset+c.x+grid.size.x*(c.y+grid.size.y*c.z)];
            if (SPARSE) {visits++;}
            if (SPARSE && word==1u) {
                // A skip marker denotes exactly the same empty tile or Y
                // range as the sparse directory. Preserve its tie handling
                // and charge one visit for the entire skip.
                let address = tile_at(c);
                let empty = (address>>31u)!=0u;
                let y = cell.y & 7;
                let bottom = i32(address & 7u);
                let top = i32((address>>3u) & 7u);
                let shift = vec3(0u,10u,20u) + select(vec3(0u),vec3(5u),dir>=vec3(0.));
                let runs = vec3<i32>((vec3(address)>>shift)&vec3(31u));
                let corner = (cell & vec3<i32>(-8)) + max(step,vec3<i32>(0))*8;
                var edge = corner + select(vec3<i32>(0),step*runs*8,empty);
                let toward = select((y > top),(y < bottom),step.y>0);
                let surface = (cell.y & -8) + select(top+1,bottom,step.y>0);
                edge.y = select(edge.y,surface,!empty & toward);
                let far_t = select((vec3<f32>(edge-anchor)-residue)*inv,vec3(1e30),parallel);
                travel = min(far_t.x,min(far_t.y,far_t.z));
                side = far_t == vec3(travel);
                let boundary = edge + min(step,vec3<i32>(0));
                word = 0u;
                if (any((vec3<u32>(boundary)>=grid.size.xyz) & side)) {break;}
                let plane = round(residue+dir*travel);
                let times = (plane-residue)*inv;
                let crossed = times<=vec3(travel);
                let below = select(crossed,!crossed,dir>=vec3(0.));
                let transverse = anchor+vec3<i32>(plane)-vec3<i32>(below);
                cell = select(select(transverse,cell,parallel),boundary,side);
                side |= !parallel & (times==vec3(travel));
                if (any(vec3<u32>(cell)>=grid.size.xyz)) {break;}
                continue;
            }
            next = boundary_times(cell,anchor,residue,step,inv,parallel);
            end = min(next.x,min(next.y,next.z));
            if (word!=0u) {break;}
            travel = end;
            side = next==vec3(end);
            cell += select(vec3(0),step,side);
            if (any(vec3<u32>(cell)>=grid.size.xyz)) {break;}
        }
        if (word==0u) {break;}
        best = cube_hit(vec3<f32>(anchor-cell)+residue,dir,side,word,cell,vec2(travel-0.00002,end+0.00002));
        if (best.q!=0u) {break;}
        travel = end;
        side = next==vec3(end);
        cell += select(vec3(0),step,side);
        if (any(vec3<u32>(cell)>=grid.size.xyz)) {break;}
    }
    // These walks are statically bounded to 1024 crossings. Charge the
    // same work as short dense or standard sparse, including missed rays.
    let span = u32(dot(abs(cell-start.cell),vec3(1)));
    _ = charge(select(span+4u,visits,SPARSE));
    if (best.q==0u) {return vec4(0.);}
    return cube_color(best,word,pixel);
}

@compute @workgroup_size(GROUP_X,GROUP_Y)
fn trace_cubes(@builtin(global_invocation_id) id: vec3<u32>) {
    let pixel = id.xy+vec2<u32>(camera.size.zw);
    if (any(pixel>=vec2<u32>(camera.size.xy))) {return;}
    let color = cubes(vec2<f32>(pixel)+0.5);
    store_pixel(pixel,floor(color*255.+0.5)/255.);
    if (all(id.xy==vec2(0u))) {complete();}
}
