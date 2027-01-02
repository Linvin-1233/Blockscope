// The nearest sampler only needs coverage until we know the winning face.
// Linear filtering still needs the actual four taps, including their alpha.
fn covers(q:u32, attributes:u32, st:vec2<f32>)->bool {
    if (!NEAREST_ONLY) {return sample_face(q,attributes,st).a>=0.5;}
    let uv=uv_at(q+12u);
    let tex=uv+st.x*(uv_at(q+13u)-uv)+st.y*(uv_at(q+14u)-uv);
    let px=vec2<u32>(fract(tex)*16.)&vec2(15u);
    let base=grid.words[grid.size.w+46u]+(attributes&65535u)*8u;
    return (grid.words[base+(px.y>>1u)]&(1u<<(px.x+((px.y&1u)<<4u))))!=0u;
}

// Consume one candidate per iteration. Rays on a complicated face can keep
// testing it while other lanes of the same warp advance to their next model.
fn scan_models(pixel:vec4<f32>)->vec4<f32> {
    let start=start_ray(pixel);
    if (!start.valid) {return vec4(0.);}
    let dir=camera.forward.xyz;
    let step=select(vec3<i32>(-1),vec3<i32>(1),dir>=vec3(0.));
    var cell=start.cell;
    var side=start.side;
    // Projected grids span at most 1024 planes. Advance only the exact
    // integer edge; recompute time from the original ray at every tie.
    let fstep=vec3<f32>(step);
    var edge=vec3<f32>(cell-start.anchor+max(step,vec3<i32>(0)));
    var next=select((edge-start.residue)*start.inv,vec3(1e30),start.parallel);
    var travel=0.;
    var solid=Hit();
    var word=0u;
    var links=0u;
    var low=0u;
    var high=0u;
    var faces=0u;
    var source=cell;
    var winner=cell;
    var earlier=false;
    var best=Hit();
    loop {
        if ((low|high)==0u) {
            var axis_in=4u;
            if (links==0u) {
                word=voxel(cell);
                while (word==0u) {
                    travel=min(next.x,min(next.y,next.z));
                    side=next==vec3(travel);
                    cell+=select(vec3<i32>(0),step,side);
                    if (any(vec3<u32>(cell)>=grid.size.xyz)) {break;}
                    edge+=vec3<f32>(side)*fstep;
                    next=select((edge-start.residue)*start.inv,vec3(1e30),start.parallel);
                    word=voxel(cell);
                }
                if (word==0u) {break;}
                axis_in=select(select(2u,1u,side.y),0u,side.x);
                if (dot(vec3<u32>(side),vec3(1u))!=1u) {axis_in=3u;}
                if ((word&0x1000000u)!=0u) {
                    let row=row_address(word);
                    links=grid.words[row+1u];
                    word=grid.words[row];
                }
                solid.t=min(next.x,min(next.y,next.z))+0.00002;
                earlier=false;
                source=cell;
                winner=cell;
            }
            // A linked air cell has no primary owner. Start with its first
            // overhang, keeping the Y/Z/X tie order of trace_blocks.
            if ((axis_in==4u) | (word==0u)) {
                let k=firstTrailingBit(links);
                links&=links-1u;
                source=cell+vec3<i32>(vec3(k%3u,k/3u%3u,k/9u))-vec3<i32>(1);
                earlier=dot(source-winner,vec3<i32>(1,25,5))<0;
                word=unpack_cell(voxel(source));
                axis_in=4u;
            }
            let model=grid.size.w+(word&0xffffffu);
            let info=grid.words[model];
            let count=info&15u;
            let bins=projected_bins(vec3<f32>(start.anchor-source)+start.residue,dir);
            low=projected_mask(info>>4u,axis_in,bins);
            if (count==2u) {high=projected_mask((info>>4u)+104u,axis_in,bins);}
            faces=model+19u+count*85u;
            best=Hit(0u,solid.t+select(0.,0.000002,solid.q!=0u),vec2(0.));
        }
        if ((low|high)!=0u) {
            let lower=travel-0.00002;
            let pos=vec3<f32>(start.anchor-source)+start.residue;
            // Slide the base once when the first group runs out. The same
            // cursor then consumes both masks in original face order.
            let upper=low==0u;
            low=select(low,high,upper);
            high=select(high,0u,upper);
            faces+=select(0u,32u*19u,upper);
            let i=firstTrailingBit(low);
            low&=low-1u;
            let q=faces+19u*i;
            let n=triple(q);
            let denom=dot(n,dir);
            let delta=pos-triple(q+3u);
            let t=-dot(delta,n)/min(denom,-1e-7);
            let behind=select(t>=best.t,t>best.t,earlier & (best.q==0u));
            let p=delta+dir*t;
            let st=vec2(dot(p,triple(q+6u)),dot(p,triple(q+9u)));
            let outside=any((st<vec2(-0.0000002)) | (st>vec2(1.0000002)));
            let attributes=grid.words[q+16u];
            let cull=(attributes>>18u)&7u;
            let hidden=(word&(0x1000000u<<cull)&0x7e000000u)!=0u;
            // Only surviving cutouts need a coverage fetch. Let opaque lanes
            // rejoin them for the hit update instead of nesting both tests.
            var rejected=(denom>=-1e-7) | behind | (t<lower) | outside | hidden;
            if (!rejected & (((attributes>>16u)&3u)==1u)) {
                rejected=!covers(q,attributes,st);
            }
            if (!rejected) {
                best=Hit(q,t,st);
                if (t<=lower+0.00002) {low=0u;high=0u;}
            }
            if ((low|high)!=0u) {continue;}
            if (best.q!=0u && (solid.q==0u || precedes(best,solid,source,winner,earlier))) {
                solid=best;
                winner=source;
            }
        }
        if (links!=0u) {continue;}
        if (solid.q!=0u) {cell=winner;break;}
        travel=min(next.x,min(next.y,next.z));
        side=next==vec3(travel);
        cell+=select(vec3<i32>(0),step,side);
        if (any(vec3<u32>(cell)>=grid.size.xyz)) {break;}
        edge+=vec3<f32>(side)*fstep;
        next=select((edge-start.residue)*start.inv,vec3(1e30),start.parallel);
    }
    _=charge(4u+u32(dot(abs(cell-start.cell),vec3<i32>(1))));
    return shade_hit(solid,cell,pixel.xy);
}

@compute @workgroup_size(GROUP_X,GROUP_Y)
fn trace_models(@builtin(global_invocation_id) id:vec3<u32>) {
    let pixel=id.xy+vec2<u32>(camera.size.zw);
    if (any(pixel>=vec2<u32>(camera.size.xy))) {return;}
    let color=scan_models(vec4(vec2<f32>(pixel)+0.5,0.,1.));
    store_pixel(pixel,floor(color*255.+0.5)/255.);
    if (all(id.xy==vec2(0u))) {complete();}
}
