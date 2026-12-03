// Block-state instanced path for opaque/cutout geometry.
//
// One vertex-buffer record names a block and one of its visible model quads.
// The draw loop submits `visible quads` records per state run; the vertex
// shader reads the shared model-space record for that quad, places it at the
// block, and rejects quads whose face group differs from the pipeline
// constant. The clip-position arithmetic is identical to compact.wgsl so the
// image is byte-for-byte the same as the arena path at the same camera.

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

struct Region {
    origin: vec4<f32>,
};

struct FaceShades {
    shades: array<vec4<f32>, 6>,
};

// Per-state slice of the shared record table: first record, quad count.
struct StateRange {
    offset: vec4<u32>,
};

@group(0) @binding(0) var atlas: texture_2d<f32>;
@group(0) @binding(1) var<uniform> globals: Globals;
@group(0) @binding(2) var<storage, read> rects: array<vec4<u32>>;
@group(1) @binding(0) var<uniform> camera: Camera;
@group(2) @binding(0) var<uniform> region: Region;
@group(3) @binding(0) var<uniform> face_shades: FaceShades;
@group(4) @binding(0) var<storage, read> records: array<u32>;
@group(4) @binding(1) var<storage, read> ranges: array<StateRange>;
@group(4) @binding(2) var<storage, read> side: array<u32>;

// Face group: 0..=5 for -X,+X,-Y,+Y,-Z,+Z. Set per pipeline.
override FACE_GROUP: u32 = 5u;

struct InstanceInput {
    // xyz = region-local block position in 1/16 units; w = model quad index.
    @location(0) position: vec4<i32>,
    @location(1) state_id: u32,
    @location(2) side_offset: u32,
};

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) color: vec4<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) @interpolate(flat) texture: u32,
    @location(3) @interpolate(flat) flags: u32,
};

// CompactQuad is 32 bytes: origin i16x4, uv_rect i16x4, size u16x2,
// color u8x4, ao u8x4, texture u16, packed u16. Storage struct layout
// cannot express that packing, so the table is bound as raw u32 words and
// decoded here. Word index into `records` for a record at word `base`:
//   0: origin.xy   1: origin.zw   2: uv.u0_v0   3: uv.du_dv
//   4: size        5: color       6: ao         7: texture | packed
const UV_SCALE: f32 = 4096.0;
// Must match `compact::PACK_CUTOUT` (1 << 3). Bits 0..=2 are the face
// group, so masking bit 0 made the alpha test depend on which face a
// quad is on: it never ran on -X/-Y/-Z and ran on every quad of
// +X/+Y/+Z.
const FLAG_CUTOUT: u32 = 1u << 3u;
const PACK_SHADE_OFF: u32 = 1u << 5u;
const SIXTEENTHS: f32 = 1.0 / 16.0;

fn record_word(base: u32, word: u32) -> u32 {
    return records[base + word];
}

// Sign-extend the low 16 bits of a word to i32.
fn sext16(w: u32) -> i32 {
    return i32(w << 16u) >> 16u;
}

fn record_origin(base: u32, axis: u32) -> i32 {
    let w = record_word(base, axis / 2u);
    return select(sext16(w), sext16(w >> 16u), (axis % 2u) == 1u);
}

fn record_uv(base: u32, which: u32) -> i32 {
    let w = record_word(base, 2u + which / 2u);
    return select(sext16(w), sext16(w >> 16u), (which % 2u) == 1u);
}

fn record_size(base: u32, which: u32) -> u32 {
    let w = record_word(base, 4u);
    return select(w & 0xffffu, w >> 16u, which == 1u);
}

// Word 5 holds the four colour bytes: r low, a high.
fn record_color(base: u32, channel: u32) -> f32 {
    let w5 = record_word(base, 5u);
    let r = w5 & 0xffu;
    let g = (w5 >> 8u) & 0xffu;
    let b = (w5 >> 16u) & 0xffu;
    let a = w5 >> 24u;
    var value = select(r, g, channel == 1u);
    value = select(value, b, channel == 2u);
    value = select(value, a, channel == 3u);
    return f32(value) / 255.0;
}

fn record_texture(base: u32) -> u32 {
    return record_word(base, 7u) & 0xffffu;
}

fn record_packed(base: u32) -> u32 {
    return record_word(base, 7u) >> 16u;
}

