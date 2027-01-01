struct Grid { base: vec4<f32>, size: vec4<u32>, words: array<u32> };
@group(2) @binding(0) var<storage, read> grid: Grid;
override OPAQUE_BLOCKS: bool = false;
override ROWS: bool = false;
override SPARSE: bool = false;
override OVERVIEW: bool = false;

fn tile_at(p: vec3<u32>) -> u32 {
    let tile = p >> vec3(3u);
    let dims = (grid.size.xy + 7u) >> vec2(3u);
    return grid.words[tile.x + dims.x * (tile.y + dims.y * tile.z)];
}

fn in_tile(p: vec3<u32>, tile: u32) -> u32 {
    let local = p & vec3(7u);
    return grid.words[bitcast<u32>(grid.base.w)+tile+local.x+8u*(local.y+8u*local.z)];
}

fn triple(i: u32) -> vec3<f32> {
    return bitcast<vec3<f32>>(vec3(grid.words[i], grid.words[i+1u], grid.words[i+2u]));
}

fn uv_at(i: u32) -> vec2<f32> {
    let p = bitcast<i32>(grid.words[i]);
    return vec2<f32>(vec2((p << 16u) >> 16u, p >> 16u)) / UV_SCALE;
}

// Only called for a registered owner or a culling/AO neighbour of one.
// The one-cell halo contains the entire stencil, including edge diagonals.
fn voxel(c: vec3<i32>) -> u32 {
    let p = vec3<u32>(c);
    if (ROWS) {
        let q=p-1u;
        let size=grid.size.xyz-2u;
        if (any(q>=size)) {return 0u;}
        let start=bitcast<u32>(grid.base.w);
        let layers=grid.words[start];
        let index=(q.x>>8u)+((size.x+255u)>>8u)*(q.z+size.z*min(q.y,layers-1u));
        let row=grid.words[start+1u+index];
        if(row==0u){return 0u;}
        return grid.words[row+(q.x&255u)];
    }
    if (SPARSE) {
        let address = tile_at(p);
        if ((address>>31u)!=0u) {return 0u;}
        return in_tile(p,address);
    }
    return grid.words[p.x + grid.size.x * (p.y + grid.size.y * p.z)];
}

fn axis(face: u32) -> vec3<i32> {
    return select(select(vec3(0,0,1), vec3(0,1,0), face < 2u), vec3(1,0,0), face >= 4u);
}

fn corner_ao(a: u32, b: u32, c: u32) -> f32 {
    return ao_factor(select(3u-a-b-c,0u,(a & b)!=0u));
}

// The same face/tangent stencils as PageGrid. Evaluate only the winning
// surface, then interpolate across the mesh's 0-2 diagonal.
fn lighting(cell: vec3<i32>, code: u32, st: vec2<f32>) -> f32 {
    if (code == 0x18181818u) { return 1.; }
    let probes = (vec4(code) >> vec4(0u,8u,16u,24u)) & vec4(255u);
    let f = min(min(probes.x,probes.y),min(probes.z,probes.w)) >> 2u;
    let center = cell + axis(f) * select(-1,1,(f&1u)!=0u);
    let u = select(vec3(1,0,0),vec3(0,0,1),f>=4u);
    let v = select(vec3(0,1,0),vec3(0,0,1),f<2u);
    let a = voxel(center-u)>>31u;
    let b = voxel(center+u)>>31u;
    let c = voxel(center-v)>>31u;
    let d = voxel(center+v)>>31u;
    let levels = vec4(corner_ao(a,c,voxel(center-u-v)>>31u),
                      corner_ao(b,c,voxel(center+u-v)>>31u),
                      corner_ao(a,d,voxel(center-u+v)>>31u),
                      corner_ao(b,d,voxel(center+u+v)>>31u));
    let p = probes & vec4(3u);
    let ao = select(vec4(levels[p.x],levels[p.y],levels[p.z],levels[p.w]),vec4(1.),probes==vec4(24u));
    return dot(ao,vec4(1.-max(st.x,st.y),max(0.,st.x-st.y),min(st.x,st.y),max(0.,st.y-st.x)));
}

struct Hit { q: u32, t: f32, coords: vec2<f32> }

fn navigation_sample(rect: vec4<u32>, uv: vec2<f32>) -> vec4<f32> {
    if (!NEAREST_ONLY && globals.filter_mode != 0u) { return sample_rect(rect, uv); }
    let size = rect.zw - rect.xy;
    let p = vec2<u32>(fract(uv) * vec2<f32>(size));
    return textureLoad(atlas, vec2<i32>(rect.xy + select(p, vec2(0u), p >= size)), 0);
}

