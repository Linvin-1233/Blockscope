// Compact instanced path for axis-aligned quads on the 1/16 grid.
//
// One instance is a 32-byte CompactQuad. The vertex shader rebuilds the
// corner from (origin, size) with a constant corner table selected by the
// face-group pipeline constant, so there is no per-vertex corner selection
// branch and no normal unpacking. The clip-position arithmetic is identical
// to instance.wgsl so the image is byte-for-byte the same at the same camera.
//
// Texture sampling mirrors shader.wgsl so atlas edges, wrapping, and filtering
// stay identical between the geometry paths.
//
// `fs_wboit` is the translucent counterpart: same vertex shader, WBOIT
// accumulate/reveal output. The pipeline is built with the compact layout and
// the `FACE_GROUP` override, exactly like the opaque pipelines.

struct Globals {
    filter_mode: u32,
    _pad0: u32,
    _pad1: u32,
    _pad2: u32,
};

struct Camera {
    right: vec4<f32>,
    up: vec4<f32>,
    forward: vec4<f32>,
    center: vec4<f32>,
    size: vec4<f32>,
};

// Region origin relative to the frame origin, in blocks. One slot per region
// in a uniform buffer addressed with a dynamic offset.
struct Region {
    origin: vec4<f32>,
};

// Face shade per face group, computed once on the CPU with the same
// `LightingProfile::face_shade` as the full record path. Keeping the value
// on the CPU avoids shader FMA differences changing the last bit.
struct FaceShades {
    shades: array<vec4<f32>, 6>,
};

@group(0) @binding(0) var atlas: texture_2d<f32>;
@group(0) @binding(1) var<uniform> globals: Globals;
@group(0) @binding(2) var<storage, read> rects: array<vec4<u32>>;
@group(1) @binding(0) var<uniform> camera: Camera;
@group(2) @binding(0) var<uniform> region: Region;
@group(3) @binding(0) var<uniform> face_shades: FaceShades;

// Face group: 0..=5 for -X,+X,-Y,+Y,-Z,+Z. Set per pipeline.
override FACE_GROUP: u32 = 5u;

struct VertexInput {
    @location(0) origin: vec4<i32>,
    @location(1) uv_rect: vec4<i32>,
    @location(2) size: vec2<u32>,
    @location(3) color: vec4<f32>,
    @location(4) ao: vec4<u32>,
    @location(5) texture: u32,
    @location(6) packed: u32,
};

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) color: vec4<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) @interpolate(flat) texture: u32,
    @location(3) @interpolate(flat) flags: u32,
};

const UV_SCALE: f32 = 4096.0;
// Must match `compact::PACK_CUTOUT` (1 << 3). Bits 0..=2 are the face
// group, so masking bit 0 made the alpha test depend on which face a
// quad is on: it never ran on -X/-Y/-Z and ran on every quad of
// +X/+Y/+Z.
const FLAG_CUTOUT: u32 = 1u << 3u;
const PACK_SHADE_OFF: u32 = 1u << 5u;
const SIXTEENTHS: f32 = 1.0 / 16.0;

// Corner layout per face group, mirroring compact.rs. The mesh emits corners
// in a winding that depends on the normal sign, so each group needs its own
// (u axis, v axis) and per-corner (max u, max v) flags.
fn layout_axes(group: u32) -> vec2<u32> {
    if (group <= 1u) {
        return vec2<u32>(1u, 2u);
    }
    if (group <= 3u) {
        return vec2<u32>(2u, 0u);
    }
    return vec2<u32>(1u, 0u);
}

fn layout_signs(group: u32, corner: u32) -> vec2<bool> {
    // Four corners per group in order 0,1,2,3. Each entry is (max u, max v),
    // copied from `corner_layout` in compact.rs.
    var x = false;
    var y = false;
    if (group == 0u) {
        x = corner == 1u || corner == 2u;
        y = corner == 0u || corner == 1u;
    } else if (group == 1u) {
        x = corner == 1u || corner == 2u;
        y = corner == 2u || corner == 3u;
    } else if (group == 2u) {
        x = corner == 0u || corner == 3u;
        y = corner == 2u || corner == 3u;
    } else if (group == 3u) {
        x = corner == 1u || corner == 2u;
        y = corner == 2u || corner == 3u;
    } else if (group == 4u) {
        x = corner == 1u || corner == 2u;
        y = corner == 2u || corner == 3u;
    } else {
        x = corner == 1u || corner == 2u;
        y = corner == 0u || corner == 1u;
    }
    return vec2<bool>(x, y);
}

