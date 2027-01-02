// Both cluster layouts use direct dense cells without fluids. Only the
// opaque layout admits links to faces extending outside their owner cell.
struct OwnedHit { hit:Hit, owner:vec3<i32> }
var<private> clip_face:u32;
var<private> clip_owner:vec3<i32>;

fn cluster_hit(packed:u32, start:RayStart, cell:vec3<i32>, side:vec3<bool>,
               interval:vec2<f32>, resumed:bool)->OwnedHit {
    if(TILED_CLUSTERS && !OPAQUE_BLOCKS){
        let pos=vec3<f32>(start.anchor-cell)+start.residue;
        return OwnedHit(cube_hit(pos,camera.forward.xyz,side,packed,cell,interval),cell);
    }
    var word=packed;
    var neighbors=0u;
    if(OPAQUE_BLOCKS && (packed&0x1000000u)!=0u){
        let row=row_address(packed);
        word=grid.words[row];
        neighbors=grid.words[row+1u];
    }
    // Mixed cells are nonzero direct model words. Specialize both ends of
    // the loop so neither link decoding nor owner tie-breaking is reachable.
    var own=!OPAQUE_BLOCKS || ((word&0xffffffu)!=0u && (neighbors&8192u)==0u);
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
        if(!OPAQUE_BLOCKS || own){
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
        // A single-axis shell entry admits only coplanar front patches.
        // Re-entry was already charged and clipped, but cannot hit a later plane.
        if(!OPAQUE_BLOCKS && resumed && axis_in!=3u && (grid.words[model]>>31u)!=0u){break;}
        let local=vec3<f32>(start.anchor-source)+start.residue;
        let h=intersect(model,local,camera.forward.xyz,source,vec2(interval.x,best.t+slack),axis_in,earlier);
        if(!OPAQUE_BLOCKS){return OwnedHit(h,cell);}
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
    let stride=vec3(1u,grid.size.x,grid.size.x*grid.size.y);
    let flip=vec3<f32>(step);
    let positive=max(step,vec3(0));
    let shifts=vec3(0u,8u,16u)+select(vec3(0u),vec3(4u),dir<vec3(0.));
    // Parallel axes stay behind the first edge, as in scan_cached_sheets.
    let origin=select(start.residue*flip,vec3(-4.),start.parallel);
    let inverse=select(abs(start.inv),vec3(1e20),start.parallel);
    var cell=start.cell;
    var side=start.side;
    var travel=0.;
    var resumed=false;
    loop {
        if(!charge(1u)){break;}
        // Both centroid keys and travel are relative to the grid entry.
        if(!SURFACE && travel>cutoff()+2.){overflow=true;break;}
        // Read the box tag here only. Culling and AO must still see zero.
        var word=grid.words[dot(vec3<u32>(cell),stride)];
        while((word==0u) | cluster_air(word)){
            if(word==0u){
                // Long grids retain ordinary single-plane traversal.
                let next=boundary_times(cell,start.anchor,start.residue,step,start.inv,start.parallel);
                travel=min(next.x,min(next.y,next.z));
                side=next==vec3(travel);
                cell+=select(vec3(0),step,side);
            }else{
                let edge=vec3<f32>(cell-start.anchor+positive)*flip;
                let runs=(vec3(word)>>shifts)&vec3(15u);
                let jump=leave_air(edge,runs,origin,inverse,dir);
                travel=jump.travel;
                side=jump.side & !start.parallel;
                cell+=vec3<i32>(jump.edge-edge)*step;
            }
            if(any(vec3<u32>(cell)>=grid.size.xyz)){word=0u;break;}
            word=grid.words[dot(vec3<u32>(cell),stride)];
        }
        if(word==0u || travel+start.enter>depth_limit+0.00002){break;}
        let next=boundary_times(cell,start.anchor,start.residue,step,start.inv,start.parallel);
        let exit_t=min(next.x,min(next.y,next.z));
        let lower=select(travel-0.00002,travel,resumed);
        let best=cluster_hit(word,start,cell,side,vec2(lower,exit_t+0.00002),resumed);
        let h=best.hit;
        let depth=start.enter+h.t;
        if(h.q!=0u && depth<=depth_limit){
            let solid=OPAQUE_BLOCKS || ((grid.words[h.q+16u]>>16u)&3u)!=2u;
            // A second glass hit forces replay; only its coverage matters here.
            if(SURFACE && !solid){
                sequence++;
                if(sequence>1u){break;}
            }
            let color=shade_hit(h,best.owner,pixel.xy);
            if(solid){
                depth_limit=depth;
                clip_normal=triple(h.q);
                clip_face=h.q;
                clip_owner=best.owner;
                clip_point=grid.base.xyz+vec3<f32>(best.owner)+triple(h.q+3u);
                return color;
            }
            if(SURFACE){
                accum=color;
                surface_depth=depth;
            }else{
                let local=vec3<f32>(start.anchor-cell)+start.residue;
                let key=glass_key(h,vec3(0),dir,h.coords.x-h.coords.y>=-0x1p-24);
                insert_layer(color,key-dot(local,dir));
            }
            if(h.t<exit_t-0.00003 && (!TILED_CLUSTERS || dot(vec3<u32>(side),vec3(1u))!=1u)){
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
