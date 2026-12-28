// Instanced opaque/cutout path. One instance is one quad; six vertices select
// the two triangles and the shader performs the camera transform.

struct VertexInput {
    @location(0) p0: vec3<f32>,
    @location(1) p1: vec3<f32>,
    @location(2) p2: vec3<f32>,
    @location(3) p3: vec3<f32>,
    @location(4) uv0: vec2<i32>,
    @location(5) uv1: vec2<i32>,
    @location(6) uv2: vec2<i32>,
    @location(7) uv3: vec2<i32>,
    @location(8) page_offset: vec3<f32>,
    @location(9) color: vec4<f32>,
    @location(10) ao: vec4<u32>,
    @location(11) shade: f32,
    @location(12) texture: u32,
    @location(13) flags: u32,
};

@vertex
fn vs_main(input: VertexInput, @builtin(vertex_index) vertex_index: u32) -> VertexOutput {
    var positions = array<vec3<f32>, 4>(input.p0, input.p1, input.p2, input.p3);
    var uvs = array<vec2<i32>, 4>(input.uv0, input.uv1, input.uv2, input.uv3);
    var ao_levels = array<u32, 4>(input.ao.x, input.ao.y, input.ao.z, input.ao.w);
    let corner = corner_index(vertex_index);
    return project_corner(positions[corner], uvs[corner], input.page_offset, input.color,
        ao_levels[corner], input.shade, input.texture, input.flags);
}
