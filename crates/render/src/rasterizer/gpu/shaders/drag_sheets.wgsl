// Compute coordinates and culling in the original face basis even for axis-
// aligned blocks: t at entry and t on the quad need not round the same way.
fn sheet_hit(q:u32, hidden_faces:u32, local:vec3<f32>, dir:vec3<f32>,
             lower:f32, upper:f32)->Hit {
    let normal=triple(q);
    let denom=dot(normal,dir);
    let delta=local-triple(q+3u);
    let t=-dot(delta,normal)/min(denom,-1e-7);
    let p=delta+dir*t;
    let st=vec2(dot(p,triple(q+6u)),dot(p,triple(q+9u)));
    let cull=(grid.words[q+16u]>>18u)&7u;
    let hidden=(hidden_faces&(1u<<cull))!=0u;
    let outside=any((st<vec2(-0.0000002)) | (st>vec2(1.0000002)));
    if ((denom>=-1e-7) | (t<lower) | (t>=upper) | hidden | outside) {
        return Hit();
    }
    return Hit(q,t,st);
}

struct PriorHit { t:f32, key:f32, pair:bool }

fn record_sheet(h:Hit, prior:PriorHit, color:vec4<f32>, key:f32)->PriorHit {
    // Near-coincident hits require the original re-entry epsilon. A reversed
    // tie needs geometric, not face enumeration, order.
    overflow=overflow | prior.pair | (abs(h.t-prior.t)<0.00008)
             | ((h.t<prior.t) & (key==prior.key));
    insert_layer(color,key);
    return PriorHit(h.t,key,prior.t>-1e30);
}

fn finish_sheets(found:bool, cell:vec3<i32>, first:vec3<i32>) {
    // At the original saturation boundary the opaque background can still
    // round a channel up by a byte. Recover that background by replaying.
    if (sealed && accum.a==1.-0x1p-24 && !found) {
        overflow=overflow | any(floor(accum*255.+0.5)!=floor((accum+0.0000002)*255.+0.5));
    }
    // Six units per composite and one for the former same-cell continuation.
    let span=u32(dot(abs(cell-first),vec3<i32>(1)));
    _=charge(sequence*7u+4u+span);
    if (!sealed) {accum+=(1.-accum.a)*held_color;}
}

// Both passes read the same nearest-only tile and cached corner levels.
// In particular an unlit face must not pick up a rounded dot of four ones.
fn sheet_color(h:Hit, ix:u32, shade_id:u32, sheet_keys:u32)->vec4<f32>{
    let q=h.q;
    let st=h.coords;
    let uv=uv_at(q+12u);
    let a=uv+st.x*(uv_at(q+13u)-uv)+st.y*(uv_at(q+14u)-uv);
    let pos=rects[grid.words[q+16u]&65535u].xy+(vec2<u32>(fract(a)*16.)&vec2(15u));
    let tex=textureLoad(atlas, vec2<i32>(pos),0);
    var light=1.;
    if (shade_id!=0u) {
        let ptr=sheet_keys+1024u+128u*shade_id+4u*ix;
        let ao=vec4(triple(ptr),bitcast<f32>(grid.words[ptr+3u]));
        let weights=vec4(1.-max(st.x,st.y),max(0.,st.x-st.y),min(st.x,st.y),max(0.,st.y-st.x));
        light=select(1.,dot(ao,weights),ao.x!=0.);
    }
    return vec4(tex.rgb*bitcast<f32>(grid.words[q+17u])*tex.a*light,tex.a);
}