// Read one little-endian byte of the side table, which is bound as u32.
fn side_byte(offset: u32) -> u32 {
    let word = side[offset / 4u];
    return (word >> ((offset % 4u) * 8u)) & 0xffu;
}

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
fn vs_main(
    input: InstanceInput,
    @builtin(vertex_index) vertex_index: u32,
) -> VertexOutput {
    let range = ranges[input.state_id];
    let count = max(range.offset.y, 1u);
    // The record names its model quad directly; only visible quads were
    // expanded into the vertex buffer, so no mask check is needed here.
    let quad_index = u32(input.position.w);

    // The side entry starts at side_offset: a mask byte per 8 model quads,
    // then one AO byte per visible quad in model order. The AO index counts
    // visible quads before this one.
    let mask_bytes = (count + 7u) / 8u;
    var visible_before = 0u;
    for (var q = 0u; q < quad_index; q = q + 1u) {
        let b = side_byte(input.side_offset + q / 8u);
        if ((b & (1u << (q % 8u))) != 0u) {
            visible_before = visible_before + 1u;
        }
    }
    let ao_byte = side_byte(input.side_offset + mask_bytes + visible_before);

    let base = range.offset.x * 8u;
    let packed = record_packed(base + quad_index * 8u);
    let group = packed & 7u;
    let corner = corner_index(vertex_index);
    let axes = layout_axes(group);
    let signs = layout_signs(group, corner);
    let normal_axis = group / 2u;

    var local = vec3<f32>(0.0);
    local[normal_axis] = f32(record_origin(base + quad_index * 8u, normal_axis)) * SIXTEENTHS;
    let u_extent = select(0.0, f32(record_size(base + quad_index * 8u, 0u)), signs.x);
    let v_extent = select(0.0, f32(record_size(base + quad_index * 8u, 1u)), signs.y);
    local[axes.x] = (f32(record_origin(base + quad_index * 8u, axes.x)) + u_extent) * SIXTEENTHS;
    local[axes.y] = (f32(record_origin(base + quad_index * 8u, axes.y)) + v_extent) * SIXTEENTHS;

    let block = vec3<f32>(input.position.xyz) * SIXTEENTHS;
    let relative = region.origin.xyz + block + local - camera.center.xyz;
    let x = dot(relative, camera.right.xyz);
    let y = dot(relative, camera.up.xyz);
    let depth = dot(relative, camera.forward.xyz);
    let half_width = camera.size.x * 0.5;
    let half_height = camera.size.y * 0.5;
    let clip_x = x * camera.right.w / half_width;
    let clip_y = y * camera.right.w / half_height;
    let clip_z = (depth - camera.size.z) / camera.size.w;

    let ao = ao_factor((ao_byte >> (corner * 2u)) & 3u);
    let shade = select(face_shades.shades[group].x, 1.0, (packed & PACK_SHADE_OFF) != 0u);

    var out: VertexOutput;
    out.clip_position = vec4<f32>(clip_x, clip_y, clamp(clip_z, 0.0, 0.999999), 1.0);
    // Every face-group pipeline is submitted for the run; reject quads
    // outside this pipeline's group.
    if (group != FACE_GROUP) {
        out.clip_position = vec4<f32>(0.0, 0.0, -2.0, 1.0);
    }
    let record_base = base + quad_index * 8u;
    let color = vec4<f32>(
        record_color(record_base, 0u),
        record_color(record_base, 1u),
        record_color(record_base, 2u),
        record_color(record_base, 3u),
    );
    out.color = vec4<f32>(color.rgb * shade * ao, color.a);
    // The UV corner order is `corner_uvs` in compact.rs, which is by corner
    // index and not by the position layout: corner 0 is (u0, v0), 1 is
    // (u0, v0 + dv), 2 is (u0 + du, v0 + dv), 3 is (u0 + du, v0). The
    // position `signs` say which tangent extreme a corner sits at, which is
    // a different thing; selecting the UV step with them rotated the
    // texture on every face group whose sign table is not the UV order
    // (all but -Z).
    let uv_step = vec2<i32>(
        select(0, record_uv(record_base, 2u), corner >= 2u),
        select(0, record_uv(record_base, 3u), corner == 1u || corner == 2u),
    );
    let uv_i = vec2<i32>(record_uv(record_base, 0u), record_uv(record_base, 1u)) + uv_step;
    out.uv = vec2<f32>(uv_i) / UV_SCALE;
    out.texture = record_texture(record_base);
    out.flags = packed & FLAG_CUTOUT;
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
