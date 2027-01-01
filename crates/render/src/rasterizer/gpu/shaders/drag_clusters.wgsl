// Both cluster layouts use direct dense cells without fluids. Only the
// opaque layout admits links to faces extending outside their owner cell.
struct OwnedHit { hit:Hit, owner:vec3<i32> }

fn cluster_hit(packed:u32, start:RayStart, cell:vec3<i32>, side:vec3<bool>,
               interval:vec2<f32>)->OwnedHit {
    var word=packed;
    var neighbors=0u;
    if(OPAQUE_BLOCKS && (packed&0x1000000u)!=0u){
        let row=row_address(packed);
        word=grid.words[row];
        neighbors=grid.words[row+1u];
    }
    var own=(word&0xffffffu)!=0u && (neighbors&8192u)==0u;
    neighbors&=~8192u;
    var best=Hit(0u,interval.y,vec2(0.));
    var winner=cell;
    // Visit the cell itself first, then its links in bit order. Compiling a
    // single copy of intersect keeps the same model masks and corner ties.
    while(own || neighbors!=0u){
        var source=cell;
        var axis_in=4u;
        var earlier=false;
        var slack=0.;
        if(own){
            axis_in=select(select(2u,1u,side.y),0u,side.x);
            if(dot(vec3<u32>(side),vec3(1u))!=1u){axis_in=3u;}
        }else{
            let k=firstTrailingBit(neighbors);
            neighbors&=neighbors-1u;
            source=cell+vec3<i32>(vec3(k%3u,k/3u%3u,k/9u))-vec3<i32>(1);
            earlier=dot(source-winner,vec3<i32>(1,25,5))<0;
            word=unpack_cell(voxel(source));
            slack=select(0.,0.000002,best.q!=0u);
        }
        let model=grid.size.w+(word&0xffffffu);
        let local=vec3<f32>(start.anchor-source)+start.residue;
        let h=intersect(model,local,camera.forward.xyz,source,vec2(interval.x,best.t+slack),axis_in,earlier);
        if(own || (h.q!=0u && precedes(h,best,source,winner,earlier))){best=h;winner=source;}
        own=false;
    }
    return OwnedHit(best,winner);
}

fn cluster_blocks(pixel:vec4<f32>)->vec4<f32> {
    let start=start_ray(pixel);
    if(!start.valid){return vec4(0.);}
    let dir=camera.forward.xyz;
    let step=select(vec3(-1),vec3(1),dir>=vec3(0.));
    var cell=start.cell;
    var side=start.side;
    var travel=0.;
    var resumed=false;
    loop {
        if(!charge(1u)){break;}
        // Both centroid keys and travel are relative to the grid entry.
        if(!SURFACE && travel>cutoff()+2.){overflow=true;break;}
        var next=boundary_times(cell,start.anchor,start.residue,step,start.inv,start.parallel);
        var word=voxel(cell);
        while(word==0u){
            travel=min(next.x,min(next.y,next.z));
            side=next==vec3(travel);
            cell+=select(vec3(0),step,side);
            if(any(vec3<u32>(cell)>=grid.size.xyz)){break;}
            next=boundary_times(cell,start.anchor,start.residue,step,start.inv,start.parallel);
            word=voxel(cell);
        }
        if(word==0u || travel+start.enter>depth_limit+0.00002){break;}
        let exit_t=min(next.x,min(next.y,next.z));
        let lower=select(travel-0.00002,travel,resumed);
        let best=cluster_hit(word,start,cell,side,vec2(lower,exit_t+0.00002));
        let h=best.hit;
        let depth=start.enter+h.t;
        if(h.q!=0u && depth<=depth_limit){
            let color=shade_hit(h,best.owner,pixel.xy);
            if(OPAQUE_BLOCKS || ((grid.words[h.q+16u]>>16u)&3u)!=2u){
                depth_limit=depth;
                clip_normal=triple(h.q);
                clip_point=grid.base.xyz+vec3<f32>(best.owner)+triple(h.q+3u);
                return color;
            }
            if(SURFACE){
                sequence++;
                if(sequence>1u){break;}
                accum=color;
                surface_depth=depth;
            }else{
                let local=vec3<f32>(start.anchor-cell)+start.residue;
                let key=glass_key(h,vec3(0),dir,h.coords.x-h.coords.y>=-0x1p-24);
                insert_layer(color,key-dot(local,dir));
            }
            if(h.t<exit_t-0.00003){
                travel=max(h.t+0.00003,bitcast<f32>(bitcast<u32>(max(0.,h.t))+1u));
                resumed=true;
                continue;
            }
        }
        resumed=false;
        travel=exit_t;
        side=next==vec3(travel);
        cell+=select(vec3(0),step,side);
        if(any(vec3<u32>(cell)>=grid.size.xyz)){break;}
    }
    return vec4(0.);
}

// No fluid or translucent layer can require replay. On an exact contact
// the block owns the depth tie, as it does in the general second traversal.
@compute @workgroup_size(GROUP_X,GROUP_Y)
fn trace_solids(@builtin(global_invocation_id) id: vec3<u32>) {
    if(all(id.xy==vec2(0u))){complete();}
    let pixel=id.xy+vec2<u32>(camera.size.zw);
    if(any(pixel>=vec2<u32>(camera.size.xy))){return;}
    let center=vec2<f32>(pixel)+0.5;
    depth_limit=1e30;
    let back=cluster_blocks(vec4(center,0.,1.));
    let clip=depth_limit;
    let roots=pair(grid.size.w+46u);
    let front=detail_tree(center,roots.x,roots.y,false);
    let color=select(back,front,depth_limit<clip || (back.a==0. && front.a>0.));
    store_pixel(pixel,floor(color*255.+0.5)/255.);
}