// Fold directions into the positive octant. Edge coordinates remain small
// integers, so crossing times still use the original multiply, never an
// incrementally rounded reciprocal. A sentinel marks the first outside cell.
fn scan_cached_sheets(pixel:vec4<f32>, sheet_base:u32)->vec4<f32> {
    let start=start_ray(pixel);
    if (!start.valid) {return vec4(0.);}
    let dir=camera.forward.xyz;
    let step=select(vec3<i32>(-1),vec3<i32>(1),dir>=vec3(0.));
    let flip=vec3<f32>(step);
    let positive=max(step,vec3<i32>(0));
    let stride=grid.size.xy+2u;
    let global_step=vec3<u32>(step)*vec3(1u,stride.x,stride.x*stride.y);
    let shifts=vec3(0u,8u,16u)+select(vec3(0u),vec3(4u),dir<vec3(0.));
    // Keep parallel axes behind the first edge, including in the transverse
    // plane reconstruction below. Short grids cross at most 1024 planes.
    let origin=select(start.residue*flip,vec3(-4.),start.parallel);
    let inverse=select(abs(start.inv),vec3(1e20),start.parallel);
    // The front corner's depth only increases as the DDA advances. Every
    // admitted centroid is inside its unit cell. Leave slack for reciprocal
    // tangent reconstruction and f32 dot products on this <=1024-cell ray.
    let min_depth=dot(min(dir,vec3(0.)),vec3(1.))-0.001;
    let sheet_keys=grid.words[grid.size.w+47u];
    let sheet_mat=grid.words[grid.size.w+48u];
    let sheet_proj=grid.words[grid.size.w+49u];
    let first=vec3<u32>(start.cell);
    var index=sheet_base+first.x+stride.x*(first.y+stride.y*first.z);
    var edge=vec3<f32>(start.cell-start.anchor+positive)*flip;
    var side=start.side;
    var travel=0.;
    var found=false;
    var solid_color=vec4(0.);
    var mask=0u;
    var packed=grid.words[index];
    var prior=PriorHit(-1e30,1e30,false);
    var resumed=false;
    var repeats=0u;
    loop {
        while ((packed>>24u)==254u) {
            // Skip a proven empty box. At a transverse edge floor(pos) can
            // select the wrong side of a tie; test the nearest plane with the
            // same equation as DDA, including every exactly equal crossing.
            let border=edge+vec3<f32>((vec3(packed)>>shifts)&vec3(15u));
            let far_t=(border-origin)*inverse;
            travel=min(far_t.x,min(far_t.y,far_t.z));
            let plane=round(origin+abs(dir)*travel);
            let times=(plane-origin)*inverse;
            side=(times==vec3(travel)) & (plane>=edge);
            let newedge=clamp(plane+vec3<f32>(times<=vec3(travel)),edge,border+1.);
            index+=dot(vec3<u32>(newedge-edge),global_step);
            edge=newedge;
            packed=grid.words[index];
        }
        let next=(edge-origin)*inverse;
        let local=vec3<f32>(positive)-edge*flip+start.residue;
        // Finish a multi-face cell before testing the bound, so a near tie
        // or a reversed pair still requests exact re-entry.
        if (packed==0xffffffffu || (STREAM && (overflow || (sealed && min_depth-dot(local,dir)>committed && mask==0u)))) {
            break;
        }
        let exit_t=min(next.x,min(next.y,next.z));
        let next_side=next==vec3(exit_t);
        let next_index=index+dot(vec3<u32>(next_side),global_step);
        let next_packed=grid.words[next_index];
        let model=sheet_mat+(packed&0x3fffu);
        let shape=(packed>>14u)&15u;
        let faces=(packed>>18u)&63u;
        let shade_id=packed>>24u;
        cell_depth=travel;
        var water=Crossings();
        var side_face=0u;
        var sheet=Liquid();
        let entry=local+travel*dir;
        if (shade_id==255u) {
            let heights=select(0u,grid.words[grid.size.w+50u]+4u*shape,shape!=0u);
            let face=select(select(2u+u32(dir.z<0.),u32(dir.y<0.),side.y),4u+u32(dir.x<0.),side.x);
            let visible=((faces&(1u<<face))!=0u) & any(side);
            let top=(dir.y<0.) & ((faces&2u)!=0u) & (heights!=0u);
            if (visible | top) {
                if(STREAM){
                    let cell=start.anchor+vec3<i32>(edge*flip)-positive;
                    _=fluid(model,faces,face,visible,dir,entry,cell,heights,
                            exit_t-travel,dot(local,dir),start.enter+travel);
                }else{
                    side_face=face;
                    water=fluid_crossings(faces,face,visible,dir,entry,heights,exit_t-travel);
                }
            }
        } else {
            let axes=dot(vec3<u32>(side),vec3(1u,2u,4u));
            let axis_in=select(3u,firstTrailingBit(axes),countOneBits(axes)==1u);
            let base=sheet_proj+104u*shape;
            mask=select(mask,projected_mask(base,axis_in,projected_bins(local,dir)),mask==0u);
            if (!STREAM) {
                // Use the ordinary closest-hit and re-entry rules for every
                // rejected pixel, including coincident and reversed faces.
                let lower=select(travel-0.00002,travel,resumed);
                resumed=false;
                var best=Hit(0u,exit_t+0.00002,vec2(0.));
                var color=vec4(0.);
                var key=0.;
                while(mask!=0u){
                    let ix=firstTrailingBit(mask);
                    mask&=mask-1u;
                    let q=model+104u+ix*19u;
                    let h=sheet_hit(q,faces<<1u,local,dir,lower,best.t);
                    if(h.q==0u){continue;}
                    let candidate=sheet_color(h,ix,shade_id,sheet_keys);
                    if(((grid.words[q+16u]>>16u)&3u)==2u){
                        if(candidate.a==0.){continue;}
                        let tag=sheet_keys+64u*shape+2u*ix;
                        key=bitcast<f32>(grid.words[tag+u32(h.coords.x-h.coords.y>=-0x1p-24)])-dot(local,dir);
                    }
                    color=candidate;
                    best=h;
                    if(h.t<=lower+0.00002){break;}
                }
                mask=0u;
                if(best.q!=0u){
                    if(((grid.words[best.q+16u]>>16u)&3u)!=2u){
                        solid_color=color;
                        break;
                    }
                    sheet=Liquid(color,key);
                    if(best.t<exit_t-0.00003){
                        repeats++;
                        travel=max(best.t+0.00003,bitcast<f32>(bitcast<u32>(max(0.,best.t))+1u));
                        resumed=true;
                    }
                }
            }else if (mask!=0u) {
                let ix=firstTrailingBit(mask);
                let q=model+104u+ix*19u;
                mask&=mask-1u;
                let h=sheet_hit(q,faces<<1u,local,dir,travel-0.00002,exit_t+0.00002);
                if (h.q!=0u) {
                    let attributes=grid.words[q+16u];
                    let color=sheet_color(h,ix,shade_id,sheet_keys);
                    if (((attributes>>16u)&3u)!=2u) {
                        found=true;
                        solid_color=color;
                        overflow=overflow | (mask!=0u);
                        break;
                    }
                    if (color.a!=0.) {
                        let tag=sheet_keys+64u*shape+2u*ix;
                        let first=u32(h.coords.x-h.coords.y>=-0x1p-24);
                        let key=bitcast<f32>(grid.words[tag+first])-dot(local,dir);
                        prior=record_sheet(h,prior,color,key);
                    }
                }
            }
        }
        if(!STREAM){
            // A cached cell is either liquid or a model. Feed one sorter
            // instead of inlining the full replay window at both call sites.
            loop {
                if(water.hits!=0u){
                    let i=firstTrailingBit(water.hits);
                    water.hits&=water.hits-1u;
                    let at=entry+dir*crossing_time(water.times,i);
                    sheet=fluid_sample(model,select(1u,side_face,i==0u),water.heights,at,dir);
                    if(sheet.key == -1e30){break;}
                    sheet.key-=dot(local,dir);
                }
                if(sheet.color.a>0.){insert_layer(sheet.color,sheet.key);}
                if(water.hits==0u){break;}
            }
            if(resumed){continue;}
        }
        // One candidate per iteration: a ray crossing several panes can
        // shade its next hit alongside rays already in the next cell.
        let advance=mask==0u;
        travel=select(travel,exit_t,advance);
        side=select(side,next_side,advance);
        edge+=vec3<f32>(side & vec3(advance));
        index=select(index,next_index,advance);
        prior.t=select(prior.t,-1e30,advance);
        prior.pair=prior.pair && !advance;
        packed=select(packed,next_packed,advance);
    }
    let cell=start.anchor+vec3<i32>(edge*flip)-positive;
    if(!STREAM){
        _=charge(repeats+4u+u32(dot(abs(cell-start.cell),vec3<i32>(1))));
    }else{
        finish_sheets(found,cell,start.cell);
    }
    return solid_color;
}

