// Each row contains an axis at all four corners, four signed Q12 UV pairs,
// or a page offset. Position bits never pass through an integer grid.
@group(2) @binding(0) var<storage, read> rows: array<vec4<u32>>;

struct VertexInput {
    @location(0) xyz_uv: vec4<u32>,
    @location(1) origin_texture: vec2<u32>,
    @location(2) color: vec4<f32>,
    @location(3) shade: f32,
    @location(4) flags_ao: vec2<u32>,
};

@vertex
fn vs_main(input: VertexInput, @builtin(vertex_index) vertex_index: u32) -> VertexOutput {
    let i = corner_index(vertex_index);
    let pos = bitcast<vec3<f32>>(vec3<u32>(rows[input.xyz_uv.x][i],
        rows[input.xyz_uv.y][i], rows[input.xyz_uv.z][i]));
    let q12 = bitcast<i32>(rows[input.xyz_uv.w][i]);
    let uv = vec2<i32>((q12 << 16u) >> 16u, q12 >> 16u);
    let origin = bitcast<vec3<f32>>(rows[input.origin_texture.x].xyz);
    let ao = (input.flags_ao.y >> (2u * i)) & 3u;
    return project_corner(pos, uv, origin, input.color, ao, input.shade,
        input.origin_texture.y, input.flags_ao.x);
}
