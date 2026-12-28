mod support;

use blockscope_mesh::MeshStatistics;
use blockscope_render::RenderStatistics;
use blockscope_scene::ManifestStatistics;
use std::fs;
use support::*;

#[path = "cli/inspection.rs"]
mod inspection;
#[path = "cli/materials.rs"]
mod materials;
#[path = "cli/mesh.rs"]
mod mesh;
#[path = "cli/render.rs"]
mod render;
#[path = "cli/validation.rs"]
mod validation;
