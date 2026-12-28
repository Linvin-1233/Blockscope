// CPU-projected translucent triangles. Atlas sampling is shared in atlas.wgsl.

struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) color: vec4<f32>,
    @location(2) uv: vec2<i32>,
    @location(3) texture: u32,
    @location(4) flags: u32,
};

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) color: vec4<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) @interpolate(flat) texture: u32,
    @location(3) @interpolate(flat) flags: u32,
};

const UV_SCALE: f32 = 4096.0;
const FLAG_CUTOUT: u32 = 1u;

@vertex
fn vs_main(input: VertexInput) -> VertexOutput {
    var out: VertexOutput;
    out.clip_position = vec4<f32>(input.position, 1.0);
    out.color = input.color;
    out.uv = vec2<f32>(input.uv) / UV_SCALE;
    out.texture = input.texture;
    out.flags = input.flags;
    return out;
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    let color = translucent_color(input);
    if ((input.flags & FLAG_CUTOUT) != 0u && color.a < 0.5) {
        discard;
    }
    // Premultiplied output lets the translucent pipeline use source-over
    // blending with One / OneMinusSrcAlpha, matching the CPU accumulator.
    return vec4<f32>(color.rgb * color.a, color.a);
}