// Corner order is bottom-left, bottom-right, top-right, top-left. The two
// triangles are 0-1-2 and 0-2-3, so the corner index for a vertex index is
// 0,1,2,0,2,3.
fn corner_index(vertex_index: u32) -> u32 {
    if (vertex_index == 3u) {
        return 0u;
    }
    if (vertex_index == 4u) {
        return 2u;
    }
    if (vertex_index == 5u) {
        return 3u;
    }
    return vertex_index;
}

// Tangent axes (u, v) for each face group, matching compact.rs.
fn tangent_axes(group: u32) -> vec2<u32> {
    if (group <= 1u) {
        return vec2<u32>(2u, 1u);
    }
    if (group <= 3u) {
        return vec2<u32>(0u, 2u);
    }
    return vec2<u32>(0u, 1u);
}

fn ao_factor(level: u32) -> f32 {
    if (level == 0u) {
        return 0.55;
    }
    if (level == 1u) {
        return 0.55 + 0.45 * (1.0 - 2.0 / 3.0);
    }
    if (level == 2u) {
        return 0.55 + 0.45 * (1.0 - 1.0 / 3.0);
    }
    return 1.0;
}

@vertex
fn vs_main(input: VertexInput, @builtin(vertex_index) vertex_index: u32) -> VertexOutput {
    let corner = corner_index(vertex_index);
    let axes = layout_axes(FACE_GROUP);
    let signs = layout_signs(FACE_GROUP, corner);
    let normal_axis = FACE_GROUP / 2u;

    // Region-local corner in blocks. Each term is an exact f32 (integer or
    // multiple of 1/16), so the sum matches the page_offset + local path
    // in instance.wgsl exactly.
    var local = vec3<f32>(0.0);
    local[normal_axis] = f32(input.origin[normal_axis]) * SIXTEENTHS;
    let u_extent = select(0.0, f32(input.size.x), signs.x);
    let v_extent = select(0.0, f32(input.size.y), signs.y);
    local[axes.x] = (f32(input.origin[axes.x]) + u_extent) * SIXTEENTHS;
    local[axes.y] = (f32(input.origin[axes.y]) + v_extent) * SIXTEENTHS;

    let relative = region.origin.xyz + local - camera.center.xyz;
    let x = dot(relative, camera.right.xyz);
    let y = dot(relative, camera.up.xyz);
    let depth = dot(relative, camera.forward.xyz);
    let half_width = camera.size.x * 0.5;
    let half_height = camera.size.y * 0.5;
    let clip_x = x * camera.right.w / half_width;
    // CPU screen y is height/2 - y*scale; wgpu clip +Y points up, so the
    // double flip cancels and this term is positive.
    let clip_y = y * camera.right.w / half_height;
    let clip_z = (depth - camera.size.z) / camera.size.w;

    let ao_levels = array<u32, 4>(input.ao.x, input.ao.y, input.ao.z, input.ao.w);
    let ao = ao_factor(ao_levels[corner]);
    let shade = select(face_shades.shades[FACE_GROUP].x, 1.0, (input.packed & PACK_SHADE_OFF) != 0u);

    // The region builder already culled face groups by camera forward, and
    // the pipeline is per face group, so no per-vertex backface test is
    // needed here. Keep the same clip z clamp for depth parity.
    var out: VertexOutput;
    out.clip_position = vec4<f32>(clip_x, clip_y, clamp(clip_z, 0.0, 0.999999), 1.0);
    out.color = vec4<f32>(input.color.rgb * shade * ao, input.color.a);
    // Integer UV arithmetic mirrors the per-corner i32 UVs in instance.wgsl.
    // The UV corner order is `corner_uvs` in compact.rs, which is by corner
    // index and not by the position layout: corner 0 is (u0, v0), 1 is
    // (u0, v0 + dv), 2 is (u0 + du, v0 + dv), 3 is (u0 + du, v0). The
    // position `signs` say which tangent extreme a corner sits at, which is
    // a different thing; selecting the UV step with them rotated the
    // texture on every face group whose sign table is not the UV order
    // (all but -Z). `qualify` verifies the record against the quad's UVs by
    // index, so the index is what the shader must use.
    let uv_step = vec2<i32>(
        select(0, input.uv_rect.z, corner >= 2u),
        select(0, input.uv_rect.w, corner == 1u || corner == 2u),
    );
    let uv_i = input.uv_rect.xy + uv_step;
    out.uv = vec2<f32>(uv_i) / UV_SCALE;
    out.texture = input.texture;
    out.flags = input.packed & FLAG_CUTOUT;
    return out;
}

