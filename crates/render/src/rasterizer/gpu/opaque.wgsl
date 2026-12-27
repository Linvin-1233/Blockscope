// All opaque layouts use the same per-view camera and depth-writing pass.
struct Camera {
    right: vec4<f32>,
    up: vec4<f32>,
    forward: vec4<f32>,
    center: vec4<f32>,
    size: vec4<f32>,
};
@group(1) @binding(0) var<uniform> camera: Camera;

fn sample_portal(effect: vec4<u32>, pixel: vec2<f32>) -> vec4<f32> {
    // Fragment positions are already pixel centers. Project from the lower
    // left of the internal canvas, independently of geometry and model UVs.
    let uv = vec2<f32>(pixel.x, camera.size.y - pixel.y) / camera.size.xy;
    let sky = rects[effect.x];
    let portal = rects[effect.y];
    let first = globals.texture_count;
    var rgb = sample_rect(sky, uv).rgb * bitcast<vec4<f32>>(rects[first + 1u]).rgb;
    for (var i = 0u; i < effect.z; i++) {
        let index = first + 2u * i;
        let t = bitcast<vec4<f32>>(rects[index]);
        let tint = bitcast<vec4<f32>>(rects[index + 1u]);
        let projected = vec2<f32>(
            uv.x * t.x - uv.y * t.y,
            uv.x * t.y + uv.y * t.x,
        ) + t.zw;
        rgb += sample_rect(portal, projected).rgb * tint.rgb;
    }
    return vec4<f32>(rgb, 1.0);
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    var color = input.color;
    if (input.texture < globals.texture_count) {
        let rect = rects[input.texture];
        if (rect.w != 0u) {
            color *= sample_rect(rect, input.uv);
        } else if (rect.z != 0u) {
            return sample_portal(rect, input.clip_position.xy);
        }
    }
    if ((input.flags & FLAG_CUTOUT) != 0u && color.a < 0.5) {
        discard;
    }
    return vec4<f32>(color.rgb * color.a, color.a);
}
