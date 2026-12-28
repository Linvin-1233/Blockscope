@group(0) @binding(0) var source: texture_2d<f32>;
// Physical window size, supersample factor, sRGB attachment flag.
@group(0) @binding(1) var<uniform> parameters: vec4<u32>;

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let x = f32((index << 1u) & 2u);
    let y = f32(index & 2u);
    return vec4<f32>(x * 2.0 - 1.0, 1.0 - y * 2.0, 0.0, 1.0);
}

@fragment
fn fs_main(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let factor = parameters.z;
    let logical_size = textureDimensions(source) / factor;
    let pixel = min(vec2<u32>(position.xy * vec2<f32>(logical_size) /
        vec2<f32>(parameters.xy)), logical_size - vec2<u32>(1u));
    let base = pixel * factor;
    var rgb = vec3<f32>(0.0);
    for (var y = 0u; y < factor; y++) {
        for (var x = 0u; x < factor; x++) {
            rgb += textureLoad(source, vec2<i32>(base + vec2<u32>(x, y)), 0).rgb;
        }
    }
    // The framebuffer is premultiplied; its RGB is already composited on black.
    rgb /= f32(factor * factor);
    if (parameters.w != 0u) {
        // Preserve stored display RGB when the attachment applies sRGB encoding.
        rgb = select(pow((rgb + 0.055) / 1.055, vec3<f32>(2.4)),
            rgb / 12.92, rgb <= vec3<f32>(0.04045));
    }
    return vec4<f32>(rgb, 1.0);
}
