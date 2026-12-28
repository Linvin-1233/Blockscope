// Both the constant-face and resident multi-draw pipelines reconstruct the
// same compact corners. Keep projection, shading and UV arithmetic shared.

// Face shade per face group, computed once on the CPU with the same
// `LightingProfile::face_shade` as the full record path. Keeping the value
// on the CPU avoids shader FMA differences changing the last bit.
struct FaceShades {
    shades: array<vec4<f32>, 6>,
};

@group(3) @binding(0) var<uniform> face_shades: FaceShades;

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

// Mirror compact::corner_layout without dynamically indexing three vector
// components. Only -Y reverses u; -X and +Z reverse v.
fn corner_delta(group: u32, corner: u32, size: vec2<u32>) -> vec3<f32> {
    let high_u = (corner == 1u || corner == 2u) != (group == 2u);
    let high_v = (corner >= 2u) != (group == 0u || group == 5u);
    let u = select(0.0, f32(size.x), high_u);
    let v = select(0.0, f32(size.y), high_v);
    if (group < 2u) {
        return vec3<f32>(0.0, u, v);
    }
    if (group < 4u) {
        return vec3<f32>(v, 0.0, u);
    }
    return vec3<f32>(v, u, 0.0);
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

fn project_face(input: VertexInput, vertex_index: u32, group: u32, origin: vec3<f32>) -> VertexOutput {
    let corner = corner_index(vertex_index);
    // Origin and extent are exact integer sixteenths on all three axes.
    let local = (vec3<f32>(input.origin.xyz) + corner_delta(group, corner, input.size)) * SIXTEENTHS;

    let relative = origin + local - camera.center.xyz;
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
    let shade = select(face_shades.shades[group].x, 1.0, (input.packed & PACK_SHADE_OFF) != 0u);

    // The draw list already culled face groups. Keep the same clip z clamp.
    var out: VertexOutput;
    out.clip_position = vec4<f32>(clip_x, clip_y, clamp(clip_z, 0.0, 0.999999), 1.0);
    out.color = vec4<f32>(input.color.rgb * shade * ao, input.color.a);
    // Integer UV arithmetic mirrors the per-corner i32 UVs in instance.wgsl.
    // The UV corner order is `corner_uvs` in compact.rs, which is by corner
    // index and not by the position layout: corner 0 is (u0, v0), 1 is
    // (u0, v0 + dv), 2 is (u0 + du, v0 + dv), 3 is (u0 + du, v0). The
    // position deltas say which tangent extreme a corner sits at, which is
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
