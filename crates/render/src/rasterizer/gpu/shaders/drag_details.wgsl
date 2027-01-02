// World-space BVH shares the block ray and the translucent cursor. Bounds
// include every orientation of a billboard; only the leaf needs its basis.
override DETAILS: bool = false;
var<private> depth_limit: f32;
var<private> clip_normal: vec3<f32>;
var<private> clip_point: vec3<f32>;
var<private> sort_origin: vec3<f32>;
var<private> block_entry: f32;
var<private> sample_order: bool;
var<private> restart: bool;

fn billboard_frame(mode:u32, angle:vec2<f32>) -> mat3x3<f32> {
    var right=camera.right.xyz;
    var up=camera.up.xyz;
    if(mode==2u){
        up=vec3(-right.z*angle.x,angle.y,right.x*angle.x);
    }else if(mode==3u){
        right=vec3(angle.y,0.,angle.x);
        up=vec3(-right.z*camera.forward.y,up.y,right.x*camera.forward.y);
    }
    return mat3x3(right,up,cross(right,up));
}

fn pair(i:u32)->vec2<u32>{return vec2(grid.words[i],grid.words[i+1u]);}

fn component3(v:vec3<f32>, a:u32)->f32 {
    return select(select(v.x,v.y,a==1u),v.z,a==2u);
}

fn cluster_step(node:u32, origin:vec3<f32>, inv:vec3<f32>, slack:vec3<f32>, visible:u32)->vec2<u32>{
    let a=(triple(node)-origin-vec3(0.0005))*inv;
    let b=(triple(node+3u)-origin+vec3(0.0005))*inv;
    let near=min(a,b)-slack;
    let far=max(a,b)+slack;
    let enter=max(near.x,max(near.y,near.z));
    let exit=min(depth_limit,min(far.x,min(far.y,far.z)));
    let link=pair(node+6u);
    let back=OPAQUE_BLOCKS & (((link.y>>8u)&visible)==0u);
    let miss=back | (enter>exit);
    return vec2(select(node+8u,link.x,miss),select(link.y&255u,0u,miss));
}

// Amortize the loop over two nodes, without crossing a leaf, the tree
// boundary or the lane's accounting boundary between steps.
fn next_leaf(start:u32, end:u32, origin:vec3<f32>, inv:vec3<f32>,
             slack:vec3<f32>, pending:u32, visible:u32)->vec3<u32> {
    var cursor=vec2(start,0u);
    var visits=pending;
    while((cursor.x<end) & (visits<128u)){
        cursor=cluster_step(cursor.x,origin,inv,slack,visible);
        visits++;
        if((cursor.y!=0u) | (cursor.x>=end) | (visits>=128u)){break;}
        cursor=cluster_step(cursor.x,origin,inv,slack,visible);
        visits++;
        if(cursor.y!=0u){break;}
    }
    return vec3(cursor,visits);
}

// Mixed capture groups at most six faces. Issue the normal loads together,
// clamping short runs to their last normal, then discard the padding bits.
fn front_mask(faces:u32,count:u32,dir:vec3<f32>)->u32 {
    let last=faces+15u*count;
    var front=u32(dot(triple(faces+15u),dir)<0.);
    front|=select(0u,2u,dot(triple(min(faces+30u,last)),dir)<0.);
    front|=select(0u,4u,dot(triple(min(faces+45u,last)),dir)<0.);
    front|=select(0u,8u,dot(triple(min(faces+60u,last)),dir)<0.);
    front|=select(0u,16u,dot(triple(min(faces+75u,last)),dir)<0.);
    front|=select(0u,32u,dot(triple(min(faces+90u,last)),dir)<0.);
    return front & ((1u<<count)-1u);
}

// Negate the same rounded diagonal value for the second half. Keep its
// own interpolant inside the triangle to avoid shifting texture samples.
fn second_triangle(delta:vec3<f32>,dir:vec3<f32>,diagonal:vec3<f32>,v:vec3<f32>,side:f32)->vec3<f32>{
    let p=cross(dir,v);
    let det=dot(diagonal,p);
    if(det==0.){return vec3(-1.);}
    let boundary=-side/det;
    if(boundary<0.){return vec3(-1.);}
    let h=cross(delta,diagonal);
    let t=dot(dir,h)/det;
    return vec3(dot(delta,p)/det,select(t,boundary,t<0.),dot(v,h)/det);
}

