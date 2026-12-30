// Shared by the projected, full-record, compact and state-instanced shaders.
override NEAREST_ONLY: bool = false;
struct Globals {
    filter_mode: u32,
    texture_count: u32,
    _pad: vec2<u32>,
};

@group(0) @binding(0) var atlas: texture_2d<f32>;
@group(0) @binding(1) var<uniform> globals: Globals;
@group(0) @binding(2) var<storage, read> rects: array<vec4<u32>>;

fn wrap(value: i32, size: i32) -> i32 {
    return ((value % size) + size) % size;
}

fn load(origin: vec2<i32>, size: vec2<i32>, texel: vec2<i32>) -> vec4<f32> {
    let wrapped = vec2<i32>(wrap(texel.x, size.x), wrap(texel.y, size.y));
    return textureLoad(atlas, origin + wrapped, 0);
}

// Repeat within the source rect so bilinear taps cannot bleed into other tiles.
fn sample_rect(rect: vec4<u32>, uv: vec2<f32>) -> vec4<f32> {
    let size = vec2<i32>(rect.zw - rect.xy);
    let origin = vec2<i32>(rect.xy);
    let position = (uv - floor(uv)) * vec2<f32>(size);
    if (NEAREST_ONLY || globals.filter_mode == 0u) {
        return load(origin, size, vec2<i32>(floor(position)));
    }

    let shifted = position - vec2<f32>(0.5);
    let base = vec2<i32>(floor(shifted));
    let fraction = shifted - floor(shifted);
    let c00 = load(origin, size, base);
    let c10 = load(origin, size, base + vec2<i32>(1, 0));
    let c01 = load(origin, size, base + vec2<i32>(0, 1));
    let c11 = load(origin, size, base + vec2<i32>(1, 1));
    let top = mix(c00, c10, fraction.x);
    let bottom = mix(c01, c11, fraction.x);
    return mix(top, bottom, fraction.y);
}

fn translucent_color(input: VertexOutput) -> vec4<f32> {
    if (input.texture < globals.texture_count) {
        let rect = rects[input.texture];
        if (rect.w != 0u) {
            return input.color * sample_rect(rect, input.uv);
        }
    }
    return input.color;
}

struct WboitOut {
    @location(0) accum: vec4<f32>,
    @location(1) reveal: vec4<f32>,
};

@fragment
fn fs_wboit(input: VertexOutput) -> WboitOut {
    let color = translucent_color(input);
    let alpha = color.a;
    let depth = clamp(input.clip_position.z, 0.0, 1.0);
    let weight = clamp(0.03 / (1e-5 + pow(depth, 4.0)), 1e-5, 3000.0);

    var out: WboitOut;
    out.accum = vec4<f32>(color.rgb * alpha * weight, alpha * weight);
    out.reveal = vec4<f32>(0.0, 0.0, 0.0, alpha);
    return out;
}
