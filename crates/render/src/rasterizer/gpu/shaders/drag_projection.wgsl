// One workgroup per distinct 32-face layout, shared across materials and cells.
struct Grid { base: vec4<f32>, size: vec4<u32>, words: array<u32> };
struct View { right: vec4<f32>, up: vec4<f32>, forward: vec4<f32>, center: vec4<f32>, size:vec4<f32> };
@group(0) @binding(0) var<storage, read_write> grid: Grid;
@group(0) @binding(1) var<uniform> camera: View;
var<workgroup> spans: array<vec3<u32>, 32>;

// The first word counts all exceptions, including those outside the queue.
// Leave the original 2D dispatch intact on overflow. Even an empty list
// needs one group to signal frame completion.
override REPLAY_LANES: u32 = 64u;
override SHEET_KEYS: bool = false;
override AFFINE_SHEETS: bool = false;
override SPAN_FIELD: bool = false;
@group(0) @binding(2) var<storage, read> jobs: array<u32>;
@group(0) @binding(3) var<storage, read_write> dispatch: array<u32,3>;

@compute @workgroup_size(1)
fn size_replay() {
    let count = jobs[0];
    if (count < arrayLength(&jobs)) {
        dispatch[0] = max(1u, (count+REPLAY_LANES-1u)/REPLAY_LANES);
        dispatch[1] = 1u;
    }
}

fn triple(i: u32) -> vec3<f32> {
    return bitcast<vec3<f32>>(vec3(grid.words[i], grid.words[i+1u], grid.words[i+2u]));
}

// cross(p + t*dir, dir) is constant for the entire ray. Normalize each
// component to a unit-wide interval for a unit cube, even at grazing angles.
fn project(p: vec3<f32>, dir: vec3<f32>) -> vec3<f32> {
    return cross(p, dir) / max(abs(dir.yzx) + abs(dir.zxy), vec3(1e-8));
}

struct Footprint { lo:vec3<f32>, hi:vec3<f32> }

fn footprint(q: u32, dir: vec3<f32>) -> Footprint {
    let n = triple(q);
    let u = triple(q+6u);
    let v = triple(q+9u);
    // Invert the same plane and two dot products used in intersect. Do not
    // assume perfect orthogonality after rotation or reject degenerate faces.
    let det = dot(u, cross(v,n));
    if (abs(det) <= 0.5 * length(u) * length(v)) {
        return Footprint(vec3(0.),vec3(1.));
    }
    let du = project(cross(v,n)/det, dir);
    let dv = project(cross(n,u)/det, dir);
    let center = vec3(0.5) + project(triple(q+3u)-vec3(0.5), dir) + 0.5*(du+dv);
    // Cover f32 cancellation on short rays (at most 1024 crossings). Clamp
    // both ends so the outer bins also cover probes from neighbouring cells.
    let radius = 0.5*(abs(du)+abs(dv)) + vec3(0.002);
    return Footprint(center-radius,center+radius);
}

fn coverage(q: u32, dir: vec3<f32>) -> vec3<u32> {
    // The octant mask cannot reject every rotated backface. Leave a margin
    // around tangency for the exact denominator test in the trace pass.
    if (dot(triple(q),dir) > 1e-6) { return vec3(0u); }
    let bounds=footprint(q,dir);
    let lo = vec3<u32>(clamp(bounds.lo*32.,vec3(0.),vec3(31.)));
    let hi = vec3<u32>(clamp(bounds.hi*32.,vec3(0.),vec3(31.)));
    return (vec3(0xffffffffu) << lo) & (vec3(0xffffffffu) >> (vec3(31u)-hi));
}

var<workgroup> ends:array<vec3<u32>,32>;

// One lane per fragment during setup, then one per strip sample. Each group
// writes a disjoint 32-bin interval. The material projection runs independently
// in the rest of the dispatch; neither stage reads the other's output.
fn raster_spans(group:u32, lane:u32) {
    let field=field_base();
    let dir=camera.forward.xyz;
    let q=field+SURFACE_WORDS*lane;
    let octant=dot(vec3<u32>(dir<vec3(0.)),vec3(1u,2u,4u));
    let facing=(grid.words[field+ENTRY_MASKS+octant]&(1u<<lane))!=0u;
    var bounds=Footprint(vec3(1.),vec3(0.));
    if ((facing || any(abs(dir)<vec3(0.00004))) && dot(triple(q),dir) < -1e-7) {
        bounds=footprint(q,dir);
    }
    spans[lane]=vec3<u32>(clamp(bounds.lo*512.,vec3(0.),vec3(511.)));
    ends[lane]=vec3<u32>(clamp(bounds.hi*512.,vec3(0.),vec3(511.)));
    workgroupBarrier();

    let bin=group*32u+lane;
    var events=vec3(0u);
    for (var i=0u;i<32u;i++) {
        let covered=(spans[i]<=vec3(bin)) & (ends[i]>=vec3(bin));
        events|=select(vec3(0u),vec3(1u<<i),covered);
    }
    grid.words[field+FACE_BINS+bin]=events.x;
    grid.words[field+FACE_BINS+512u+bin]=events.y;
    grid.words[field+FACE_BINS+1024u+bin]=events.z;
}

