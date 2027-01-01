// World-space BVH shares the block ray and the translucent cursor. Bounds
// include every orientation of a billboard; only the leaf needs its basis.
override DETAILS: bool = false;
override GLASS_DETAILS: bool = false;
var<private> depth_limit: f32;
var<private> block_normal: vec3<f32>;
var<private> block_point: vec3<f32>;
var<private> block_entry: f32;
var<private> sample_order: bool;
var<private> restart: bool;

fn billboard_frame(mode:u32) -> mat3x3<f32> {
    let forward=camera.forward.xyz;
    var right=camera.right.xyz;
    var up=camera.up.xyz;
    if (mode>=2u && length(forward.xz)>1e-9) {
        right=normalize(cross(forward,vec3(0.,1.,0.)));
        up=select(vec3(0.,1.,0.),cross(vec3(0.,1.,0.),right),mode==3u);
    }
    return mat3x3(right,up,cross(right,up));
}

fn pair(i:u32)->vec2<u32>{return vec2(grid.words[i],grid.words[i+1u]);}

fn detail_tree(pixel:vec2<f32>, start:u32, end:u32, glass:bool)->vec4<f32> {
    if(start==end){return vec4(0.);}
    let plane=(pixel-camera.size.xy*0.5)/camera.right.w;
    let shift=plane.x*camera.right.xyz-plane.y*camera.up.xyz;
    let origin=camera.center.xyz+shift;
    let dir=camera.forward.xyz;
    let parallel=abs(dir)<vec3(1e-10);
    let inv=1./select(dir,vec3(1.),parallel);
    let ptr=grid.size.w+49u+select(0u,65536u,SPARSE);
    let axis_index=grid.words[ptr];
    let xy=vec2<u32>(pixel);
    let intercept=pair(ptr+1u)+pair(ptr+3u)*(xy.x&63u)+pair(ptr+5u)*(xy.y&63u)
                 +pair(ptr+7u)*(xy.x>>6u)+pair(ptr+9u)*(xy.y>>6u);
    var result=vec4(0.);
    var winner=0xffffffffu;
    var node=start;
    var reverse=false;
    if(DEEP && glass){reverse=dir[grid.words[ptr+13u]-1u]<0.;}
    let pad=select(vec3(0.0005),0.000002+abs(origin)*0.0000005,DEEP && glass);
    let visible=64u | (1u<<u32(dir.x>0.)) | (4u<<u32(dir.y>0.)) | (16u<<u32(dir.z>0.));
    // Standard leaves have at most four quads. Settle pending visits in
    // quanta instead of doing a global reservation check for each node.
    var pending=0u;
    while(node<end){
        if(DEEP){if(!charge(1u)){break;}}
        else {
            pending++;
            if(pending>=128u){
                if(!charge(pending)){return result;}
                pending=0u;
            }
        }
        let skip=node+select(6u,8u,reverse);
        if(DEEP && glass && ((grid.words[node+7u]>>8u)&visible)==0u){node=grid.words[skip];continue;}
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
        if(DEEP && glass && sample_order && max(near.x,max(near.y,near.z))>cutoff()){
            overflow=true;node=grid.words[skip];continue;
        }
        var count=grid.words[node+7u]&select(0xffffffffu,255u,DEEP);
        if(reverse && count==0u){node=grid.words[node+9u];continue;}
        node+=select(8u,10u,DEEP && glass);
        if(count==0u){continue;}
        var faces=node;
        var placement=vec3(0.);
        var first_order=0u;
        var vertices=0u;
        // Instance leaves hold one placement, ordinary leaves inline the run.
        let instanced=count==255u;
        if(instanced){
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
        if(DEEP){if(!charge(count*4u)){break;}}
        else{pending+=count*4u;}
        for(var j=0u;j<count;j++) {
            let q=faces+25u*j;
            let translation=select(triple(q),placement,instanced);
            let attr=grid.words[q+23u];
            let mode=(attr>>18u)&3u;
            var n=triple(q+15u);
            if(mode!=0u){n=billboard_frame(mode)*n;}
            if(dot(n,dir)>=0.){continue;}
            let base=translation-camera.center.xyz;
            let packed_order=grid.words[q+24u];
            let coords=select(q+3u,vertices+12u*(packed_order&0x3fffffffu),instanced);
            var v0=triple(coords);
            var v1=triple(coords+3u);
            var v2=triple(coords+6u);
            var v3=triple(coords+9u);
            if(mode!=0u){
                let frame=billboard_frame(mode);
                v0=frame*v0;v1=frame*v1;v2=frame*v2;v3=frame*v3;
            }
            // Rebase the ray at a nearby integer plane. The estimated
            // crossing supplies whole blocks only; keep sub-block bits
            // from the fixed-point intercept until the subtraction.
            let anchor=round(v0);
            let rect=DEEP && glass && (attr&0x200000u)!=0u;
            var cell=round(translation)+anchor;
            // Use the actual crossing for long faces. Rebasing at a far
            // corner can lose the entire thickness of a neighbouring strip.
            if(rect){
                let a=(attr>>22u)&3u;
                let estimate=(base[a]+v0[a]-shift[a])/dir[a];
                cell=round(origin+dir*estimate);
            }
            let travel=(cell[axis_index]-origin[axis_index])/dir[axis_index];
            let frac=vec2<f32>(bitcast<vec2<i32>>(intercept+pair(ptr+11u)*bitcast<u32>(i32(cell[axis_index]))))*(1./4294967296.);
            var residue=vec3(0.);
            residue[(axis_index+1u)%3u]=frac.x;
            residue[(axis_index+2u)%3u]=frac.y;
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
            for(var k=0u;k<2u;k++) {
                let u=select(v1,v2,k==1u)-v0;
                let v=select(v2,v3,k==1u)-v0;
                var s=select(st.x-st.y,st.x,k==1u);
                var t=select(st.y,st.y-st.x,k==1u);
                if(!rect){
                    let p=cross(dir,v);
                    let det=dot(u,p);
                    if(det==0.){continue;}
                    s=dot(delta,p)/det;
                    let h=cross(delta,u);
                    t=dot(dir,h)/det;
                    advance=dot(v,h)/det;
                }
                let w=1.-s-t;
                if(min(w,min(s,t))<0.){continue;}
                let depth=travel+advance;
                if(depth>depth_limit || (depth==depth_limit && (glass || winner==0xffffffffu || order>=winner))){continue;}
                // Block and triangle intersections rebase at different planes.
                // Test the plane itself so a rounded depth cannot put a
                // coincident display ahead of the first submitted block.
                if(!glass && all(n==block_normal) && dot(n,(translation-block_point)+v0)==0.){continue;}
                var color=unpack4x8unorm(grid.words[q+22u]);
                let id=attr&65535u;
                if(id<globals.texture_count){
                    let rect=rects[id];
                    if(rect.w!=0u){
                        let uv=w*uv_at(q+18u)+s*uv_at(q+19u+k)+t*uv_at(q+20u+k);
                        color*=navigation_sample(rect,uv);
                    }else if(rect.z!=0u){color=sample_portal(rect,pixel);}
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
                        if(DEEP && !sample_order && (attr&0x10000000u)!=0u){
                            sample_order=true;
                            if(sequence!=0u){restart=true;return result;}
                        }
                        sequence++;
                        let key=select(dot(base+v0+(u+v)/3.,dir),depth,DEEP && sample_order)-block_entry;
                        insert_ordered(Sheet(shaded,key,0x7fffffffu-2u*order-k));
                    }
                }else{
                    winner=order;
                    depth_limit=depth;
                    result=shaded;
                }
            }
        }
        if(reverse){node=grid.words[skip];}
    }
    if(!DEEP){_=charge(pending);}
    return result;
}
