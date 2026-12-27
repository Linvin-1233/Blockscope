use std::collections::BTreeMap;
use std::sync::Arc;

use crate::quad::EntityQuad;

/// Registry for special entity geometry. Handlers are registered by later
/// model modules; an empty registry is valid and produces diagnostics.
#[derive(Default, Clone)]
pub struct SpecialEntityRegistry {
    handlers: BTreeMap<String, Arc<dyn SpecialEntityHandler>>,
}

impl SpecialEntityRegistry {
    pub fn register<H>(&mut self, name: impl Into<String>, handler: H)
    where
        H: SpecialEntityHandler + 'static,
    {
        self.handlers.insert(name.into(), Arc::new(handler));
    }

    pub fn get(&self, name: &str) -> Option<&Arc<dyn SpecialEntityHandler>> {
        self.handlers.get(name)
    }

    pub fn is_empty(&self) -> bool {
        self.handlers.is_empty()
    }
}

pub trait SpecialEntityHandler: Send + Sync {
    fn build(&self, context: &SpecialEntityContext<'_>) -> Vec<EntityQuad>;
}

#[derive(Debug, Default)]
pub struct SpecialOutput {
    pub quads: Vec<EntityQuad>,
    pub missing_handler: bool,
}

pub fn build_special(
    context: &SpecialEntityContext<'_>,
    registry: &SpecialEntityRegistry,
    handler: &str,
    root: crate::Transform,
) -> SpecialOutput {
    if let Some(handler) = registry.get(handler) {
        let mut quads = handler.build(context);
        for quad in &mut quads {
            quad.transform(root);
        }
        return SpecialOutput {
            quads,
            missing_handler: false,
        };
    }

    let dimensions = context.resolved.dimensions;
    let width = if dimensions.width > 0.0 {
        dimensions.width
    } else {
        0.5
    };
    let height = if dimensions.height > 0.0 {
        dimensions.height
    } else {
        1.0
    };
    let model = blockscope_entity::ModelBox {
        from: [-width * 8.0, 0.0, -width * 8.0],
        to: [width * 8.0, height * 16.0, width * 8.0],
        uv: [0.0, 0.0],
        uv_scale: [1.0; 2],
        visible_faces: [true; 6],
        texture: 0,
        inflate: 0.0,
        mirror: false,
        layer: None,
        visible_when: None,
    };
    let mut quads = crate::geometry::box_quads(
        &model,
        [64, 64],
        crate::geometry::BoxSurface {
            texture: blockscope_mesh::NO_TEXTURE,
            color: blockscope_mesh::Rgba::MAGENTA,
            layer: blockscope_mesh::RenderLayer::Opaque,
        },
    );
    for quad in &mut quads {
        quad.transform(root);
    }
    SpecialOutput {
        quads,
        missing_handler: true,
    }
}

pub struct SpecialEntityContext<'a> {
    pub entity: &'a blockscope_scene::Entity,
    pub resolved: &'a blockscope_entity::ResolvedEntity,
    pub material: &'a blockscope_material::ResolvedEntityMaterial,
    pub data_version: i32,
    pub texture_offset: u16,
}