@compute @workgroup_size(GROUP_X,GROUP_Y)
fn trace_sheet_replay(@builtin(global_invocation_id) id:vec3<u32>,
                      @builtin(num_workgroups) groups:vec3<u32>){
    let pixel=replay_target(id,groups);
    if(any(pixel>=vec2<u32>(camera.size.xy))){return;}
    var background=vec4(0.);
    loop {
        sequence=0u;
        overflow=false;
        background=scan_cached_sheets(vec4(vec2<f32>(pixel)+0.5,0.,1.),grid.words[grid.size.w+46u]);
        if(!charge(layers*6u)){break;}
        while(layers>0u){retire();}
        if(!overflow || accum.a>=1.-0x1p-24 || work>32768u){break;}
    }
    let color=accum+(1.-accum.a)*background;
    store_pixel(pixel,floor(color*255.+0.5)/255.);
}

// A short, dense stack with at most one face group per model, no overhangs
// or waterlogged solids. Visit each cell once, even for crossed panes.
fn scan_sheets(pixel:vec4<f32>)->vec4<f32> {
    let sheet_base=grid.words[grid.size.w+46u];
    if (CACHED_SHEETS) {return scan_cached_sheets(pixel,sheet_base);}
    let start=start_ray(pixel);
    if (!start.valid) {return vec4(0.);}
    let dir=camera.forward.xyz;
    let step=select(vec3<i32>(-1),vec3<i32>(1),dir>=vec3(0.));
    var cell=start.cell;
    var side=start.side;
    var next=boundary_times(cell,start.anchor,start.residue,step,start.inv,start.parallel);
    var travel=0.;
    var solid=Hit(0u,0.,vec2(0.));
    loop {
        // A hit and its triangle centroid lie in the same unit cell. Check
        // for reversals until even the nearest future key is safely behind.
        if (overflow || (sealed && travel>committed+2.)) {break;}
        var packed=voxel(cell);
        while (packed==0u) {
            travel=min(next.x,min(next.y,next.z));
            side=next==vec3(travel);
            cell+=select(vec3<i32>(0),step,side);
            if (any(vec3<u32>(cell)>=grid.size.xyz)) {break;}
            next=boundary_times(cell,start.anchor,start.residue,step,start.inv,start.parallel);
            packed=voxel(cell);
        }
        if (packed==0u) {break;}
        let exit_t=min(next.x,min(next.y,next.z));
        let local=vec3<f32>(start.anchor-cell)+start.residue;
        var word=packed;
        var heights=0u;
        if ((packed&0x1000000u)!=0u) {
            let row=row_address(packed);
            word=grid.words[row];
            heights=grid.words[row+2u];
        }
        let model=grid.size.w+(word&0xffffffu);
        let info=grid.words[model];
        if (info==0u) {
            let mask=(word>>25u)&63u;
            let face=select(select(2u+u32(dir.z<0.),u32(dir.y<0.),side.y),4u+u32(dir.x<0.),side.x);
            let visible=(mask&(1u<<face))!=0u && any(side);
            let top=dir.y<0. && (mask&2u)!=0u && heights!=0u;
            if (visible || top) {
                _=fluid(model,mask,face,visible,dir,local+travel*dir,cell,heights,
                        exit_t-travel,dot(local,dir),start.enter+travel);
            }
        } else {
            var axis_in=select(select(2u,1u,side.y),0u,side.x);
            if (dot(vec3<u32>(side),vec3(1u))!=1u) {axis_in=3u;}
            var mask=projected_mask(info>>4u,axis_in,projected_bins(local,dir));
            var prior=PriorHit(-1e30,1e30,false);
            while (mask!=0u) {
                let q=model+104u+firstTrailingBit(mask)*19u;
                mask&=mask-1u;
                let h=sheet_hit(q,(packed>>24u)&126u,local,dir,travel-0.00002,exit_t+0.00002);
                if (h.q==0u) {continue;}
                if (((grid.words[q+16u]>>16u)&3u)!=2u) {
                    // A second candidate might be closer than this opaque face.
                    solid=h;
                    overflow=overflow | (mask!=0u);
                    break;
                }
                let color=shade_hit(h,cell,pixel.xy);
                if (color.a==0.) {continue;}
                let key=glass_key(h,vec3(0),dir,h.coords.x-h.coords.y>=-0x1p-24)-dot(local,dir);
                prior=record_sheet(h,prior,color,key);
            }
            if (solid.q!=0u) {break;}
        }
        travel=exit_t;
        side=next==vec3(travel);
        cell+=select(vec3<i32>(0),step,side);
        if (any(vec3<u32>(cell)>=grid.size.xyz)) {break;}
        next=boundary_times(cell,start.anchor,start.residue,step,start.inv,start.parallel);
    }
    finish_sheets(solid.q!=0u,cell,start.cell);
    return shade_hit(solid,cell,pixel.xy);
}

@compute @workgroup_size(GROUP_X,GROUP_Y)
fn trace_sheets(@builtin(global_invocation_id) id:vec3<u32>) {
    let pixel=id.xy+vec2<u32>(camera.size.zw);
    if (any(pixel>=vec2<u32>(camera.size.xy))) {return;}
    let background=scan_sheets(vec4(vec2<f32>(pixel)+0.5,0.,1.));
    if (overflow) {
        enqueue_pixel(pixel);
        return;
    }
    let color=accum+(1.-accum.a)*background;
    store_pixel(pixel,floor(color*255.+0.5)/255.);
}