fn sample_face(q:u32, attributes:u32, st:vec2<f32>) -> vec4<f32> {
    var color = unpack4x8unorm(grid.words[q+15u]);
    let id = attributes & 65535u;
    if (id < globals.texture_count) {
        let rect = rects[id];
        if (rect.w != 0u) {
            let uv = uv_at(q+12u);
            color *= navigation_sample(rect,uv+st.x*(uv_at(q+13u)-uv)+st.y*(uv_at(q+14u)-uv));
        }
    }
    return color;
}

fn shade_hit(hit: Hit, cell:vec3<i32>, pixel:vec2<f32>) -> vec4<f32> {
    if (hit.q==0u) {return vec4(0.);}
    let q=hit.q;
    let attributes=grid.words[q+16u];
    let id=attributes&65535u;
    if (id < globals.texture_count && rects[id].w == 0u && rects[id].z!=0u) {
        return sample_portal(rects[id],pixel);
    }
    let color=sample_face(q,attributes,hit.coords);
    let light=lighting(cell,grid.words[q+18u]&0x7fffffffu,hit.coords);
    return vec4(color.rgb*bitcast<f32>(grid.words[q+17u])*color.a*light,color.a);
}

fn intersect(model:u32,pos:vec3<f32>,dir:vec3<f32>,cell:vec3<i32>,interval:vec2<f32>,entry_axis:u32,earlier:bool)->Hit {
    let count=grid.words[model]&255u;
    var best=Hit(0u,interval.y,vec2(0.));
    if (count == 0u) {return best;}
    let octant = u32(dir.x < 0.) + 2u*u32(dir.y < 0.) + 4u*u32(dir.z < 0.);
    // Away from grazing angles, the largest normal component outweighs
    // both ignored components (each less than 1e-5 times the largest).
    let grazing = any(abs(dir) < vec3(0.00004));
    let a = pos + dir * interval.x;
    let b = pos + dir * interval.y;
    let low = vec3<u32>(clamp(min(a,b)*12.,vec3(0.),vec3(11.)));
    let high = vec3<u32>(clamp(max(a,b)*12.,vec3(0.),vec3(11.)));
    var group = 0u;
    loop {
      let base = model + 19u + group*85u;
      var mask = select(grid.words[base + octant], 0xffffffffu, grazing)
               & grid.words[base + 8u + entry_axis];
      mask &= grid.words[base+13u+low.x] & grid.words[base+25u+high.x]
            & grid.words[base+37u+low.y] & grid.words[base+49u+high.y]
            & grid.words[base+61u+low.z] & grid.words[base+73u+high.z];
      while (mask != 0u) {
        let i = firstTrailingBit(mask) + group*32u;
        mask &= mask - 1u;
        let q = model + 19u + count*85u + i * 19u;
        let n = triple(q);
        let denom = dot(n, dir);
        if (denom >= -1e-7) { continue; }
        let delta = pos - triple(q+3u);
        let t = -dot(delta,n) / denom;
        if (t > best.t || (t == best.t && (best.q != 0u || !earlier)) || t < interval.x) { continue; }
        let p = delta + dir * t;
        let st = vec2(dot(p,triple(q+6u)), dot(p,triple(q+9u)));
        if (any(st < vec2(-0.0000002)) || any(st > vec2(1.0000002))) { continue; }
        let attributes = grid.words[q+16u];
        let cull = (attributes >> 18u)&7u;
        if (cull != 0u) {
            let f = cull-1u;
            let neighbor = voxel(cell+axis(f)*select(-1,1,(f&1u)!=0u));
            if ((neighbor >> 31u) != 0u || (neighbor != 0u && model_address(unpack_cell(neighbor)&0xffffffu) == model)) {continue;}
        }
        let layer = (attributes >> 16u)&3u;
        if (layer != 0u) {
            let alpha=sample_face(q,attributes,st).a;
            if (alpha<=0. || (layer==1u && alpha<0.5)){continue;}
        }
        best=Hit(q,t,st);
        if(t<=interval.x+0.00002) {return best;}
      }
      group++;
      if (group == count) {break;}
    }
    return best;
}

fn recessed(hit:Hit, cell:vec3<i32>) -> bool {
    let recess = grid.words[hit.q+16u]>>21u;
    if(recess==0u){return false;}
    let row = grid.size.w + 1u + select(0u,65536u,SPARSE) + recess*65u;
    if (grid.words[row] == 3u) {return false;}
    let base = row+1u+(u32(cell[grid.words[row]])&15u)*4u;
    let d = vec4(triple(base),bitcast<f32>(grid.words[base+3u]));
    let st = hit.coords;
    return dot(d,vec4(1.-max(st.x,st.y),max(0.,st.x-st.y),min(st.x,st.y),max(0.,st.y-st.x))) > 0.;
}

