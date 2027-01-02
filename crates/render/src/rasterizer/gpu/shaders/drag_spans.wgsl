// Column fragments use the same local face basis, UV and centroid sort
// keys as the uncompressed model. Projection is conservative, not shading.
struct SpanFragment { hit:Hit, color:vec4<f32>, key:f32 }

fn span_fragment(q:u32, packed:u32, keys:u32, local:vec3<f32>, dir:vec3<f32>,
                 lower:f32, upper:f32)->SpanFragment {
    // The projected UV and both centroid depths are next to the basis.
    let tag=q+SURFACE_WORDS-4u;
    let op=grid.words[q+12u];
    let tile=(packed>>(op&7u))&127u;
    let shade=bitcast<f32>(grid.words[q+13u]);
    let ix=op>>3u;
    let normal=triple(q);
    let delta=local-triple(q+3u);
    let t=-dot(delta,normal)/min(dot(normal,dir),-1e-7);
    let p=delta+dir*t;
    let st=vec2(dot(p,triple(q+6u)),dot(p,triple(q+9u)));
    let uv=unpack2x16float(grid.words[tag+2u])+st.yx*unpack2x16float(grid.words[tag+3u]);
    let color=sheet_texel(st,uv,ix,packed>>24u,keys,tile,shade);
    let key=bitcast<f32>(grid.words[tag+u32(st.x-st.y>=-0x1p-24)])-dot(local,dir);
    // The raster is conservative. Confirm seams in the unrounded face basis.
    let outside=any((st<vec2(-0.0000002)) | (st>vec2(1.0000002)));
    let hit=Hit(select(q,0u,(t<lower) | (t>=upper) | outside),t,st);
    return SpanFragment(hit,color,key);
}

fn fragment_mask(field:u32,packed:u32,side:vec3<bool>,local:vec3<f32>,dir:vec3<f32>,
                 scale:vec3<f32>)->u32 {
    let bins=vec3<u32>(clamp(256.+cross(local-0.5,dir)*scale,vec3(0.),vec3(511.)));
    let events=grid.words[field+FACE_BINS+bins.x]
               &grid.words[field+FACE_BINS+512u+bins.y]
               &grid.words[field+FACE_BINS+1024u+bins.z];
    let axes=vec3<u32>(side);
    let entry=select(3u,dot(axes,vec3(0u,1u,2u)),dot(axes,vec3(1u))==1u);
    let shape=(packed>>14u)&7u;
    let hidden=(packed>>18u)&63u;
    let visible=grid.words[field+ENTRY_MASKS+512u*entry+64u*shape+hidden];
    return visible&events;
}

