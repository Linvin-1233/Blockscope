use blockscope_scene::{BlockEntity, BlockStateKey};

pub const UNKNOWN_BLOCK_ENTITY: &str = "ENTITY_MESH_UNKNOWN_BLOCK_ENTITY";
pub const BLOCK_ENTITY_MISMATCH: &str = "ENTITY_MESH_BLOCK_ENTITY_MISMATCH";

struct Registration {
    id: &'static str,
    blocks: &'static [&'static str],
    since: i32,
    before: i32,
}

impl Registration {
    fn present(&self, version: i32) -> bool {
        version <= 0 || (self.since <= version && version < self.before)
    }
}

const fn base(id: &'static str, blocks: &'static [&'static str]) -> Registration {
    since(id, blocks, 0)
}

const fn since(id: &'static str, blocks: &'static [&'static str], since: i32) -> Registration {
    Registration {
        id,
        blocks,
        since,
        before: i32::MAX,
    }
}

// Vanilla BlockEntityType valid blocks and registry transitions, verified against
// the 1.20–26.3 release JARs and registry reports in the round 3 audit.
// Empty block lists denote a one-to-one registration with the same block ID.
const REGISTRATIONS: &[Registration] = &[
    base(
        "minecraft:banner",
        &[
            "black_banner",
            "black_wall_banner",
            "blue_banner",
            "blue_wall_banner",
            "brown_banner",
            "brown_wall_banner",
            "cyan_banner",
            "cyan_wall_banner",
            "gray_banner",
            "gray_wall_banner",
            "green_banner",
            "green_wall_banner",
            "light_blue_banner",
            "light_blue_wall_banner",
            "light_gray_banner",
            "light_gray_wall_banner",
            "lime_banner",
            "lime_wall_banner",
            "magenta_banner",
            "magenta_wall_banner",
            "orange_banner",
            "orange_wall_banner",
            "pink_banner",
            "pink_wall_banner",
            "purple_banner",
            "purple_wall_banner",
            "red_banner",
            "red_wall_banner",
            "white_banner",
            "white_wall_banner",
            "yellow_banner",
            "yellow_wall_banner",
        ],
    ),
    base("minecraft:barrel", &[]),
    base("minecraft:beacon", &[]),
    Registration {
        before: 4903,
        ..base(
            "minecraft:bed",
            &[
                "black_bed",
                "blue_bed",
                "brown_bed",
                "cyan_bed",
                "gray_bed",
                "green_bed",
                "light_blue_bed",
                "light_gray_bed",
                "lime_bed",
                "magenta_bed",
                "orange_bed",
                "pink_bed",
                "purple_bed",
                "red_bed",
                "white_bed",
                "yellow_bed",
            ],
        )
    },
    base("minecraft:beehive", &["bee_nest", "beehive"]),
    base("minecraft:bell", &[]),
    base("minecraft:blast_furnace", &[]),
    base("minecraft:brewing_stand", &[]),
    base(
        "minecraft:brushable_block",
        &["suspicious_gravel", "suspicious_sand"],
    ),
    base("minecraft:calibrated_sculk_sensor", &[]),
    base("minecraft:campfire", &["campfire", "soul_campfire"]),
    base("minecraft:chest", &[]),
    since(
        "minecraft:chest",
        &[
            "copper_chest",
            "exposed_copper_chest",
            "oxidized_copper_chest",
            "waxed_copper_chest",
            "waxed_exposed_copper_chest",
            "waxed_oxidized_copper_chest",
            "waxed_weathered_copper_chest",
            "weathered_copper_chest",
        ],
        4554,
    ),
    base("minecraft:chiseled_bookshelf", &[]),
    base(
        "minecraft:command_block",
        &[
            "chain_command_block",
            "command_block",
            "repeating_command_block",
        ],
    ),
    base("minecraft:comparator", &[]),
    base("minecraft:conduit", &[]),
    since(
        "minecraft:copper_golem_statue",
        &[
            "copper_golem_statue",
            "exposed_copper_golem_statue",
            "oxidized_copper_golem_statue",
            "waxed_copper_golem_statue",
            "waxed_exposed_copper_golem_statue",
            "waxed_oxidized_copper_golem_statue",
            "waxed_weathered_copper_golem_statue",
            "weathered_copper_golem_statue",
        ],
        4554,
    ),
    since("minecraft:crafter", &[], 3698),
    since("minecraft:creaking_heart", &[], 4080),
    base("minecraft:daylight_detector", &[]),
    base("minecraft:decorated_pot", &[]),
    base("minecraft:dispenser", &[]),
    base("minecraft:dropper", &[]),
    base("minecraft:enchanting_table", &[]),
    base("minecraft:end_gateway", &[]),
    base("minecraft:end_portal", &[]),
    base("minecraft:ender_chest", &[]),
    base("minecraft:furnace", &[]),
    base(
        "minecraft:hanging_sign",
        &[
            "acacia_hanging_sign",
            "acacia_wall_hanging_sign",
            "bamboo_hanging_sign",
            "bamboo_wall_hanging_sign",
            "birch_hanging_sign",
            "birch_wall_hanging_sign",
            "cherry_hanging_sign",
            "cherry_wall_hanging_sign",
            "crimson_hanging_sign",
            "crimson_wall_hanging_sign",
            "dark_oak_hanging_sign",
            "dark_oak_wall_hanging_sign",
            "jungle_hanging_sign",
            "jungle_wall_hanging_sign",
            "mangrove_hanging_sign",
            "mangrove_wall_hanging_sign",
            "oak_hanging_sign",
            "oak_wall_hanging_sign",
            "spruce_hanging_sign",
            "spruce_wall_hanging_sign",
            "warped_hanging_sign",
            "warped_wall_hanging_sign",
        ],
    ),
    since(
        "minecraft:hanging_sign",
        &["pale_oak_hanging_sign", "pale_oak_wall_hanging_sign"],
        4080,
    ),
    since(
        "minecraft:hanging_sign",
        &["poplar_hanging_sign", "poplar_wall_hanging_sign"],
        5023,
    ),
    base("minecraft:hopper", &[]),
    base("minecraft:jigsaw", &[]),
    base("minecraft:jukebox", &[]),
    base("minecraft:lectern", &[]),
    base("minecraft:mob_spawner", &["spawner"]),
    base("minecraft:piston", &["moving_piston"]),
    since("minecraft:potent_sulfur", &[], 4903),
    base("minecraft:sculk_catalyst", &[]),
    base("minecraft:sculk_sensor", &[]),
    base("minecraft:sculk_shrieker", &[]),
    since(
        "minecraft:shelf",
        &[
            "acacia_shelf",
            "bamboo_shelf",
            "birch_shelf",
            "cherry_shelf",
            "crimson_shelf",
            "dark_oak_shelf",
            "jungle_shelf",
            "mangrove_shelf",
            "oak_shelf",
            "pale_oak_shelf",
            "spruce_shelf",
            "warped_shelf",
        ],
        4554,
    ),
    since("minecraft:shelf", &["poplar_shelf"], 5023),
    base(
        "minecraft:shulker_box",
        &[
            "black_shulker_box",
            "blue_shulker_box",
            "brown_shulker_box",
            "cyan_shulker_box",
            "gray_shulker_box",
            "green_shulker_box",
            "light_blue_shulker_box",
            "light_gray_shulker_box",
            "lime_shulker_box",
            "magenta_shulker_box",
            "orange_shulker_box",
            "pink_shulker_box",
            "purple_shulker_box",
            "red_shulker_box",
            "shulker_box",
            "white_shulker_box",
            "yellow_shulker_box",
        ],
    ),
    base(
        "minecraft:sign",
        &[
            "acacia_sign",
            "acacia_wall_sign",
            "bamboo_sign",
            "bamboo_wall_sign",
            "birch_sign",
            "birch_wall_sign",
            "cherry_sign",
            "cherry_wall_sign",
            "crimson_sign",
            "crimson_wall_sign",
            "dark_oak_sign",
            "dark_oak_wall_sign",
            "jungle_sign",
            "jungle_wall_sign",
            "mangrove_sign",
            "mangrove_wall_sign",
            "oak_sign",
            "oak_wall_sign",
            "spruce_sign",
            "spruce_wall_sign",
            "warped_sign",
            "warped_wall_sign",
        ],
    ),
    since(
        "minecraft:sign",
        &["pale_oak_sign", "pale_oak_wall_sign"],
        4080,
    ),
    since("minecraft:sign", &["poplar_sign", "poplar_wall_sign"], 5023),
    base(
        "minecraft:skull",
        &[
            "creeper_head",
            "creeper_wall_head",
            "dragon_head",
            "dragon_wall_head",
            "piglin_head",
            "piglin_wall_head",
            "player_head",
            "player_wall_head",
            "skeleton_skull",
            "skeleton_wall_skull",
            "wither_skeleton_skull",
            "wither_skeleton_wall_skull",
            "zombie_head",
            "zombie_wall_head",
        ],
    ),
    base("minecraft:smoker", &[]),
    base("minecraft:structure_block", &[]),
    since("minecraft:test_block", &[], 4325),
    since("minecraft:test_instance_block", &[], 4325),
    base("minecraft:trapped_chest", &[]),
    since("minecraft:trial_spawner", &[], 3698),
    since("minecraft:vault", &[], 3837),
];

fn vanilla_path(id: &str) -> &str {
    id.strip_prefix("minecraft:").unwrap_or(id)
}

pub fn block_entity_owner(block: &str, version: i32) -> Option<&'static str> {
    let block = vanilla_path(block);
    REGISTRATIONS
        .iter()
        .find(|entry| {
            entry.present(version)
                && if entry.blocks.is_empty() {
                    vanilla_path(entry.id) == block
                } else {
                    entry.blocks.contains(&block)
                }
        })
        .map(|entry| entry.id)
}

fn legacy_id(id: &str, version: i32) -> &str {
    // DataFixerUpper's V704 renamed the unnamespaced pre-1.11 tile entity IDs.
    if version >= 704 {
        return id;
    }
    match id {
        "Airportal" => "end_portal",
        "Banner" => "banner",
        "Beacon" => "beacon",
        "Cauldron" => "brewing_stand",
        "Chest" => "chest",
        "Comparator" => "comparator",
        "Control" => "command_block",
        "DLDetector" => "daylight_detector",
        "Dropper" => "dropper",
        "EnchantTable" => "enchanting_table",
        "EndGateway" => "end_gateway",
        "EnderChest" => "ender_chest",
        "Furnace" => "furnace",
        "Hopper" => "hopper",
        "MobSpawner" => "mob_spawner",
        "Piston" => "piston",
        "RecordPlayer" => "jukebox",
        "Sign" => "sign",
        "Skull" => "skull",
        "Structure" => "structure_block",
        "Trap" => "dispenser",
        _ => id,
    }
}

pub struct BlockEntityTypeCheck {
    pub expected: Option<&'static str>,
    pub registered: Option<&'static str>,
    pub diagnostic: Option<&'static str>,
}

pub fn check_block_entity_type(
    state: Option<&BlockStateKey>,
    record: &BlockEntity,
    version: i32,
) -> BlockEntityTypeCheck {
    let expected = state.and_then(|state| block_entity_owner(&state.name, version));
    // The litematic parser keeps a missing ID as "unknown", while retaining an
    // explicit `id` tag (even if its value is literally "unknown").
    let missing = record.id == "unknown" && record.data.get("id").is_none();
    let registered = if missing {
        expected
    } else {
        let saved = vanilla_path(legacy_id(&record.id, version));
        REGISTRATIONS
            .iter()
            .find(|entry| vanilla_path(entry.id) == saved && entry.present(version))
            .map(|entry| entry.id)
    };
    let diagnostic = match (registered, expected) {
        (None, _) if !missing => Some(UNKNOWN_BLOCK_ENTITY),
        (Some(saved), expected) if Some(saved) != expected => Some(BLOCK_ENTITY_MISMATCH),
        _ => None,
    };
    BlockEntityTypeCheck {
        expected,
        registered,
        diagnostic,
    }
}
