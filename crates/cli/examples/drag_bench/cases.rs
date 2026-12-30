use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::{
    BlockEntity, BlockStateKey, Entity, PackedIndices, Region, Scene, SceneMetadata,
};

type State<'a> = (&'a str, &'a [(&'a str, &'a str)]);

fn row(name: &str, blocks: &[State<'_>]) -> Region {
    let palette: Vec<_> = blocks
        .iter()
        .map(|(id, props)| {
            BlockStateKey::new(
                format!("minecraft:{id}"),
                props
                    .iter()
                    .map(|(k, v)| (k.to_string(), v.to_string()))
                    .collect(),
            )
        })
        .collect();
    let values = (0..palette.len() as u32).collect::<Vec<_>>();
    Region {
        name: name.into(),
        origin: [0; 3],
        size: [values.len() as u32, 1, 1],
        data_version: 3465,
        states: PackedIndices::from_values(PackedIndices::bits_for_palette(palette.len()), &values)
            .unwrap(),
        palette,
        entities: vec![],
        block_entities: vec![],
        pending_block_tick_count: 0,
        pending_fluid_tick_count: 0,
    }
}

pub(super) fn scenes() -> super::Result<Vec<(&'static str, Scene)>> {
    let tinted = row(
        "tints",
        &[
            (
                "redstone_wire",
                &[
                    ("power", "0"),
                    ("east", "side"),
                    ("west", "side"),
                    ("north", "none"),
                    ("south", "none"),
                ],
            ),
            (
                "redstone_wire",
                &[
                    ("power", "15"),
                    ("east", "side"),
                    ("west", "side"),
                    ("north", "none"),
                    ("south", "none"),
                ],
            ),
            ("grass_block", &[("snowy", "false")]),
            ("oak_leaves", &[]),
            ("vine", &[("north", "true")]),
        ],
    );
    let fluids = row(
        "fluids",
        &[
            ("water", &[("level", "0")]),
            ("water", &[("level", "5")]),
            ("oak_slab", &[("type", "bottom"), ("waterlogged", "true")]),
            ("blue_stained_glass", &[]),
            ("lava", &[("level", "1")]),
            ("stone", &[]),
        ],
    );
    let portals = row(
        "portals",
        &[
            ("end_portal", &[]),
            ("end_gateway", &[]),
            ("end_gateway", &[]),
            ("stone", &[]),
        ],
    );
    let mut details = row(
        "details",
        &[
            ("chest", &[("type", "left"), ("facing", "north")]),
            ("chest", &[("type", "right"), ("facing", "north")]),
            ("blue_banner", &[("rotation", "3")]),
            ("player_head", &[("rotation", "4")]),
            ("enchanting_table", &[]),
            ("bell", &[("attachment", "floor"), ("facing", "south")]),
            ("lectern", &[("has_book", "true"), ("facing", "north")]),
        ],
    );
    for (x, id) in [
        "chest",
        "chest",
        "banner",
        "skull",
        "enchanting_table",
        "bell",
        "lectern",
    ]
    .into_iter()
    .enumerate()
    {
        let mut data = NbtCompound::default();
        if id == "lectern" {
            let mut book = NbtCompound::default();
            book.insert(
                "id".into(),
                NbtValue::String("minecraft:written_book".into()),
            );
            book.insert("Count".into(), NbtValue::Byte(1));
            data.insert("Book".into(), NbtValue::Compound(book));
        }
        details.block_entities.push(BlockEntity {
            local_pos: [x as u32, 0, 0],
            id: format!("minecraft:{id}"),
            data,
        });
    }
    let mut mixed = row(
        "occlusion",
        &[
            ("stone", &[]),
            ("glass", &[]),
            ("water", &[]),
            ("gold_block", &[]),
        ],
    );
    let mut data = NbtCompound::default();
    data.insert("Glowing".into(), NbtValue::Byte(1));
    mixed.entities.push(Entity {
        id: "minecraft:pig".into(),
        local_pos: [1.5, 0., -0.25],
        rotation: [24., 0.],
        motion: None,
        data,
    });
    let mut scenes = Vec::new();
    for (name, region) in [
        ("tints", tinted),
        ("fluids", fluids),
        ("portals", portals),
        ("details", details),
        ("occlusion", mixed),
    ] {
        scenes.push((
            name,
            Scene::new(
                SceneMetadata {
                    litematic_version: 6,
                    minecraft_data_version: 3465,
                    ..Default::default()
                },
                vec![region],
                Vec::new(),
            )?,
        ));
    }
    Ok(scenes)
}