// Replay uses only emitted fragments, including clipped and coincident
// faces. It never follows neighbouring owners through the volume.
fn ordered_fragment(bits:u32, packed:u32, field:u32, keys:u32, local:vec3<f32>, dir:vec3<f32>,
                    travel:f32, end:f32)->SpanFragment {
    var lower=travel-0.00002;
    var best:SpanFragment;
    loop {
        var mask=bits;
        best=SpanFragment(Hit(0u,end+0.00002,vec2(0.)),vec4(0.),0.);
        while(mask!=0u){
            let q=field+SURFACE_WORDS*firstTrailingBit(mask);
            mask&=mask-1u;
            let f=span_fragment(q,packed,keys,local,dir,lower,best.hit.t);
            if(f.hit.q==0u || ((packed&0x20000u)!=0u && f.color.a==0.)){continue;}
            best=f;
            if(f.hit.t<=lower+0.00002){break;}
        }
        if(best.hit.q==0u || (packed&0x20000u)==0u){return best;}
        cell_depth=max(travel,lower);
        insert_layer(best.color,best.key);
        if(best.hit.t>=end-0.00003){break;}
        lower=max(best.hit.t+0.00003,bitcast<f32>(bitcast<u32>(max(0.,best.hit.t))+1u));
        _=charge(1u);
    }
    return SpanFragment();
}
// A page is sorted by rank and then by height; only same-owner face
// fragments can arrive out of sample order. Keep the two original sorters.
fn emit_fragment(cell:vec3<i32>, packed:u32, local:vec3<f32>, side:vec3<bool>, travel:f32,
                 end:f32, event_mask:u32, enter:f32)->SpanFragment {
    let dir=camera.forward.xyz;
    let hidden=(packed>>18u)&63u;
    let shape=(packed>>14u)&15u;
    let shade_id=packed>>24u;
    let field=field_base();
    let keys=grid.words[grid.size.w+47u];
    let owner=grid.words[grid.size.w+48u]+(packed&0x3fffu);
    if (!STREAM && retired_full && (shade_id==255u || (packed&0x20000u)!=0u)) {return SpanFragment();}
    cell_depth=travel;
    if (shade_id==255u) {
        let heights=select(0u,grid.words[grid.size.w+50u]+4u*shape,shape!=0u);
        let face=select(select(2u+u32(dir.z<0.),u32(dir.y<0.),side.y),4u+u32(dir.x<0.),side.x);
        let visible=((hidden&(1u<<face))!=0u) & any(side);
        let top=(dir.y<0.) & ((hidden&2u)!=0u) & (heights!=0u);
        if (visible | top) {
            let entry=local+travel*dir;
            if(STREAM){
                // The stream accepts one liquid contribution per cell. A
                // folded top or a second visible plane needs ordered replay.
                let water=fluid_crossings(hidden,face,visible,dir,entry,heights,end-travel);
                if(water.hits!=0u){
                    if(countOneBits(water.hits)>1u){
                        overflow=true;
                        return SpanFragment();
                    }
                    let i=firstTrailingBit(water.hits);
                    let at=entry+dir*crossing_time(water.times,i);
                    let sheet=fluid_sample(owner,select(1u,face,i==0u),water.heights,at,dir);
                    if(sheet.color.a>0.){insert_layer(sheet.color,sheet.key-dot(local,dir));}
                }
            }else{
                _=fluid(owner,hidden,face,visible,dir,entry,cell,heights,
                        end-travel,dot(local,dir),enter+travel);
            }
        }
    } else if(!STREAM) {
        return ordered_fragment(event_mask,packed,field,keys,local,dir,travel,end);
    }
    return SpanFragment();
}