// A prism on horizontal diagonal k crosses x+z=k+1. Its centre-line
// intercept identifies the prism independently of all preceding ones.
var<workgroup> raster:array<u32,32>;

fn transpose4(i:u32, lane:u32)->u32 {
    let t=vec4(raster[i],raster[i+1u],raster[i+2u],raster[i+3u]);
    return dot((t>>vec4(lane))&vec4(1u),vec4(1u,2u,4u,8u));
}

fn project_columns(col:u32, block:u32, lane:u32) {
    let chart=strip_base();
    let dir=camera.forward.xyz;
    let steep=steep_view(dir);
    let span=select(8u,32u,steep);
    let rank=span*block;
    let size=grid.size.xz;
    if(rank>=size.x+size.y){return;}
    let den=max(abs(dir.x)+abs(dir.z),1e-8);
    let ratio=abs(dir.x)/den;
    let px=(f32(col)+camera.size.z+0.5-camera.size.x*0.5)/camera.right.w;
    let pos=camera.center.xz-grid.base.xz+camera.right.xz*px;
    let flip=dir.xz<vec2(0.);
    let center=select(pos,vec2<f32>(size)-pos,flip);
    let addr=chart+(col*strip_pages()+block)*STRIP_WORDS;
    let start=center.x+ratio*(f32(rank)+1.-center.x-center.y);
    let lower=vec2(start,f32(rank)+1.-start);
    let rz=vec2(ratio,1.-ratio);
    if(!steep && (any(lower+rz*8.<vec2(-0.002)) || any(lower>vec2<f32>(size)+0.002))){
        grid.words[addr+lane]=0u;
        return;
    }
    let k=rank+select(lane/4u,lane,steep);
    let mid=f32(k)+1.;
    let plane=center.x+ratio*(mid-center.x-center.y);
    let line=fract(plane);
    // Fixed-point entry may place a projected corner in either neighbour.
    // Rasterize the union; exact boundary times will select the owner.
    let tie=abs(plane-round(plane))<0.001;
    let x=i32(select(floor(plane),round(plane),tie));
    let v=vec2<u32>(vec2(x,i32(k)-x));
    let cell=select(v,size-1u-v,flip);
    var owner=v;
    var paired=false;
    let profiles=chart-FIELD_WORDS-3u*size.x*size.y;
    var profile=0u;
    if(all(cell<size)){
        profile=visible_rows(profiles+3u*(cell.x+size.x*cell.y),dir);
    }
    if(tie){
        let alt=v+vec2(0xffffffffu,1u);
        let cc=select(alt,size-1u-alt,flip);
        if(all(cc<size)){
            profile|=visible_rows(profiles+3u*(cc.x+size.x*cc.y),dir);
            // Store only valid coordinates, even at a corner of the grid.
            paired=all(cell<size);
            owner=select(alt,v,paired);
        }
    }
    if(steep){
        raster[lane]=u32(profile!=0u);
    }else{
        let slope=abs(dir.y)/den;
        // Near a parallel axis, bound the whole prism instead of dividing
        // the accumulated projection error by a nearly zero component.
        let axial=min(abs(dir.x),abs(dir.z))<0.03;
        let d=max(rz,vec2(1e-8));
        let near=mid-select(min(line/d.x,(1.-line)/d.y),1.,axial);
        let far=mid+select(min((1.-line)/d.x,line/d.y),1.,axial);
        // Height overlap with a prism is at most |dy| / max(|dx|,|dz|).
        // The steep-view cutoff leaves room for both edge error intervals
        // within two units. Four consecutive offsets cover every phase.
        let slack=select(0.001*slope/min(d.x,d.y),0.,axial)+0.001;
        let a=max(near*slope-slack,0.);
        let b=far*slope+slack;
        let first=u32(floor(a));
        let offset=first+lane%4u;
        let heights=((profile|(profile<<16u))>>(offset&15u))&65535u;
        let lo=u32(clamp(floor(16.*(f32(offset)-b)),0.,16.));
        let hi=u32(clamp(ceil(16.*(f32(offset)+1.-a)),0.,16.));
        let stripe=((1u<<hi)-(1u<<lo))<<16u;
        raster[lane]=select(0u,heights|stripe,heights!=0u && stripe!=0u);
        if(lane%4u==0u){
            grid.words[addr+32u+lane/4u]=owner.x|(owner.y<<8u)|(first<<16u)|(u32(paired)<<30u);
        }
    }
    workgroupBarrier();
    if(steep && lane!=0u){return;}
    let lo=transpose4(0u,lane)|(transpose4(4u,lane)<<4u)
           |(transpose4(8u,lane)<<8u)|(transpose4(12u,lane)<<12u);
    let hi=transpose4(16u,lane)|(transpose4(20u,lane)<<4u)
           |(transpose4(24u,lane)<<8u)|(transpose4(28u,lane)<<12u);
    let coarse=chart+col*((size.x+size.y+31u)/32u)+block;
    grid.words[select(addr+lane,coarse,steep)]=lo|(hi<<16u);
}

