// base_vertex carries the origin's vec4 index in the padded uniform buffer.
// The six vertices occupy only the low three bits; the record holds the face.
@group(2) @binding(0) var<storage, read> origins: array<vec4<f32>>;

@vertex
fn vs_main(input: VertexInput, @builtin(vertex_index) vertex_index: u32) -> VertexOutput {
    let origin = origins[vertex_index >> 3u].xyz;
    return project_face(input, vertex_index & 7u, input.packed & 7u, origin);
}