// A steep or axial view uses a list of projected columns instead of a
// fractional shear. Intersect each slab once to obtain a whole interval
// of rows. The periodic mask emits only occupied levels in that interval.
fn polar_field(start:RayStart,col:u32)->vec4<f32> {
    let chart=strip_base()+col*((grid.size.x+grid.size.z+31u)/32u);
    let strips=field_base()-3u*grid.size.x*grid.size.z;
    let dir=camera.forward.xyz;
    let back=dir<vec3(0.);
    let step=select(vec3(1),vec3(-1),back);
    let origin=start.residue*vec3<f32>(step);
    let first=select(start.cell,vec3<i32>(grid.size.xyz)-1-start.cell,back);
    let anchor=select(start.anchor,vec3<i32>(grid.size.xyz)-start.anchor,back);
    let inv=abs(start.inv);
    let stride=grid.size.xy+2u;
    let pitch=vec3(1u,stride.x,stride.x*stride.y);
    let base=grid.words[grid.size.w+46u];
    let field=field_base();
    let scale=vec3(512.)/max(abs(dir.yzx)+abs(dir.zxy),vec3(1e-8));
    let begin=u32(first.x+first.z);
    let ymax=i32(grid.size.y)-1;
    let ceiling=select((f32(ymax+1-anchor.y)-origin.y)*inv.y,1e30,start.parallel.y);
    let reach=min(1024.,max(0.,ceiling)*(abs(dir.x)+abs(dir.z)));
    let cap=min(grid.size.x+grid.size.z-2u,begin+u32(reach)+3u);
    let fixed=all(start.parallel.xz);
    let stop=select(cap,begin,fixed);
    var background=vec4(0.);
    var found=false;
    var last=start.cell;
    let ratio=abs(dir.x)/max(abs(dir.x)+abs(dir.z),1e-8);
    let center=vec2<f32>(anchor.xz)+origin.xz;
    for (var page=begin/32u;page<=stop/32u;page++) {
        let ptr=chart+page;
        let left=max(begin,page*32u)-page*32u;
        let right=min(stop,page*32u+31u)-page*32u;
        var spans=select(grid.words[ptr],0xffffffffu,fixed)
                  & (0xffffffffu<<left) & (0xffffffffu>>(31u-right));
        while(spans!=0u){
            let bit=firstTrailingBit(spans);
            spans&=spans-1u;
            let rank=i32(32u*page+bit);
            let ix=i32(floor(center.x+ratio*(f32(rank)+1.-center.x-center.y)));
            var column=vec2(ix,rank-ix);
            // Correct the rounded centre-line owner with the exact edge times.
            if(start.parallel.x){column=vec2(first.x,rank-first.x);}
            if(start.parallel.z){column=vec2(rank-first.z,first.z);}
            if(!any(start.parallel.xz)){
                let a=vec2<f32>(column-anchor.xz)-origin.xz;
                let plane=a*inv.xz;
                let opposite=(a+1.)*inv.xz;
                if(plane.x>opposite.y){column+=vec2(-1,1);}
                if(plane.y>opposite.x){column+=vec2(1,-1);}
            }
            if(u32(rank)==begin){column=first.xz;}
            if(any(column<first.xz) || any(vec2<u32>(column)>=grid.size.xz)){continue;}
            let delta=vec2<f32>(column-anchor.xz);
            let near=select((delta-origin.xz)*inv.xz,vec2(-1e30),start.parallel.xz);
            let far=select((delta+1.-origin.xz)*inv.xz,vec2(1e30),start.parallel.xz);
            let lo=max(max(near.x,near.y),0.);
            let hi=min(min(far.x,far.y),ceiling);
            if(hi<lo && u32(rank)!=begin){continue;}
            let y0=f32(anchor.y)+origin.y;
            let lower=max(first.y,i32(floor(y0+lo*abs(dir.y)-0.001)));
            let upper=min(ymax,i32(floor(y0+hi*abs(dir.y)+0.001)));
            let xz=select(column,vec2<i32>(grid.size.xz)-1-column,back.xz);
            let mask=visible_rows(strips+3u*(u32(xz.x)+grid.size.x*u32(xz.y)),dir);
            for(var block=lower&~31;block<=upper;block+=32){
                let a=u32(max(lower-block,0));
                let b=u32(min(upper-block,31));
                var levels=(mask|(mask<<16u))&(0xffffffffu<<a)&(0xffffffffu>>(31u-b));
                while(levels!=0u){
                    let y=block+i32(firstTrailingBit(levels));
                    levels&=levels-1u;
                    let ry=f32(y-anchor.y);
                    let entry_y=select((ry-origin.y)*inv.y,-1e30,start.parallel.y);
                    let exit_y=select((ry+1.-origin.y)*inv.y,1e30,start.parallel.y);
                    let cell=vec3(xz.x,select(y,ymax-y,back.y),xz.y);
                    if(start.parallel.y && y!=first.y){continue;}
                    let front=vec3(near.x,entry_y,near.y);
                    let init=all(cell==start.cell);
                    let travel=select(max(front.x,max(front.y,front.z)),0.,init);
                    let end=min(hi,exit_y);
                    if(!init && end<=travel){continue;}
                    let packed=grid.words[base+dot(vec3<u32>(cell),pitch)];
                    if((packed>>24u)==254u){continue;}
                    last=cell;
                    let side=select(front==vec3(travel),start.side,init);
                    let local=start.residue-vec3<f32>(cell-start.anchor);
                    let bits=fragment_mask(field,packed,side,local,dir,scale);
                    let f=emit_fragment(cell,packed,local,side,travel,end,bits,start.enter);
                    if(retired_full && !needs_background()){
                        _=charge(4u+u32(dot(abs(last-start.cell),vec3<i32>(1))));
                        return vec4(0.);
                    }
                    if(f.hit.q!=0u){found=true;background=f.color;break;}
                }
                if(found){break;}
            }
            if(found){break;}
        }
        if(found){break;}
    }
    _=charge(4u+u32(dot(abs(last-start.cell),vec3<i32>(1))));
    return background;
}

