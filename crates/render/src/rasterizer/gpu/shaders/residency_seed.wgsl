// The grid is a directory of real opaque rectangles, not a voxel model.
// A ray can miss any number of them without affecting correctness.
struct Camera {
    right: vec4<f32>, up: vec4<f32>, forward: vec4<f32>, center: vec4<f32>, size: vec4<f32>,
};
struct Grid { base: vec4<f32>, pages: vec4<u32> };
struct Hits { vertices: u32, count: atomic<u32>, first: vec2<u32>, data: array<vec2<u32>> };
@group(0) @binding(0) var<uniform> camera: Camera;
@group(0) @binding(1) var<uniform> grid: Grid;
@group(0) @binding(2) var<storage, read> cells: array<u32>;
@group(0) @binding(3) var<storage, read_write> hits: Hits;
@group(0) @binding(4) var<storage, read> limits: array<f32>;

fn page_index(cell: vec3<u32>) -> u32 {
    let p = cell >> vec3<u32>(4u);
    return p.x + grid.pages.x * (p.y + grid.pages.y * p.z);
}

fn candidate(row: u32, axis: u32, ray: vec3<f32>, inv: vec3<f32>, p: vec3<f32>) -> u32 {
    let side = axis * 2u + u32(ray.x < 0.0);
    let rect = cells[row + side];
    let t = (f32(rect & 31u) - p.x) * inv.x;
    let at = p.yz + t * ray.yz;
    let lo = vec2<f32>(vec2<u32>(rect >> 5u, rect >> 10u) & vec2<u32>(31u));
    let hi = vec2<f32>(vec2<u32>(rect >> 15u, rect >> 20u) & vec2<u32>(31u));
    let inset = 0.18 / (abs(ray.x) * camera.right.w);
    return select(0u, rect | (axis << 25u), all(at > lo + inset) && all(at < hi - inset));
}

@compute @workgroup_size(8, 8)
fn trace(@builtin(global_invocation_id) id: vec3<u32>) {
    if (any(id.xy >= vec2<u32>(camera.size.xy))) { return; }
    let screen = (vec2<f32>(id.xy) + 0.5 - camera.size.xy * 0.5) / camera.right.w;
    let pos = camera.center.xyz - grid.base.xyz + screen.x * camera.right.xyz - screen.y * camera.up.xyz;
    // Parallel views use the normal depth-band path.
    let dir = camera.forward.xyz;
    let inv = 1.0 / dir;
    let size = vec3<f32>(grid.pages.xyz * 16u);
    let t0 = -pos * inv;
    let t1 = (size - pos) * inv;
    let near = min(t0, t1);
    let far = max(t0, t1);
    let enter = max(near.x, max(near.y, near.z));
    if (enter >= min(far.x, min(far.y, far.z))) { return; }
    let origin = pos + dir * enter;
    var cell = vec3<i32>(clamp(floor(origin), vec3<f32>(0.0), size - 1.0));
    let step = select(vec3<i32>(-1), vec3<i32>(1), dir >= vec3<f32>(0.0));
    var next = (vec3<f32>(cell + max(step, vec3<i32>(0))) - origin) * inv;
    for (var i = 0u; i < 96u; i++) {
        let c = vec3<u32>(cell);
        let local = c & vec3<u32>(15u);
        let row = cells[page_index(c) * 4096u + local.x + 16u * (local.y + 16u * local.z)];
        if (row != 0u) {
            let p = (origin - vec3<f32>(cell)) * 16.0;
            var code = candidate(row, 0u, dir, inv, p);
            if (code == 0u) { code = candidate(row, 1u, dir.yzx, inv.yzx, p.yzx); }
            if (code == 0u) { code = candidate(row, 2u, dir.zxy, inv.zxy, p.zxy); }
            if (code != 0u) {
                let slot = atomicAdd(&hits.count, 1u);
                hits.data[slot] = vec2<u32>(c.x | (c.y << 8u) | (c.z << 16u), code);
                return;
            }
        }
        let advance = next <= min(next.yzx, next.zxy);
        cell += select(vec3<i32>(0), step, advance);
        if (any(vec3<u32>(cell) >= grid.pages.xyz * 16u)) { break; }
        next += select(vec3<f32>(0.0), abs(inv), advance);
    }
}

struct Vertex {
    @builtin(position) pos: vec4<f32>,
    @location(0) @interpolate(flat) limit: f32,
    @location(1) @interpolate(flat) far: f32,
};