fn diagonal_offset(hit:Hit, cell:vec3<i32>) -> f32 {
    let first = grid.size.w+1u+select(0u,65536u,SPARSE);
    let row = first + (grid.words[hit.q+16u]>>21u)*65u;
    let x = row+1u+4u*(u32(cell.x)&15u);
    let z = row+2u+4u*(u32(cell.z)&15u);
    let p = bitcast<vec4<f32>>(vec4(grid.words[x],grid.words[z],grid.words[x+2u],grid.words[z+2u]));
    let n = triple(hit.q);
    let plus = n.x*n.z>0.;
    let err = select(p.xz-p.yw,min(p.xz,p.yw)-(1.-max(p.xz,p.yw)),plus);
    return mix(err.x,err.y,hit.coords.y)*sign(n.x);
}

fn precedes(a:Hit, b:Hit, source:vec3<i32>, winner:vec3<i32>, earlier:bool) -> bool {
    if (b.q == 0u || a.t<b.t-0.000002) {return true;}
    let first = grid.size.w+1u+select(0u,65536u,SPARSE);
    let i=grid.words[a.q+16u]>>21u;
    let j=grid.words[b.q+16u]>>21u;
    if (i!=0u && j!=0u && all(source.xz==winner.xz)
        && grid.words[first+i*65u]==3u && grid.words[first+j*65u]==3u
        && dot(triple(a.q),triple(b.q))>0.99999) {
        let diff=diagonal_offset(a,source)-diagonal_offset(b,winner);
        return diff>0. || (diff==0. && earlier);
    }
    return a.t<b.t || (a.t==b.t && earlier);
}

fn model_address(id: u32) -> u32 {
    if (SPARSE) {return grid.words[grid.size.w+id];}
    return grid.size.w + id;
}

fn row_address(word: u32) -> u32 {
    return grid.size.w+1u+((word&0xffffffu) | ((word&0x7e000000u)>>1u));
}

fn unpack_cell(word: u32) -> u32 {
    if ((word & 0x1000000u) != 0u) {
        return grid.words[row_address(word)];
    }
    return word;
}

struct Liquid {color:vec4<f32>, key:f32}

// Preserve traversal order for equal centroids across batches.
struct Sheet {color:vec4<f32>, key:f32, order:u32}
var<private> cursor_key: f32;
var<private> cursor_order: u32;
var<private> sequence: u32;
var<private> overflow: bool;
var<private> accum: vec4<f32>;
var<private> layers: u32;
override ROLLING:bool=false;
override DENSE_GRID:bool=false;
override GLASS_DETAILS:bool=false;
override OVERSIZED:bool=true;
override METAL_DENSE:bool=false;
var<private> resolved: bool;
var<private> cell_depth: f32;
// A cell entry can be reconstructed exactly from the original boundary
// equations. Only the cell and the tie breaker need to survive a batch.
var<private> checkpoint:vec4<i32>;
const OPAQUE_ALPHA=1.-0x1p-24;

// Grid and BVH hits rebase their intersection at different origins. For
// exact grid planes use the same ray equation so submission order breaks
// ties. Keep the local intersection for sub-block and oblique faces.
fn plane_key(base:vec3<f32>,v:vec3<f32>,n:vec3<f32>,fallback:f32)->f32 {
    let whole=round(base)+round(v);
    let part=(base-round(base))+(v-round(v));
    let a=select(select(2u,1u,abs(n.y)==1.),0u,abs(n.x)==1.);
    if(abs(n[a])==1. && part[a]==0.){
        return (whole[a]-sort_origin[a])/camera.forward[a];
    }
    return fallback;
}

// A visible face spanning multiple blocks changes the sort key for this
// pixel. Replay any earlier intersections with the same key as CPU Exact.
fn require_sample_order() -> bool {
    if(!sample_order){
        sample_order=true;
        restart=sequence!=0u;
        checkpoint=vec4(0);
    }
    return restart;
}

fn before(a:Sheet,b:Sheet) -> bool {
    return a.key < b.key || (a.key == b.key && a.order < b.order);
}

fn insert_ordered(sheet:Sheet) {
    if (cursor_order == 0u || sheet.key > cursor_key ||
        (sheet.key == cursor_key && sheet.order > cursor_order)) {
        retain_sheet(sheet);
    }
}