fn descriptor(page:u32,bits:u32)->u32 {
    let slot=firstTrailingBit(bits|0x80000000u);
    return grid.words[page+32u+slot/4u]+((slot%4u)<<16u);
}

fn span_field(pixel:vec4<f32>)->vec4<f32>{
    let start=start_ray(pixel);
    if (!start.valid) {return vec4(0.);}
    let dir=camera.forward.xyz;
    if(!STREAM && steep_view(dir)){
        return polar_field(start,u32(pixel.x-camera.size.z));
    }
    let back=dir<vec3(0.);
    let flip=select(vec3(1.),vec3(-1.),back);
    let signed_step=vec3<i32>(flip);
    let stride=grid.size.xy+2u;
    let inverse=select(abs(start.inv),vec3(1e20),start.parallel);
    let folded=select(vec3<u32>(start.cell),grid.size.xyz-1u-vec3<u32>(start.cell),back);
    let anchor=select(start.anchor,vec3<i32>(grid.size.xyz)-start.anchor,back);
    // A parallel component never crosses a plane. Use the cell centre
    // for interval clipping only, not for shear or the exact local UV.
    let exact=start.residue*flip;
    let middle=vec3<f32>(vec3<i32>(folded)-anchor)+0.5;
    let origin=select(exact,middle,start.parallel);
    // A screen sample selects two bit planes in every projected page.
    // Floor splits the height intercept into a signed row and a phase.
    let slope=abs(dir.y)/(abs(dir.x)+abs(dir.z));
    let depth=f32(anchor.x+anchor.z)+exact.x+exact.z;
    let intercept=(f32(anchor.y)+origin.y)-depth*slope;
    let row=i32(floor(intercept));
    let phase=16u+min(15u,u32(fract(intercept)*16.));
    let min_depth=dot(min(dir,vec3(0.)),vec3(1.))-0.001;
    let base=grid.words[grid.size.w+46u];
    let keys=grid.words[grid.size.w+47u];
    let field=field_base();
    let scale=vec3(512.)/max(abs(dir.yzx)+abs(dir.zxy),vec3(1e-8));
    let first=folded.x+folded.z;
    let pitch=vec3(1u,stride.x,stride.x*stride.y);
    let low=u32(row)&15u;
    let speed=abs(dir);
    let final_address=vec3<f32>(grid.size.xyz)-vec3<f32>(anchor);
    let extent=(final_address-origin)*inverse;
    let max_t=min(extent.x,min(extent.y,extent.z));
    let cap=u32(max(f32(first),f32(anchor.x+anchor.z)+origin.x+origin.z+max_t*(speed.x+speed.z)+1.));
    let sheet=strip_base()+u32(pixel.x-camera.size.z)*strip_pages()*STRIP_WORDS;
    let anchor_base=base+dot(vec3<u32>(start.anchor-vec3<i32>(back)),pitch);
    let delta_pitch=vec3<u32>(signed_step)*pitch;
    let stop=sheet+(min(grid.size.x+grid.size.z+7u,cap+8u)/8u)*STRIP_WORDS;
    var page=sheet+(first/8u)*STRIP_WORDS;
    var fragments=grid.words[page+low]&grid.words[page+phase]&(0xffffffffu<<(4u*(first%8u)));
    var found=false;
    var background=vec4(0.);
    var last=start.cell;
    var pending=0u;
    var prior=PriorHit(-1e30,1e30,false);
    // Prefetch the next mask and descriptor while shading this fragment.
    // A page can be empty, but no voxel neighbours are followed to find it.
    var ahead=grid.words[page+STRIP_WORDS+low]&grid.words[page+STRIP_WORDS+phase];
    var token=descriptor(page,fragments);
    loop {
        let page1=page+STRIP_WORDS;
        let remaining=fragments&(fragments-1u);
        let next_page=remaining==0u;
        let next_bits=select(remaining,ahead,next_page);
        let next_start=select(page,page1,next_page);
        let next_ahead=grid.words[next_start+STRIP_WORDS+low]&grid.words[next_start+STRIP_WORDS+phase];
        let next_token=descriptor(next_start,next_bits);
        let address=vec3<i32>(vec3(token,token>>16u,token>>8u)&vec3(255u,1023u,255u))+vec3(0,row,0);
        var delta=address-anchor;
        let corner=vec2<f32>(delta.xz+vec2(0,1))-origin.xz;
        let clock=corner*inverse.xz;
        let other=((token&0x40000000u)!=0u) & (clock.x>clock.y);
        delta+=select(vec3(0),vec3(-1,0,1),other);
        let rel=delta*signed_step-vec3<i32>(back);
        let cell=start.anchor+rel;
        let inside=(fragments!=0u) & (u32(address.y)<grid.size.y);
        let index=anchor_base+dot(vec3<u32>(delta),delta_pitch);
        let packed=grid.words[select(0u,index,inside)];
        let near=(vec3<f32>(delta)-origin)*inverse;
        let far=(vec3<f32>(delta)+1.-origin)*inverse;
        let front=max(near.x,max(near.y,near.z));
        let end=min(far.x,min(far.y,far.z));
        let init=all(cell==start.cell);
        let travel=select(front,0.,init);
        let side=select(near==vec3(front),start.side,init);
        let local=start.residue-vec3<f32>(rel);
        let bits=fragment_mask(field,packed,side,local,dir,scale);
        let shade_id=packed>>24u;
        let done=sealed & (min_depth-dot(local,dir)>committed) & (pending==0u);
        let finished=done && !needs_background();
        let valid=inside & ((end>front & (front>=0.)) | init);
        if(STREAM && (overflow || (valid && finished))){break;}
        last=select(last,cell,valid);
        if(!STREAM || shade_id==255u){
            if(valid && shade_id!=254u){
                let surface=emit_fragment(cell,packed,local,side,travel,end,bits,start.enter);
                if(surface.hit.q!=0u){background=surface.color;found=true;break;}
            }
        }else{
            pending=select(pending,select(0u,bits,valid & (shade_id<254u)),pending==0u);
            if (pending!=0u) {
                let slot=firstTrailingBit(pending);
                pending&=pending-1u;
                let q=field+SURFACE_WORDS*slot;
                let frag=span_fragment(q,packed,keys,local,dir,travel-0.00002,end+0.00002);
                if (frag.hit.q!=0u) {
                    if ((packed&0x20000u)==0u) {
                        found=true;
                        background=frag.color;
                        overflow=overflow | (pending!=0u);
                        break;
                    }
                    if (frag.color.a!=0.) {
                        prior=record_sheet(frag.hit,prior,frag.color,frag.key);
                    }
                }
            }
        }
        let advance=pending==0u;
        fragments=select(fragments,next_bits,advance);
        page=select(page,next_start,advance);
        token=select(token,next_token,advance);
        ahead=select(ahead,next_ahead,advance);
        prior.t=select(prior.t,-1e30,advance);
        prior.pair=prior.pair & !advance;
        if(page>=stop){break;}
    }
    if(STREAM){finish_sheets(found,last,start.cell);}
    else{_=charge(4u+u32(dot(abs(last-start.cell),vec3<i32>(1))));}
    return background;
}