// Draw the chosen rectangle with the same orthographic projection and sample
// coverage as the actual mesh. A hole still has clear depth, even at a grazing
// angle or where selection disagrees with rasterizer subpixel rounding.
@vertex
fn project(@location(0) hit: vec2<u32>, @builtin(vertex_index) vertex: u32) -> Vertex {
    let c = vec3<u32>(hit.x, hit.x >> 8u, hit.x >> 16u) & vec3<u32>(255u);
    let q = hit.y;
    let corner = array<u32, 6>(0u, 1u, 2u, 0u, 2u, 3u)[vertex];
    let x = select(q >> 5u, q >> 15u, corner == 1u || corner == 2u);
    // Retain the mesh diagonal even for a subpixel projection.
    let y = select(q >> 10u, q >> 20u, (corner >= 2u) != ((q & (1u << 27u)) != 0u));
    let face = vec3<f32>(vec3<u32>(q, x, y) & vec3<u32>(31u)) / 16.0;
    let axis = (q >> 25u) & 3u;
    let delta = select(select(face, face.zxy, axis == 1u), face.yzx, axis == 2u);
    let relative = grid.base.xyz + vec3<f32>(c) + delta - camera.center.xyz;
    let screen = vec2<f32>(dot(relative, camera.right.xyz), dot(relative, camera.up.xyz));
    let depth = (dot(relative, camera.forward.xyz) - camera.size.z) / camera.size.w;
    var out: Vertex;
    out.pos = vec4<f32>(screen * camera.right.w / (camera.size.xy * 0.5), clamp(depth, 0.0, 0.999999), 1.0);
    out.limit = limits[page_index(c)];
    // Bound the entire face, even when grazing-angle interpolation is unstable.
    let lo = vec3<f32>(vec3<u32>(q, q >> 5u, q >> 10u) & vec3<u32>(31u)) / 16.0;
    let hi = vec3<f32>(vec3<u32>(q, q >> 15u, q >> 20u) & vec3<u32>(31u)) / 16.0;
    let f = camera.forward.xyz;
    let ray = select(select(f, f.yzx, axis == 1u), f.zxy, axis == 2u);
    let far = select(lo, hi, ray > vec3<f32>(0.0));
    out.far = depth + dot(far - face, ray) / camera.size.w;
    return out;
}

@fragment
fn proof(input: Vertex) -> @location(0) vec2<f32> {
    return vec2<f32>(max(input.pos.z, input.far), input.limit);
}

// Split each page into 4x4x4 boxes. Only skip it if every possible sample
// of every box is behind an opaque surface. Before the blocker's band, it
// must also be too far to affect any intervening admission test.
@group(0) @binding(5) var coverage: texture_2d<f32>;
@group(0) @binding(6) var<storage, read_write> visible: array<atomic<u32>>;
@group(0) @binding(7) var<storage, read_write> blocks: array<vec2<f32>>;

@compute @workgroup_size(8,8)
fn reduce(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = textureDimensions(coverage);
    let at = id.xy * 2u;
    if (any(at >= size)) {return;}
    let edge = min(at + 1u, size - 1u);
    let m = max(textureLoad(coverage, at, 0).xy, textureLoad(coverage, edge, 0).xy);
    let n = max(textureLoad(coverage, vec2<u32>(at.x,edge.y), 0).xy,
                textureLoad(coverage, vec2<u32>(edge.x,at.y), 0).xy);
    blocks[id.y * ((size.x + 1u) / 2u) + id.x] = max(m,n);
}

@compute @workgroup_size(64)
fn pages(@builtin(workgroup_id) group: vec3<u32>, @builtin(local_invocation_index) lane: u32) {
    let index = group.x;
    let limit = limits[index];
    if (limit < -1.0) {return;}
    let page = vec3<u32>(index % grid.pages.x, (index / grid.pages.x) % grid.pages.y,
                         index / (grid.pages.x * grid.pages.y));
    let offset = grid.base.xyz + vec3<f32>(page * 16u) - camera.center.xyz;
    let i = grid.pages.w + index * 6u;
    let a = bitcast<vec3<f32>>(vec3<u32>(cells[i],cells[i+1u],cells[i+2u]));
    let b = bitcast<vec3<f32>>(vec3<u32>(cells[i+3u],cells[i+4u],cells[i+5u]));
    let radius = (b-a) * 0.125;
    let box_id = vec3<u32>(lane, lane >> 2u, lane >> 4u) & vec3<u32>(3u);
    let center = offset + a + radius * (vec3<f32>(box_id) * 2.0 + 1.0);
    let p = camera.size.xy * 0.5 + camera.right.w * vec2<f32>(dot(center,camera.right.xyz),
                                                                   -dot(center,camera.up.xyz));
    let extent = camera.right.w * vec2<f32>(dot(radius,abs(camera.right.xyz)),
                                           dot(radius,abs(camera.up.xyz))) + 0.0625;
    let lo = vec2<i32>(clamp(p - extent + 0.5, vec2<f32>(0.0), camera.size.xy));
    let hi = vec2<i32>(clamp(p + extent + 0.5, vec2<f32>(0.0), camera.size.xy));
    let z = dot(center, camera.forward.xyz) - dot(radius, abs(camera.forward.xyz));
    let near = clamp((z - camera.size.z) / camera.size.w, 0.0, 0.999999) - 0.0001;
    let stride = (i32(camera.size.x) + 1) / 2;
    for (var y = lo.y / 2; y * 2 < hi.y; y++) {
        for (var x = lo.x / 2; x * 2 < hi.x; x++) {
            let m = blocks[y * stride + x];
            if (near > m.x && (m.y <= limit || near > m.y)) {continue;}
            let edge = vec2<i32>(x,y) * 2;
            let a0 = max(edge,lo);
            let b0 = min(edge + 2,hi);
            for (var j = a0.y; j < b0.y; j++) {
                for (var k = a0.x; k < b0.x; k++) {
                    let at = textureLoad(coverage, vec2<i32>(k,j), 0).xy;
                    if (near <= at.x || (at.y > limit && near <= at.y)) {
                        atomicStore(&visible[index],1u);
                        return;
                    }
                }
            }
        }
    }
}