fn detail_tree(pixel:vec2<f32>, start:u32, end:u32, glass:bool)->vec4<f32> {
    if(start==end){return vec4(0.);}
    let normal=clip_normal;
    let point=clip_point;
    let plane=(pixel-camera.size.xy*0.5)/camera.right.w;
    let shift=plane.x*camera.right.xyz-plane.y*camera.up.xyz;
    let origin=camera.center.xyz+shift;
    let dir=camera.forward.xyz;
    let parallel=abs(dir)<vec3(1e-10);
    let inv=1./select(dir,vec3(1.),parallel);
    // Fold parallel slab tests into the compact tree's min/max. At the
    // 0.0005 padding boundary one f32 step is 2^-34. Scale that step to
    // 2^42, then allow half a step on each side: exact contact stays inside
    // and the first outside value still exceeds any scene crossing depth.
    let slab_inv=select(inv,vec3(0x1p76),parallel);
    let slack=select(vec3(0.),vec3(0x1p41),parallel);
    let ptr=grid.size.w+49u+select(0u,65536u,SPARSE);
    let axis_index=grid.words[ptr];
    let xy=vec2<u32>(pixel);
    let intercept=pair(ptr+1u)+pair(ptr+3u)*(xy.x&63u)+pair(ptr+5u)*(xy.y&63u)
                 +pair(ptr+7u)*(xy.x>>6u)+pair(ptr+9u)*(xy.y>>6u);
    var result=vec4(0.);
    var winner=0xffffffffu;
    var node=start;
    var reverse=false;
    if(glass){reverse=dir[grid.words[ptr+13u]-1u]<0.;}
    let pad=select(vec3(0.0005),0.000002+abs(origin)*0.0000005,glass);
    let visible=64u | (1u<<u32(dir.x>0.)) | (4u<<u32(dir.y>0.)) | (16u<<u32(dir.z>0.));
    let tiled=TILED_CLUSTERS && select_tile(xy,end,depth_limit);
    var pending=select(0u,tile_count,tiled);
    while(node<end){
        var count=0u;
        let skip=node+select(6u,8u,reverse);
        if(CLUSTERS){
            if(tiled){
                let leaf=tile_leaf(end,origin,slab_inv,slack,depth_limit);
                if(leaf.y==0u){break;}
                node=leaf.x;
                count=leaf.y;
            }else{
                let leaf=next_leaf(node,end,origin,slab_inv,slack,pending,visible);
                node=leaf.x;
                count=leaf.y;
                pending=leaf.z;
            }
            pending+=count*4u;
            if(pending>=128u){
                if(!charge(pending)){return result;}
                pending=0u;
            }
        }else{
            if(!charge(1u)){break;}
            if(glass && ((grid.words[node+7u]>>8u)&visible)==0u){node=grid.words[skip];continue;}
            let lo=triple(node)-origin-pad;
            let hi=triple(node+3u)-origin+pad;
            let a=lo*inv;
            let b=hi*inv;
            var near=min(a,b);
            var far=max(a,b);
            var outside=false;
            if(any(parallel)){
                outside=any(parallel & ((lo>vec3(0.))|(hi<vec3(0.))));
                near=select(near,vec3(-1e30),parallel);
                far=select(far,vec3(1e30),parallel);
            }
            if(outside ||
               max(near.x,max(near.y,near.z))>min(depth_limit,min(far.x,min(far.y,far.z)))) {
                node=grid.words[skip];continue;
            }
            if(glass && sample_order && max(near.x,max(near.y,near.z))>cutoff()){
                overflow=true;node=grid.words[skip];continue;
            }
            count=grid.words[node+7u]&255u;
            if(reverse && count==0u){node=grid.words[node+9u];continue;}
            node+=select(8u,10u,glass);
        }
        if(count==0u){continue;}
        var faces=node;
        var placement=vec3(0.);
        var first_order=0u;
        var vertices=0u;
        // Clusters intern geometry and materials independently. The general
        // display layout stores shared styles and page-relative vertices.
        var material=0u;
        let instanced=!CLUSTERS && count==255u;
        if(CLUSTERS){
            placement=triple(node);
            faces=grid.words[node+3u]-3u;
            first_order=grid.words[node+4u];
            material=grid.words[node+5u];
            node+=6u;
        }else if(instanced){
            placement=triple(node);
            let model=grid.words[node+3u];
            first_order=grid.words[node+4u];
            count=grid.words[model];
            faces=model+1u;
            vertices=grid.words[node+5u];
            node+=6u;
        }else{
            node+=25u*count;
        }
        if(!CLUSTERS && !charge(count*4u)){break;}
        // Binning changes how we find a leaf, not how it was captured.
        // Opaque glyph runs can have nine faces sharing one normal.
        let boxes=TILED_CLUSTERS && !OPAQUE_BLOCKS;
        var remaining=0u;
        if(boxes){remaining=front_mask(faces,count,dir);}
        var linear=0u;
        while(select(linear<count,remaining!=0u,boxes)){
            let j=select(linear,firstTrailingBit(remaining),boxes);
            linear++;
            remaining&=remaining-1u;
            let q=faces+select(25u,15u,CLUSTERS)*j;
            let style=select(q+18u,material+6u*j,CLUSTERS);
            let translation=select(triple(q),placement,instanced || CLUSTERS);
            let attr=grid.words[style+5u];
            let mode=select((attr>>18u)&3u,0u,CLUSTERS);
            var n=triple(q+15u);
            var frame:mat3x3<f32>;
            if(mode!=0u){
                frame=billboard_frame(mode,n.yz);
                let nested=(attr&0x20000000u)!=0u;
                if(mode>=2u || nested){
                    let addr=grid.words[q+15u];
                    n=triple(addr);
                    if(nested){
                        let sc=bitcast<vec2<f32>>(pair(addr+3u));
                        frame=mat3x3(vec3(1.,0.,0.),vec3(0.,sc.y,sc.x),vec3(0.,-sc.x,sc.y))*frame;
                    }
                }
                n=frame*n;
            }
            if(!boxes && dot(n,dir)>=0.){
                // Only equal-normal text runs can exceed the six-face cap.
                if(CLUSTERS && count>6u){break;}
                continue;
            }
            let base=translation-camera.center.xyz;
            var packed_order=j | 0xc0000000u;
            if(!CLUSTERS){packed_order=grid.words[q+24u];}
            let coords=select(q+3u,vertices+12u*(packed_order&0x3fffffffu),instanced);
            var v0=triple(coords);
            var v1=triple(coords+3u);
            var v2=triple(coords+6u);
            var v3=triple(coords+9u);
            if(mode!=0u){
                v0=frame*v0;v1=frame*v1;v2=frame*v2;v3=frame*v3;
            }
            // Rebase the ray at a nearby integer plane. The estimated
            // crossing supplies whole blocks only; keep sub-block bits
            // from the fixed-point intercept until the subtraction.
            let anchor=round(v0);
            let rect=glass && (attr&0x200000u)!=0u;
            var cell=round(translation)+anchor;
            // Use the actual crossing for long faces. Rebasing at a far
            // corner can lose the entire thickness of a neighbouring strip.
            if(rect){
                let a=(attr>>22u)&3u;
                let estimate=(base[a]+v0[a]-shift[a])/dir[a];
                cell=round(origin+dir*estimate);
            }
            let level=component3(cell,axis_index);
            let travel=(level-component3(origin,axis_index))/component3(dir,axis_index);
            let frac=vec2<f32>(bitcast<vec2<i32>>(intercept+pair(ptr+11u)*bitcast<u32>(i32(level))))*(1./4294967296.);
            let residue=select(select(vec3(0.,frac),vec3(frac.y,0.,frac.x),axis_index==1u),
                               vec3(frac,0.),axis_index==2u);
            let whole=round((origin-cell)+travel*dir-residue);
            let delta=(whole+residue)-(v0-anchor)-(translation-round(translation));
            let order=first_order+(packed_order&0x3fffffffu);
            var st=vec2(0.);
            var advance=0.;
            if(rect){
                let a=(attr>>22u)&3u;
                let b=(attr>>24u)&3u;
                let c=(attr>>26u)&3u;
                let offset=round(translation)-cell;
                let relative=whole+residue-(translation-round(translation));
                advance=(v0[a]+offset[a]-relative[a])/dir[a];
                let at=relative+dir*advance;
                let local=at-(v0+offset);
                let other=at-(v2+offset);
                if(local[b]*other[b]>0. || local[c]*other[c]>0.){continue;}
                st=vec2(local[b],local[c])/vec2(v1[b]-v0[b],v3[c]-v0[c]);
            }
            // A folded projection can put both triangles on the same side
            // of the diagonal. Only a complete hit owns the sample.
            var k=0u;
            var s=st.x-st.y;
            var t=st.y;
            if(rect){
                if(s<0.){k=1u;t=-s;s=st.x;}
            }else{
                let diagonal=v2-v0;
                let edge=cross(dir,diagonal);
                let side=dot(delta,edge);
                let first_det=dot(v1-v0,edge);
                if(first_det!=0.){
                    let h=cross(delta,v1-v0);
                    s=side/first_det;
                    t=dot(dir,h)/first_det;
                    advance=dot(diagonal,h)/first_det;
                }
                // Evaluate both candidates together for fixed clusters. General
                // displays only need the second test when the first misses.
                let second=first_det==0. || min(1.-s-t,min(s,t))<0.;
                if(CLUSTERS || second){
                    let hit=second_triangle(delta,dir,diagonal,v3-v0,side);
                    k=u32(second);
                    s=select(s,hit.x,second);
                    t=select(t,hit.y,second);
                    advance=select(advance,hit.z,second);
                }
            }
            {
                let u=select(v1,v2,k==1u)-v0;
                let v=select(v2,v3,k==1u)-v0;
                let w=1.-s-t;
                if(min(w,min(s,t))<0.){continue;}
                let depth=travel+advance;
                let loses_tie=glass | (winner==0xffffffffu) | (order>=winner);
                if((depth>depth_limit) | ((depth==depth_limit) & loses_tie)){continue;}
                // Block and triangle intersections rebase at different planes.
                // Test the plane itself so a rounded depth cannot put a
                // coincident display ahead of the first submitted block.
                if(all(n==normal) && dot(n,(translation-point)+v0)==0.){continue;}
                var color=unpack4x8unorm(grid.words[style+4u]);
                let id=attr&65535u;
                if(id<globals.texture_count){
                    let rect=rects[id];
                    if(rect.w!=0u){
                        let uv=w*uv_at(style)+s*uv_at(style+1u+k)+t*uv_at(style+2u+k);
                        color*=navigation_sample(rect,uv);
                    }else if(!CLUSTERS && rect.z!=0u){color=sample_portal(rect,pixel);}
                }
                if(((attr>>16u)&3u)==1u && color.a<0.5){continue;}
                let ao=(packed_order>>30u)*0x01010101u;
                var light=w*ao_factor(ao&255u)+s*ao_factor((ao>>(8u+8u*k))&255u)+t*ao_factor((ao>>(16u+8u*k))&255u);
                if((attr&0x100000u)!=0u){light*=0.55+0.45*max(0.,dot(n,vec3(0.4082483,0.8164966,0.4082483)));}
                let shaded=vec4(color.rgb*light*color.a,color.a);
                if(glass){
                    // CPU draws equal centroids in submission order, blocks
                    // first. Front-to-back replay needs the reverse order,
                    // independent of BVH partitioning.
                    if(color.a>0.){
                        // CPU Exact uses sample depth for the entire pixel
                        // only when a visible, multi-block face contributes.
                        if((attr&0x10000000u)!=0u && require_sample_order()){return result;}
                        sequence++;
                        var key=dot(base+v0+(u+v)/3.,dir)-block_entry;
                        if(sample_order){key=plane_key(translation,v0,n,depth);}
                        insert_ordered(Sheet(shaded,key,0x7fffffffu-2u*order-k));
                    }
                }else{
                    winner=order;
                    depth_limit=depth;
                    clip_normal=n;
                    clip_point=translation+v0;
                    result=shaded;
                }
            }
        }
        if(tiled){node=start;}
        else if(reverse){node=grid.words[skip];}
    }
    if(CLUSTERS){_=charge(pending);}
    return result;
}
