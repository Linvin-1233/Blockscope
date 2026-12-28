// Cull only if every possible pixel center lies strictly behind a certified
// opaque sample. Copy original records in order, not regenerated vertices.
struct Camera {
    right: vec4<f32>, up: vec4<f32>, forward: vec4<f32>, center: vec4<f32>, size: vec4<f32>,
};
struct Task {
    first: u32, count: u32, output: u32, bank: u32,
    origin: vec3<f32>, base_vertex: u32,
};
struct Jobs {
    limit: f32, shared_records: u32, unused2: u32, unused3: u32,
    data: array<Task>,
};
@group(0) @binding(0) var<uniform> camera: Camera;
@group(0) @binding(1) var<storage,read> blocks: array<vec2<f32>>;
// Both packed record strides are multiples of eight bytes.
@group(0) @binding(2) var<storage, read> source: array<vec2<u32>>;
@group(0) @binding(3) var<storage, read> rows: array<vec4<u32>>;
@group(0) @binding(4) var<storage, read> jobs: Jobs;
@group(0) @binding(5) var<storage, read_write> output: array<u32>;

fn bounds(id: u32) -> vec2<f32> {
    let p = bitcast<vec4<f32>>(rows[id]);
    let lo = min(p.xy, p.zw);
    let hi = max(p.xy, p.zw);
    return vec2<f32>(min(lo.x, lo.y), max(hi.x, hi.y));
}

fn unpack_grid(p: u32) -> vec3<i32> {
    return vec3<i32>(i32(p << 22u), i32(p << 12u), i32(p << 2u)) >> vec3<u32>(22u);
}

fn visible(job: Task, i: u32) -> bool {
    if (jobs.limit < 0.0) { return true; }
    var a: vec3<f32>;
    var b: vec3<f32>;
    var xy: u32;
    var z: u32;
    var size: u32;
    var axis: u32;
    var origin = job.origin;
    if (jobs.shared_records != 0u) {
        let pair = source[job.first + i];
        let row = pair.y & 0xffffffu;
        xy = pair.x;
        if (job.bank == 0xffffffffu) {
            let style = rows[row];
            size = style.y;
            axis = (style.z >> 17u) & 3u;
        } else {
            let x = bitcast<vec2<f32>>(rows[job.bank + (xy & 65535u)].xy);
            let y = bitcast<vec2<f32>>(rows[job.bank + (xy >> 16u)].xy);
            let depth = bitcast<vec2<f32>>(rows[row + 1u].yz);
            a = origin + vec3<f32>(x.x, y.x, depth.x);
            b = origin + vec3<f32>(x.y, y.y, depth.y);
        }
    } else if (job.bank == 0xffffffffu) {
        let at = (job.first + i) * 4u;
        let position = source[at];
        xy = position.x;
        z = position.y;
        size = source[at + 2u].x;
        axis = (source[at + 3u].y >> 17u) & 3u;
    } else {
        let at = (job.first + i) * 3u;
        let coordinates = source[at];
        xy = coordinates.x;
        z = coordinates.y;
        origin = bitcast<vec3<f32>>(rows[job.bank + (source[at + 1u].x & 65535u)].xyz);
    }
    if (job.bank == 0xffffffffu) {
        let u = f32(size & 65535u);
        let v = f32(size >> 16u);
        let ext = vec3<f32>(select(v, 0.0, axis == 0u), select(u, 0.0, axis == 1u),
                            select(select(v, u, axis == 1u), 0.0, axis == 2u));
        var xyz = vec3<i32>(i32(xy << 16u) >> 16u, i32(xy) >> 16u, i32(z << 16u) >> 16u);
        if (jobs.shared_records != 0u) { xyz = unpack_grid(xy); }
        a = job.origin + vec3<f32>(xyz) / 16.0;
        b = a + ext / 16.0;
    } else if (jobs.shared_records == 0u) {
        let x = bounds(job.bank + (xy & 65535u));
        let y = bounds(job.bank + (xy >> 16u));
        let depth = bounds(job.bank + (z & 65535u));
        a = origin + vec3<f32>(x.x, y.x, depth.x);
        b = origin + vec3<f32>(x.y, y.y, depth.y);
    }
    let center = 0.5 * (a + b) - camera.center.xyz;
    let radius = 0.5 * (b - a);
    let s = camera.right.w;
    let p = camera.size.xy * 0.5 + vec2<f32>(dot(center, camera.right.xyz), -dot(center, camera.up.xyz)) * s;
    let extent = vec2<f32>(dot(radius, abs(camera.right.xyz)), dot(radius, abs(camera.up.xyz))) * s + 0.0625;
    let lo = vec2<i32>(clamp(p - extent + 0.5, vec2<f32>(0.0), camera.size.xy));
    let hi = vec2<i32>(clamp(p + extent + 0.5, vec2<f32>(0.0), camera.size.xy));
    if (any(lo >= hi)) { return false; }
    let depth = dot(center, camera.forward.xyz) - dot(radius, abs(camera.forward.xyz));
    let near = clamp((depth - camera.size.z) / camera.size.w, 0.0, 0.999999) - 0.0001;
    let stride = (i32(camera.size.x) + 1) / 2;
    let u = lo / 2;
    let v = (hi - 1) / 2;
    // At overview scale almost every rectangle touches at most two rows
    // and columns. Issue independent loads without a divergent inner loop.
    if (all(v - u <= vec2<i32>(1))) {
        let ul = u.y * stride;
        let vl = v.y * stride;
        let m = max(max(blocks[ul + u.x], blocks[ul + v.x]),
                    max(blocks[vl + u.x], blocks[vl + v.x]));
        return near <= m.x || (m.y > jobs.limit && near <= m.y);
    }
    if (any(v - u > vec2<i32>(4))) { return true; }
    for (var y = u.y; y <= v.y; y++) {
        for (var x = u.x; x <= v.x; x++) {
            let proof = blocks[y * stride + x];
            if (near <= proof.x || (proof.y > jobs.limit && near <= proof.y)) { return true; }
        }
    }
    return false;
}