// Centroid order and the affine UV depend on the face, not the sample.
fn project_sheet(q:u32, dir:vec3<f32>, addr:u32){
    let u=triple(q+6u);
    let v=triple(q+9u);
    let o=triple(q+3u);
    let first=o+(2.*u/dot(u,u)+v/dot(v,v))/3.;
    let second=o+(u/dot(u,u)+2.*v/dot(v,v))/3.;
    grid.words[addr]=bitcast<u32>(dot(second,dir));
    grid.words[addr+1u]=bitcast<u32>(dot(first,dir));
    if (AFFINE_SHEETS) {
        // shared_uv checked all materials before the upload. Pack the
        // exact Q12 origin and slopes beside the two triangle depths.
        let raw=bitcast<vec3<i32>>(vec3(grid.words[q+12u],grid.words[q+13u],grid.words[q+14u]));
        let us=vec3<f32>((raw<<vec3(16u))>>vec3(16u))*(1./4096.);
        let vs=vec3<f32>(raw>>vec3(16u))*(1./4096.);
        grid.words[addr+2u]=pack2x16float(vec2(us.x,vs.x));
        grid.words[addr+3u]=pack2x16float(vec2(us.z-us.x,vs.y-vs.x));
    }
}

@compute @workgroup_size(32)
fn project_groups(@builtin(workgroup_id) g:vec3<u32>, @builtin(local_invocation_index) lane:u32,
                  @builtin(num_workgroups) dims:vec3<u32>) {
    if (SPAN_FIELD && g.y!=0u){
        project_columns(g.y-1u,g.x+g.z*dims.x,lane);
        return;
    }
    if(g.z!=0u){return;}

    if (SPAN_FIELD && g.x<16u) {
        raster_spans(g.x,lane);
        return;
    }
    let group=g.x-select(0u,16u,SPAN_FIELD);
    let base = grid.words[grid.size.w+60u] + group*104u;
    let source = grid.words[base];
    let all_faces = grid.words[source+11u];
    let dir = camera.forward.xyz;
    if(SPAN_FIELD){
        // A live layout owns a disjoint range of surface instructions. It
        // consumes the fine raster, not the generic 32-bin masks below.
        let field=field_base();
        let first=grid.words[field+ENTRY_MASKS+8u+group];
        if(first!=0u && (all_faces&(1u<<lane))!=0u){
            project_sheet(grid.words[base+1u]+19u*lane,dir,field+first+SURFACE_WORDS*lane);
        }
        return;
    }
    let octant = u32(dir.x<0.) + 2u*u32(dir.y<0.) + 4u*u32(dir.z<0.);
    let grazing = any(abs(dir)<vec3(0.00004));
    let candidates = select(grid.words[source+octant], all_faces, grazing);
    if (lane<5u) { grid.words[base+3u+lane] = candidates & grid.words[source+8u+lane]; }
    if ((all_faces & (1u<<lane)) != 0u) {
        let q=grid.words[base+1u]+19u*lane;
        spans[lane] = coverage(q, dir);
        if (SHEET_KEYS && grid.words[base+2u]!=0u) {
            let addr=grid.words[base+2u]+select(2u,4u,AFFINE_SHEETS)*lane;
            project_sheet(q,dir,addr);
        }
    }
    workgroupBarrier();
    // Transpose the three bit matrices: lanes now represent bins, not faces.
    var result = vec3(0u);
    for (var i=0u; i<countOneBits(all_faces); i++) {
        result |= ((spans[i] >> vec3(lane)) & vec3(1u)) << vec3(i);
    }
    grid.words[base+8u+lane] = result.x;
    grid.words[base+40u+lane] = result.y;
    grid.words[base+72u+lane] = result.z;
}
