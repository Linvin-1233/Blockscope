use blockscope_entity_mesh::painting_quads;
use blockscope_material::{EntityMaterialKind, EntityTexture, ResolvedEntityMaterial, TextureSet};
use blockscope_mesh::Rgba;
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::Entity;

#[test]
fn painting_has_tiled_front_back_and_only_perimeter_edges() {
    let mut data = NbtCompound::default();
    data.insert("facing".into(), NbtValue::Byte(2));
    let entity = Entity {
        id: "minecraft:painting".into(),
        local_pos: [0.0; 3],
        rotation: [0.0; 2],
        motion: None,
        data,
    };
    let material = ResolvedEntityMaterial {
        entity_id: entity.id.clone(),
        variant_id: "default".into(),
        kind: EntityMaterialKind::Painting {
            width: 4,
            height: 3,
        },
        textures: [7, 9]
            .into_iter()
            .map(|id| EntityTexture {
                path: String::new(),
                texture: Some(id),
                tint: Rgba::WHITE,
                transparent: false,
                missing: false,
                optional: false,
            })
            .collect(),
        fallback_color: Rgba::MAGENTA,
        known: true,
    };
    let quads = painting_quads(&entity, &material, &TextureSet::default(), 10, [0.0; 3]);
    assert_eq!(quads.len(), 2 * 4 * 3 + 2 * (4 + 3));
    assert_eq!(quads.iter().filter(|q| q.texture == 17).count(), 12);
    assert_eq!(quads.iter().filter(|q| q.texture == 19).count(), 26);
    let front = quads.iter().find(|q| q.normal == [0.0, 0.0, -1.0]).unwrap();
    assert_eq!(front.positions[0], [-1.0, -1.5, -0.03125]);
    assert_eq!(
        front.uv,
        [[0.75, 1.0], [1.0, 1.0], [1.0, 2.0 / 3.0], [0.75, 2.0 / 3.0]]
    );
    assert!(
        quads
            .iter()
            .all(|q| q.positions.iter().all(|p| p[2].abs() == 0.03125))
    );
}