fn insert_layer(color:vec4<f32>,key:f32) {
    sequence++;
    insert_ordered(Sheet(color,key,sequence | 0x80000000u));
}

fn composite(sheet:Sheet) {
    accum += (1.-accum.a)*sheet.color;
    cursor_key = sheet.key;
    cursor_order = sheet.order;
}

// CPU Exact sorts translucent triangles by centroid. A ray can cross glass
// before the water in its cell even when the water triangle sorts in front.
fn glass_key(hit:Hit, delta:vec3<i32>, dir:vec3<f32>, first_triangle:bool) -> f32 {
    let u=triple(hit.q+6u);
    let v=triple(hit.q+9u);
    let w=select(vec2(1.,2.),vec2(2.,1.),first_triangle);
    let centroid = triple(hit.q+3u)+(w.x*u/dot(u,u)+w.y*v/dot(v,v))/3.;
    return dot(centroid+vec3<f32>(delta),dir);
}

fn fluid_key(face:u32,h:vec4<f32>,at:vec3<f32>,dir:vec3<f32>)->f32 {
    if (face==1u) {
        let middle=select(vec3(0.,h.z,1.),vec3(1.,h.y,0.),at.x>at.z);
        return dot(vec3(1.,h.x+h.w,1.)+middle,dir)/3.;
    }
    if (face==0u) {
        let middle=select(vec3(0.),vec3(1.,0.,1.),at.x+at.z>1.);
        return dot(vec3(1.,0.,1.)+middle,dir)/3.;
    }
    let start=select(select(vec3(0.),vec3(1.,0.,1.),face==3u),
                     select(vec3(0.,0.,1.),vec3(1.,0.,0.),face==5u),face>=4u);
    let tangent=select(vec3(1.,0.,0.),vec3(0.,0.,1.),face>=4u)*select(1.,-1.,face==3u||face==4u);
    let heights=select(select(h.xy,h.wz,face==3u),select(h.zx,h.yw,face==5u),face>=4u);
    let upper=at.y>heights.y*dot(at-start,tangent);
    let center=start+(select(2.,1.,upper)*tangent+vec3(0.,heights.y+select(0.,heights.x,upper),0.))/3.;
    return dot(center,dir);
}

fn fluid_sample(model:u32, face:u32, h:vec4<f32>, at:vec3<f32>, dir:vec3<f32>) -> Liquid {
    let material = model + 3u * face;
    var color = unpack4x8unorm(grid.words[material+1u]);
    let attributes = grid.words[material+2u];
    let id = attributes & 65535u;
    if (id < globals.texture_count) {
        var uv = select(at.xy,at.zy,face>=4u);
        uv = select(vec2(uv.x, 1.-uv.y), at.xz, face<2u);
        if (face == 2u || face == 5u) { uv.x = 1. - uv.x; }
        if (face == 0u) { uv.y = 1. - uv.y; }
        color *= navigation_sample(rects[id],uv);
    }
    let shade = bitcast<f32>(grid.words[material+3u]);
    let key=select(-1e30,fluid_key(face,h,at,dir),attributes>>16u==2u);
    return Liquid(vec4(color.rgb * color.a * shade, color.a),key);
}

// Mesh culling uses the nominal up normal for both top triangles.
// A folded surface can contribute both triangles, even after a side hit.
fn fluid(model:u32, mask:u32, face:u32, visible:bool, dir:vec3<f32>, entry:vec3<f32>, cell:vec3<i32>,
         ptr:u32, limit:f32, origin_depth:f32, entry_depth:f32) -> Liquid {
    var h=vec4(1.);
    var hits=u32(visible);
    var t=vec2(0.);
    if (ptr!=0u) {
        h = vec4(triple(ptr), bitcast<f32>(grid.words[ptr+3u]));
        let a = vec2(h.w-h.z,h.z-h.x);
        let b = vec2(h.y-h.x,h.w-h.y);
        if (face==1u || entry.y>h.x+dot(entry.xz,select(a,b,entry.x>entry.z))) {hits=0u;}
        if (dir.y<0. && (mask&2u)!=0u) {
            let slope = vec2(dot(a,dir.xz),dot(b,dir.xz));
            t = (h.x-entry.y+vec2(dot(a,entry.xz),dot(b,entry.xz))) / (dir.y-slope);
            let d = entry.x-entry.z + t*(dir.x-dir.z);
            // Only a top entry needs slack for a full-height corner.
            // On a side entry that slack would double count the seam.
            let inside=(t>=vec2(select(0.,-0.000001,face==1u))) & (t<vec2(limit));
            hits |= select(0u,2u,inside.x && d.x<=0.) | select(0u,4u,inside.y && d.y>0.);
        }
    }
    while (hits!=0u) {
        let i=firstTrailingBit(hits);
        hits &= hits-1u;
        let advance=select(select(t.y,t.x,i==1u),0.,i==0u);
        let at=entry+dir*advance;
        let sheet=fluid_sample(model,select(1u,face,i==0u),h,at,dir);
        if (sheet.key == -1e30) {
            if(DETAILS){depth_limit=entry_depth+advance;}
            return sheet;
        }
        if (sheet.color.a>0.) {
            var key=sheet.key-origin_depth;
            if(sample_order){key=entry_depth+advance;}
            // A positive rounded entry interval can still start exactly
            // on the opaque display. Sloping tops keep their own depth.
            if(DETAILS && i==0u){
                let n=vec3<f32>(axis(face));
                let corner=grid.base.xyz+vec3<f32>(cell);
                let offset=n*f32(face&1u);
                if(dot(abs(clip_normal),n)==1. && dot(n,corner-clip_point+offset)==0.){continue;}
                if(sample_order){key=plane_key(corner,offset,n,key);}
            }
            insert_layer(sheet.color,key);
        }
    }
    return Liquid(vec4(0.),0.);
}