fn repeat01(value: f32) -> f32 {
    return value - floor(value);
}

fn wrap(value: i32, size: i32) -> i32 {
    return ((value % size) + size) % size;
}

fn load(origin: vec2<i32>, size: vec2<i32>, texel: vec2<i32>) -> vec4<f32> {
    let wrapped = vec2<i32>(wrap(texel.x, size.x), wrap(texel.y, size.y));
    return textureLoad(atlas, origin + wrapped, 0);
}

fn sample_texture(id: u32, uv: vec2<f32>) -> vec4<f32> {
    if (id >= arrayLength(&rects)) {
        return vec4<f32>(1.0);
    }
    let rect = rects[id];
    let size = vec2<i32>(i32(rect.z - rect.x), i32(rect.w - rect.y));
    if (size.x == 0 || size.y == 0) {
        return vec4<f32>(1.0);
    }

    let origin = vec2<i32>(rect.xy);
    let position = vec2<f32>(repeat01(uv.x), repeat01(uv.y)) * vec2<f32>(size);
    if (globals.filter_mode == 0u) {
        let texel = vec2<i32>(i32(floor(position.x)), i32(floor(position.y)));
        return load(origin, size, texel);
    }

    let shifted = position - vec2<f32>(0.5);
    let base = vec2<i32>(i32(floor(shifted.x)), i32(floor(shifted.y)));
    let fraction = shifted - floor(shifted);
    let c00 = load(origin, size, base);
    let c10 = load(origin, size, base + vec2<i32>(1, 0));
    let c01 = load(origin, size, base + vec2<i32>(0, 1));
    let c11 = load(origin, size, base + vec2<i32>(1, 1));
    let top = mix(c00, c10, fraction.x);
    let bottom = mix(c01, c11, fraction.x);
    return mix(top, bottom, fraction.y);
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    var color = input.color;
    if (input.texture < arrayLength(&rects)) {
        color *= sample_texture(input.texture, input.uv);
    }
    if ((input.flags & FLAG_CUTOUT) != 0u && color.a < 0.5) {
        discard;
    }
    return vec4<f32>(color.rgb * color.a, color.a);
}

// Weighted blended OIT for the compact record. The accumulate/reveal math is
// copied verbatim from instance.wgsl's `fs_wboit` so the compact and full
// record paths produce the same blend for the same quad; only the vertex
// packing differs. Blend state lives in the pipeline (`create_wboit_pipeline`).
struct WboitOut {
    @location(0) accum: vec4<f32>,
    @location(1) reveal: vec4<f32>,
};

@fragment
fn fs_wboit(input: VertexOutput) -> WboitOut {
    var color = input.color;
    if (input.texture < arrayLength(&rects)) {
        color *= sample_texture(input.texture, input.uv);
    }
    let alpha = color.a;
    let depth = clamp(input.clip_position.z, 0.0, 1.0);
    let weight = clamp(0.03 / (1e-5 + pow(depth, 4.0)), 1e-5, 3000.0);

    var out: WboitOut;
    out.accum = vec4<f32>(color.rgb * alpha * weight, alpha * weight);
    out.reveal = vec4<f32>(0.0, 0.0, 0.0, alpha);
    return out;
}
