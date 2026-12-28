// Both full and indexed records enter the same camera and shading arithmetic.
struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) color: vec4<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) @interpolate(flat) texture: u32,
    @location(3) @interpolate(flat) flags: u32,
};

const UV_SCALE: f32 = 4096.0;
const FLAG_CUTOUT: u32 = 1u;

fn corner_index(vertex_index: u32) -> u32 {
    return array<u32, 6>(0u, 1u, 2u, 0u, 2u, 3u)[vertex_index];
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

fn project_corner(local: vec3<f32>, uv: vec2<i32>, page_offset: vec3<f32>,
                  color: vec4<f32>, level: u32, shade: f32, texture: u32, flags: u32) -> VertexOutput {
    let relative = page_offset + local - camera.center.xyz;
    let x = dot(relative, camera.right.xyz);
    let y = dot(relative, camera.up.xyz);
    let depth = dot(relative, camera.forward.xyz);
    let half_width = camera.size.x * 0.5;
    let half_height = camera.size.y * 0.5;
    let clip_x = x * camera.right.w / half_width;
    // CPU screen y is height/2 - y*scale; wgpu clip +Y points up.
    let clip_y = y * camera.right.w / half_height;
    let clip_z = (depth - camera.size.z) / camera.size.w;
    let ao = ao_factor(level);

    // Multi-view shares one upload but tests the normal per camera.
    let code = (flags >> 2u) & 0x3fu;
    let normal = vec3<f32>(
        f32(code & 3u) - 1.0,
        f32((code >> 2u) & 3u) - 1.0,
        f32((code >> 4u) & 3u) - 1.0,
    );
    let facing = dot(normal, camera.forward.xyz);

    var out: VertexOutput;
    out.clip_position = vec4<f32>(clip_x, clip_y, clamp(clip_z, 0.0, 0.999999), 1.0);
    if (facing >= 0.0) {
        out.clip_position = vec4<f32>(0.0, 0.0, -2.0, 1.0);
    }
    out.color = vec4<f32>(color.rgb * shade * ao, color.a);
    out.uv = vec2<f32>(uv) / UV_SCALE;
    out.texture = texture;
    out.flags = flags;
    return out;
}