// Restore the original vertex bytes only for survivors. The compact pipeline
// addresses its origin by base vertex; indexed records carry the row inline.
fn expand(job: Task, i: u32, dst: u32) {
    let pair = source[job.first + i];
    let row = pair.y & 0xffffffu;
    let ao = pair.y >> 24u;
    let a = rows[row];
    let b = rows[row + 1u];
    if (job.bank == 0xffffffffu) {
        let xyz = vec3<u32>(unpack_grid(pair.x)) & vec3<u32>(65535u);
        output[dst] = xyz.x | (xyz.y << 16u);
        output[dst + 1u] = xyz.z;
        output[dst + 2u] = b.x;
        output[dst + 3u] = b.y;
        output[dst + 4u] = a.y;
        output[dst + 5u] = a.w;
        output[dst + 6u] = (ao & 3u) | ((ao & 12u) << 6u) | ((ao & 48u) << 12u) | ((ao & 192u) << 18u);
        output[dst + 7u] = a.z;
    } else {
        output[dst] = pair.x;
        output[dst + 1u] = a.x;
        output[dst + 2u] = a.y | job.base_vertex;
        output[dst + 3u] = a.w;
        output[dst + 4u] = b.x;
        output[dst + 5u] = a.z | (ao << 8u);
    }
}

// One independent, ordered command per 2048 records. Each of the first
// eight lanes counts one block of 256, then lane zero scans those totals.
var<workgroup> mask: array<atomic<u32>, 64>;
var<workgroup> prefix: array<u32, 64>;
@compute @workgroup_size(256)
fn filter_records(@builtin(workgroup_id) id: vec3<u32>, @builtin(local_invocation_index) lane: u32) {
    let job = jobs.data[id.x];
    var bits = 0u;
    for (var i = lane; i < job.count; i += 256u) {
        if (visible(job, i)) {
            atomicOr(&mask[i >> 5u], 1u << (i & 31u));
            bits |= 1u << (i >> 8u);
        }
    }
    workgroupBarrier();
    if (lane < 8u) {
        var sum = 0u;
        let start = lane * 8u;
        for (var j = 0u; j < 8u; j++) {
            if (j != 0u) { prefix[start + j] = sum; }
            sum += countOneBits(atomicLoad(&mask[start + j]));
        }
        prefix[start] = sum;
    }
    workgroupBarrier();
    if (lane == 0u) {
        var count = 0u;
        for (var i = 0u; i < 64u; i += 8u) {
            let sum = prefix[i];
            prefix[i] = count;
            count += sum;
        }
        let base = id.x * 5u;
        output[base] = 6u;
        output[base + 1u] = count;
        output[base + 2u] = 0u;
        output[base + 3u] = select(0u, job.base_vertex, job.bank == 0xffffffffu);
        output[base + 4u] = job.output;
    }
    workgroupBarrier();
    let stride = select(6u, 8u, job.bank == 0xffffffffu);
    while (bits != 0u) {
        let i = lane + firstTrailingBit(bits) * 256u;
        bits &= bits - 1u;
        let word = i >> 5u;
        let below = (1u << (i & 31u)) - 1u;
        let offset = prefix[word & ~7u] + select(prefix[word], 0u, (word & 7u) == 0u);
        let pos = offset + countOneBits(atomicLoad(&mask[word]) & below);
        let src = (job.first + i) * stride;
        let dst = (job.output + pos) * stride;
        if (jobs.shared_records != 0u) {
            expand(job, i, dst);
            continue;
        }
        for (var j = 0u; j < stride; j += 2u) {
            let pair = source[(src + j) / 2u];
            output[dst + j] = pair.x;
            output[dst + j + 1u] = pair.y;
        }
    }
}
