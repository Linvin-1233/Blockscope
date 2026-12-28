// Direct draws bind one origin at a dynamic offset and specialize each face.
@group(2) @binding(0) var<uniform> region_origin: vec4<f32>;
override FACE_GROUP: u32 = 5u;

@vertex
fn vs_main(input: VertexInput, @builtin(vertex_index) vertex_index: u32) -> VertexOutput {
    return project_face(input, vertex_index, FACE_GROUP, region_origin.xyz);
}
