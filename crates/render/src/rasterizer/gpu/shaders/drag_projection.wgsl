// One workgroup per distinct 32-face layout, shared across materials and cells.
struct Grid { base: vec4<f32>, size: vec4<u32>, words: array<u32> };
struct View { right: vec4<f32>, up: vec4<f32>, forward: vec4<f32> };
@group(0) @binding(0) var<storage, read_write> grid: Grid;
@group(0) @binding(1) var<uniform> camera: View;
var<workgroup> spans: array<vec3<u32>, 32>;

// The first word counts all exceptions, including those outside the queue.
// Leave the original 2D dispatch intact on overflow. Even an empty list
// needs one group to signal frame completion.
override REPLAY_LANES: u32 = 64u;
override SHEET_KEYS: bool = false;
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

fn coverage(q: u32, dir: vec3<f32>) -> vec3<u32> {
    let n = triple(q);
    // The octant mask cannot reject every rotated backface. Leave a margin
    // around tangency for the exact denominator test in the trace pass.
    if (dot(n,dir) > 1e-6) { return vec3(0u); }
    let u = triple(q+6u);
    let v = triple(q+9u);
    // Invert the same plane and two dot products used in intersect. Do not
    // assume perfect orthogonality after rotation or reject degenerate faces.
    let det = dot(u, cross(v,n));
    if (abs(det) <= 0.5 * length(u) * length(v)) { return vec3(0xffffffffu); }
    let du = project(cross(v,n)/det, dir);
    let dv = project(cross(n,u)/det, dir);
    let center = vec3(0.5) + project(triple(q+3u)-vec3(0.5), dir) + 0.5*(du+dv);
    // Cover f32 cancellation on short rays (at most 1024 crossings). Clamp
    // both ends so the outer bins also cover probes from neighbouring cells.
    let radius = 0.5*(abs(du)+abs(dv)) + vec3(0.002);
    let lo = vec3<u32>(clamp((center-radius)*32.,vec3(0.),vec3(31.)));
    let hi = vec3<u32>(clamp((center+radius)*32.,vec3(0.),vec3(31.)));
    return (vec3(0xffffffffu) << lo) & (vec3(0xffffffffu) >> (vec3(31u)-hi));
}

@compute @workgroup_size(32)
fn project_groups(@builtin(workgroup_id) g: vec3<u32>, @builtin(local_invocation_index) lane: u32) {
    let base = grid.words[grid.size.w+60u] + g.x*104u;
    let source = grid.words[base];
    let all_faces = grid.words[source+11u];
    let dir = camera.forward.xyz;
    let octant = u32(dir.x<0.) + 2u*u32(dir.y<0.) + 4u*u32(dir.z<0.);
    let grazing = any(abs(dir)<vec3(0.00004));
    let candidates = select(grid.words[source+octant], all_faces, grazing);
    if (lane<5u) { grid.words[base+3u+lane] = candidates & grid.words[source+8u+lane]; }
    if ((all_faces & (1u<<lane)) != 0u) {
        let q=grid.words[base+1u]+19u*lane;
        spans[lane] = coverage(q, dir);
        // All materials in the group have bit-identical face bases. Compute
        // their two centroid depths once per camera, as in glass_key.
        if (SHEET_KEYS && grid.words[base+2u]!=0u) {
            let u=triple(q+6u);
            let v=triple(q+9u);
            let o=triple(q+3u);
            let first=o+(2.*u/dot(u,u)+v/dot(v,v))/3.;
            let second=o+(u/dot(u,u)+2.*v/dot(v,v))/3.;
            let addr=grid.words[base+2u]+2u*lane;
            grid.words[addr]=bitcast<u32>(dot(second,dir));
            grid.words[addr+1u]=bitcast<u32>(dot(first,dir));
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