@vertex
fn fullscreen(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let p = array(vec2(-1., -1.), vec2(3., -1.), vec2(-1., 3.));
    return vec4(p[i], 0., 1.);
}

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

fn trace_blocks(pixel: vec4<f32>) -> vec4<f32> {
    let plane = (pixel.xy - camera.size.xy * 0.5) / camera.right.w;
    var pos = camera.center.xyz - grid.base.xyz + plane.x * camera.right.xyz - plane.y * camera.up.xyz;
    if (OVERVIEW) {pos /= grid.base.w;}
    let size = vec3<f32>(grid.size.xyz);
    let dir = camera.forward.xyz;
    let parallel = abs(dir) < vec3(1e-8);
    if (any(parallel & ((pos < vec3(0.)) | (pos >= size)))) { return vec4(0.); }
    let inv = 1. / select(dir, vec3(1.), parallel);
    let a = -pos * inv;
    let b = (size - pos) * inv;
    let near = select(min(a,b), vec3(-1e30), parallel);
    let far = select(max(a,b), vec3(1e30), parallel);
    let entry_plane = max(near.x, max(near.y, near.z));
    let enter = max(entry_plane, camera.center.w);
    if (enter >= min(far.x, min(far.y, far.z))) { return vec4(0.); }
    block_entry=enter;
    // Keep the original entry for depth ties and transparent sorting. A
    // lone block need not make every entity ray walk the entire air grid.
    if(DETAILS && !SPARSE){
        let bounds=bitcast<u32>(grid.base.w)+1u;
        let lo=triple(bounds)-pos;
        let hi=triple(bounds+3u)-pos;
        let l=lo*inv;
        let h=hi*inv;
        let n=select(min(l,h),vec3(-1e30),parallel);
        let f=select(max(l,h),vec3(1e30),parallel);
        if(any(parallel & ((lo>vec3(0.)) | (hi<vec3(0.)))) ||
           max(n.x,max(n.y,n.z))>min(f.x,min(f.y,f.z))){return vec4(0.);}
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
    let step = select(vec3<i32>(-1), vec3<i32>(1), dir >= vec3(0.));
    var next = boundary_times(cell,anchor,residue,step,inv,parallel);
    var side = near == vec3(enter);
    var travel = 0.;
    var background=vec4(0.);
    var final_hit=Hit(0u,0.,vec2(0.));
    var resumed = false;
    // Sparse block batches can resume at the sort window.
    let resume = SPARSE && !DETAILS;
    if(resume && checkpoint.w!=0 && any(checkpoint.xyz!=cell)){
        cell=checkpoint.xyz;
        let entry=select(boundary_times(cell-step,anchor,residue,step,inv,parallel),vec3(-1e30),parallel);
        travel=max(entry.x,max(entry.y,entry.z));
        side=entry==vec3(travel);
        sequence=u32(checkpoint.w)-1u;
        next=boundary_times(cell,anchor,residue,step,inv,parallel);
    }
    // Dense rays move monotonically. Charge the span at exit and account
    // separately for translucent hits that stay within the same cell.
    let start_cell=cell;
    var repeats=0u;
    // Every iteration crosses a boundary or advances past a translucent hit.
    loop {
        if(ROLLING && !METAL_DENSE && resolved){break;}
        if(!DENSE_GRID && !visit_cell()){break;}
        if(DETAILS && sample_order && travel+enter>cutoff()+2.){overflow=true;break;}
        let c = vec3<u32>(cell);
        var packed: u32;
        if (SPARSE) {
            let address = tile_at(c);
            if ((address>>31u)!=0u) {
                // Extend the first exit axis only. At the first transverse
                // crossing the ray must read the new row's distance.
                let shift = vec3(0u,10u,20u) + select(vec3(0u),vec3(5u),dir>=vec3(0.));
                let runs = vec3<i32>((vec3(address)>>shift)&vec3(31u));
                let corner = (cell & vec3<i32>(-8)) + max(step,vec3<i32>(0))*8;
                let first = select((vec3<f32>(corner-anchor)-residue)*inv,vec3(1e30),parallel);
                let extend = first < min(first.yzx,first.zxy);
                let edge = corner + select(vec3<i32>(0),step*runs*8,extend);
                let far_t = select((vec3<f32>(edge-anchor)-residue)*inv,vec3(1e30),parallel);
                travel = min(far_t.x,min(far_t.y,far_t.z));
                side = far_t == vec3(travel);
                // At a transverse edge, floor(origin + t*dir) can round
                // back into the tile we just left. Classify the nearest
                // integer boundary with the same times used to select t.
                let plane_at=round(residue+dir*travel);
                let crossed=(plane_at-residue)*inv<=vec3(travel);
                let below=select(crossed, !crossed, dir>=vec3(0.));
                let transverse=anchor+vec3<i32>(plane_at)-vec3<i32>(below);
                let boundary=edge+min(step,vec3<i32>(0));
                cell=select(select(transverse,cell,parallel),boundary,side);
                if (any(vec3<u32>(cell) >= grid.size.xyz)) {break;}
                next = boundary_times(cell,anchor,residue,step,inv,parallel);
                continue;
            }
            packed = in_tile(c,address);
        } else {
            // Cross empty cells together before entering the divergent model
            // loop. A link to an overhanging face is nonzero even in air.
            packed = voxel(cell);
            while (packed == 0u) {
                travel = min(next.x,min(next.y,next.z));
                side = next == vec3(travel);
                cell += select(vec3<i32>(0), step, side);
                if (any(vec3<u32>(cell) >= grid.size.xyz)) {break;}
                // Repeated rows can span 65536 cells without a tile skip.
                if(ROWS && !charge(1u)){break;}
                next = boundary_times(cell,anchor,residue,step,inv,parallel);
                packed = voxel(cell);
            }
            if (packed == 0u) {break;}
        }
        let exit_t = min(next.x,min(next.y,next.z));
        if(ROLLING){cell_depth=travel;}
        if(DETAILS && travel+enter>depth_limit+0.00002){break;}
        if (packed != 0u) {
            if (OVERVIEW) {
                let shade = select(select(0.8,0.65,side.x),select(1.,0.5,dir.y > 0.),side.y);
                return vec4(unpack4x8unorm(packed).rgb*shade,1.);
            }
            // Revisit only the overlap with the previous sort window. A
            // model spans at most three cells per axis (grid::encode), so
            // no future centroid can precede a full batch six blocks back.
            // The first mixed pass must find the opaque clip for the BVH.
            if(resume && travel>cutoff()+6. &&
               (cursor_order!=0u || (grid.words[grid.size.w+65536u+65u]&2u)==0u)){
                overflow=true;
                break;
            }
            var word = packed;
            let local = vec3<f32>(anchor-cell) + residue;
            var neighbors = 0u;
            var heights = 0u;
            if (!ROWS && (packed & 0x1000000u) != 0u) {
                let row = row_address(packed);
                word = grid.words[row];
                neighbors = grid.words[row+1u];
                heights = grid.words[row+2u];
            }
            let model = model_address(word & 0xffffffu);
            var closest = Hit(0u,exit_t+0.00002,vec2(0.));
            let lower = select(travel-0.00002,travel,resumed);
            var winner = cell;
            // The owning model has no previous winner to tie-break against.
            // Keep it outside the loop for the less common overhang probes.
            if ((word & 0xffffffu) != 0u && (neighbors&8192u)==0u) {
                var entry_axis = select(select(2u,1u,side.y),0u,side.x);
                if (dot(vec3<u32>(side), vec3(1u)) != 1u) {entry_axis = 3u;}
                closest = intersect(model,local,dir,cell,vec2(lower,closest.t),entry_axis,false);
            }
            neighbors &= ~8192u;
            if (neighbors != 0u) {
              loop {
                let k = firstTrailingBit(neighbors);
                neighbors &= neighbors-1u;
                let source = cell + vec3<i32>(vec3(k%3u,k/3u%3u,k/9u)) - vec3<i32>(1);
                // In one page the mesh visits Y, Z, X. For two neighbours
                // each difference is in -2..2, so base five preserves order.
                let earlier = dot(source-winner,vec3<i32>(1,25,5)) < 0;
                // Each set bit was emitted by a model with an extended face.
                let id = unpack_cell(voxel(source)) & 0xffffffu;
                let h = intersect(model_address(id), vec3<f32>(anchor-source)+residue,dir,source,
                                  vec2(lower,closest.t + select(0.,0.000002,closest.q != 0u)),4u,earlier);
                if (h.q!=0u && precedes(h,closest,source,winner,earlier)) { closest = h; winner = source; }
                if (neighbors == 0u) {break;}
              }
            }
            if(DETAILS && closest.t+enter>depth_limit){closest.q=0u;}
            let solid = closest.q != 0u && (OPAQUE_BLOCKS || ((grid.words[closest.q+16u]>>16u)&3u)!=2u);
            if(resume && !resumed && layers==0u && ((!solid && closest.q!=0u) || (word&0x7e000000u)!=0u)){
                checkpoint=vec4(cell,i32(sequence)+1);
            }
            // Reject invisible fluid before probing the model recess. A
            // sloped top can still be crossed after the first model hit.
            let mask=select(word>>25u,0u,ROWS);
            let z_face=2u + u32(dir.z < 0.);
            let face=select(select(z_face,u32(dir.y < 0.),side.y),4u+u32(dir.x < 0.),side.x);
            let visible=!resumed && (mask & (1u<<face))!=0u && any(side);
            let top=dir.y<0. && (mask&2u)!=0u && heights!=0u;
            if ((visible || top) &&
                (!solid || closest.t > travel + 0.00001 || recessed(closest,winner) ||
                 (closest.t > travel + 0.000001 && dot(abs(triple(closest.q)),vec3<f32>(side)) < 0.99999))) {
                // Stop at the next model hit. A cutout behind glass may
                // occlude water farther along the same cell's ray.
                var limit = min(exit_t,closest.t + select(0.00003,0.,solid))-travel;
                if(DETAILS){limit=min(limit,depth_limit-enter-travel);}
                let entering=!resumed && (!DETAILS || limit>0.);
                let water = fluid(model,mask,select(z_face,face,entering),visible && entering,
                                  dir,local + travel * dir,cell,heights,limit,dot(local,dir),select(travel,enter+travel,DETAILS));
                if(METAL_DENSE && resolved){break;}
                if (water.key == -1e30) {background=water.color;break;}
            }
            // Shade opaque hits together after traversal, so lanes that
            // reach the surface at different steps share the AO work.
            if (solid) {if(DETAILS){depth_limit=enter+closest.t;}final_hit=closest;cell=winner;break;}
            // intersect already tested the translucent texel's alpha.
            if (!OPAQUE_BLOCKS && closest.q!=0u) {
                // When replaying against an opaque display, equal-depth
                // glass fails the CPU's strict translucent depth test.
                if(DETAILS && all(triple(closest.q)==clip_normal) &&
                   dot(clip_normal,(grid.base.xyz+vec3<f32>(winner)-clip_point)+triple(closest.q+3u))==0.){break;}
                let hit=shade_hit(closest,winner,pixel.xy);
                // A translucent quad contributes once on its shared diagonal.
                let diagonal = closest.coords.x - closest.coords.y;
                let half_ulp = 0x1p-24;
                // Metal keeps one sort key throughout a dense grid walk.
                // The rolling window defers retirement until we know if a
                // visible oversized face requires a second pass.
                if(METAL_DENSE){
                    restart=restart || (!sample_order && (grid.words[closest.q+18u]>>31u)!=0u);
                }else if(OVERSIZED && (grid.words[closest.q+18u]>>31u)!=0u && require_sample_order()){return background;}
                var key=glass_key(closest,winner-cell,dir,diagonal>=-half_ulp)-dot(local,dir);
                if(sample_order){
                    // Block-only rays already share the grid entry origin.
                    // Only the BVH needs a common camera-space key.
                    key=closest.t;
                    if(DETAILS){
                        key=plane_key(grid.base.xyz+vec3<f32>(winner),triple(closest.q+3u),triple(closest.q),enter+closest.t);
                    }
                }
                insert_layer(hit,key);
                if(METAL_DENSE && resolved){break;}
                // A second intersection cannot find a later plane on a
                // closed shell. Keep edge ties, spill rows and fluids exact.
                let exhausted=(packed&0x7f000000u)==0u &&
                    (grid.words[model]>>31u)!=0u && dot(vec3<u32>(side),vec3(1u))==1u;
                if (!exhausted && closest.t < exit_t - 0.00003) {
                    if(DENSE_GRID){
                        repeats++;
                        if(repeats==128u){
                            if(!charge(128u)){break;}
                            repeats=0u;
                        }
                    }
                    // At long distances the offset can be less than one ulp.
                    travel = max(closest.t+0.00003,bitcast<f32>(bitcast<u32>(max(0.,closest.t))+1u));
                    resumed = true;
                    continue;
                }
            }
        }
        resumed = false;
        travel = exit_t;
        side = next == vec3(travel);
        cell += select(vec3<i32>(0), step, side);
        if (any(vec3<u32>(cell) >= grid.size.xyz)) { break; }
        next = boundary_times(cell,anchor,residue,step,inv,parallel);
    }
    // A winning overhang can shift the final cell by one on every axis.
    if(DENSE_GRID){_=charge(repeats+4u+u32(dot(abs(cell-start_cell),vec3<i32>(1))));}
    if (final_hit.q!=0u) {
        if(DETAILS){
            clip_normal=triple(final_hit.q);
            clip_point=grid.base.xyz+vec3<f32>(cell)+triple(final_hit.q+3u);
        }
        background=shade_hit(final_hit,cell,pixel.xy);
    }
    return background;
}

fn reset_batch(){
    layers=0u;
    sequence=0u;
    overflow=false;
}

fn trace_batch(pixel:vec4<f32>)->vec4<f32>{
    let plane=(pixel.xy-camera.size.xy*0.5)/camera.right.w;
    sort_origin=camera.center.xyz+plane.x*camera.right.xyz-plane.y*camera.up.xyz;
    depth_limit=1e30;
    clip_normal=vec3(0.);
    block_entry=0.;
    if(!DETAILS){return trace_blocks(pixel);}
    let header=grid.size.w+1u+select(0u,65536u,SPARSE);
    let roots=entry_word(header+45u);
    let occupied=SPARSE || grid.words[header+63u]!=0u;
    // The block clip rejects hidden entities. A closer opaque entity
    // invalidates any glass already collected behind it.
    var block=vec4(0.);
    var clipped=false;
    loop {
        if(occupied){
            let hit=trace_blocks(pixel);
            if(restart){return hit;}
            if(!clipped || hit.a>0.){block=hit;}
        }
        if(clipped || roots.x==roots.y){break;}
        let front=detail_tree(pixel.xy,roots.x,roots.y,false);
        if(front.a==0.){break;}
        block=front;
        if(sequence==0u){break;}
        reset_batch();
        clipped=true;
    }
    if(GLASS_DETAILS && roots.y!=roots.z){_=detail_tree(pixel.xy,roots.y,roots.z,true);}
    return block;
}

fn ray(pixel:vec4<f32>) -> vec4<f32> {
    if (OPAQUE_BLOCKS) {
        depth_limit=1e30;
        let color=trace_blocks(pixel);
        return floor(color*255.+0.5)/255.;
    }
    let background=trace_layers(pixel);
    let color=accum+(1.-accum.a)*background;
    // Match CPU to_u8 at half-byte boundaries before hardware UNORM conversion.
    return floor(color * 255. + 0.5) / 255.;
}

@group(2) @binding(1) var output_image: texture_storage_2d<rgba8unorm, write>;

override GROUP_X: u32 = 8u;
override GROUP_Y: u32 = 8u;
var<private> lane:u32;
@compute @workgroup_size(GROUP_X,GROUP_Y)
fn trace_compute(@builtin(global_invocation_id) id: vec3<u32>, @builtin(local_invocation_index) index:u32) {
    lane=index;
    let pixel=id.xy+vec2<u32>(camera.size.zw);
    if (any(pixel >= vec2<u32>(camera.size.xy))) { return; }
    let color = ray(vec4(vec2<f32>(pixel)+0.5,0.,1.));
    if(MEASURE_WORK){_=atomicAdd(&status,4u*work);}
    let bg = unpack4x8unorm(u32(camera.up.w) | (u32(camera.forward.w)<<16u));
    textureStore(output_image, pixel, color + (1.-color.a)*vec4(bg.rgb*bg.a,bg.a));
    if(all(id.xy==vec2(0u))){complete();}
}
