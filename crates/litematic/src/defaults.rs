use blockscope_scene::BlockStateKey;

pub(super) fn complete_palette(palette: &mut [BlockStateKey], version: i32) {
    for state in palette {
        // 1.16.5 vs 1.17 reports/blocks.json: only water retains level 1..3.
        if state.name == "minecraft:cauldron" {
            match state.properties.get("level").map(String::as_str) {
                Some("0") => {
                    state.properties.remove("level");
                }
                Some("1" | "2" | "3") => state.name = "minecraft:water_cauldron".into(),
                _ => {}
            }
        }
        let Some(block) = state.name.strip_prefix("minecraft:") else {
            continue;
        };
        for &(key, value) in properties(block, version) {
            if !state.properties.contains_key(key) {
                state.properties.insert(key.to_owned(), value.to_owned());
            }
        }
    }
}

// Java Edition release defaults from https://github.com/misode/mcmeta
// For each release in crates/entity/data/versions.json, take the second object
// per block in <release>-summary/blocks/data.json (the default from reports/blocks.json).
// Group identical property maps by the DataVersion interval where they apply.
#[rustfmt::skip]
fn properties(name: &str, version: i32) -> &'static [(&'static str, &'static str)] {
    match (version, name) {
        (3463..=3577, "creeper_wall_head" | "dragon_wall_head" | "piglin_wall_head"
            | "player_wall_head" | "skeleton_wall_skull" | "wither_skeleton_wall_skull"
            | "zombie_wall_head") => &[("facing", "north")],
        (3463..=3577, "creeper_head" | "dragon_head" | "piglin_head" | "player_head"
            | "skeleton_skull" | "wither_skeleton_skull" | "zombie_head") => &[("rotation", "0")],
        // Chains before 1.16.2 were always vertical and had no axis property.
        (2566..=4553, "chain") => &[("axis", "y"), ("waterlogged", "false")],
        (3463..=4785, "acacia_hanging_sign" | "bamboo_hanging_sign" | "birch_hanging_sign"
            | "cherry_hanging_sign" | "crimson_hanging_sign" | "dark_oak_hanging_sign"
            | "jungle_hanging_sign" | "mangrove_hanging_sign" | "oak_hanging_sign"
            | "spruce_hanging_sign" | "warped_hanging_sign") => &[("attached", "false"),
            ("rotation", "0"), ("waterlogged", "false")],
        (3463..=4785, "black_banner" | "blue_banner" | "brown_banner" | "cyan_banner"
            | "gray_banner" | "green_banner" | "light_blue_banner" | "light_gray_banner"
            | "lime_banner" | "magenta_banner" | "orange_banner" | "pink_banner"
            | "purple_banner" | "red_banner" | "white_banner" | "yellow_banner") => &[
            ("rotation", "0")],
        (3463..=4785, "acacia_sign" | "bamboo_sign" | "birch_sign" | "cherry_sign"
            | "crimson_sign" | "dark_oak_sign" | "jungle_sign" | "mangrove_sign"
            | "oak_sign" | "spruce_sign" | "warped_sign") => &[("rotation", "0"),
            ("waterlogged", "false")],
        (3463..=5023, "beetroots" | "cactus" | "carrots" | "chorus_flower" | "frosted_ice"
            | "kelp" | "melon_stem" | "nether_wart" | "potatoes" | "pumpkin_stem"
            | "sugar_cane" | "sweet_berry_bush" | "torchflower_crop" | "twisting_vines"
            | "weeping_vines" | "wheat") => &[("age", "0")],
        (3463..=5023, "cave_vines") => &[("age", "0"), ("berries", "false")],
        (3463..=5023, "fire") => &[("age", "0"), ("east", "false"), ("north", "false"),
            ("south", "false"), ("up",
            "false"), ("west", "false")],
        (3463..=5023, "cocoa") => &[("age", "0"), ("facing", "north")],
        (3463..=5023, "pitcher_crop") => &[("age", "0"), ("half", "lower")],
        (3463..=5023, "mangrove_propagule") => &[("age", "0"), ("hanging", "false"),
            ("stage", "0"), ("waterlogged", "false")],
        (3463..=5023, "bamboo") => &[("age", "0"), ("leaves", "none"), ("stage", "0")],
        (3463..=5023, "tripwire") => &[("attached", "false"), ("disarmed", "false"),
            ("east", "false"), ("north", "false"), ("powered", "false"), ("south", "false"),
            ("west", "false")],
        (3463..=5023, "tripwire_hook") => &[("attached", "false"), ("facing", "north"),
            ("powered", "false")],
        (3463..=5023, "bell") => &[("attachment", "floor"), ("facing", "north"),
            ("powered", "false")],
        (3463..=5023, "nether_portal") => &[("axis", "x")],
        (3463..=5023, "acacia_log" | "acacia_wood" | "bamboo_block" | "basalt" | "birch_log"
            | "birch_wood" | "bone_block" | "cherry_log" | "cherry_wood" | "crimson_hyphae"
            | "crimson_stem" | "dark_oak_log" | "dark_oak_wood" | "deepslate" | "hay_block"
            | "infested_deepslate" | "jungle_log" | "jungle_wood" | "mangrove_log"
            | "mangrove_wood" | "muddy_mangrove_roots" | "oak_log" | "oak_wood"
            | "ochre_froglight" | "pearlescent_froglight" | "polished_basalt"
            | "purpur_pillar" | "quartz_pillar" | "spruce_log" | "spruce_wood"
            | "stripped_acacia_log" | "stripped_acacia_wood" | "stripped_bamboo_block"
            | "stripped_birch_log" | "stripped_birch_wood" | "stripped_cherry_log"
            | "stripped_cherry_wood" | "stripped_crimson_hyphae" | "stripped_crimson_stem"
            | "stripped_dark_oak_log" | "stripped_dark_oak_wood" | "stripped_jungle_log"
            | "stripped_jungle_wood" | "stripped_mangrove_log" | "stripped_mangrove_wood"
            | "stripped_oak_log" | "stripped_oak_wood" | "stripped_spruce_log"
            | "stripped_spruce_wood" | "stripped_warped_hyphae" | "stripped_warped_stem"
            | "verdant_froglight" | "warped_hyphae" | "warped_stem") => &[("axis", "y")],
        (3463..=5023, "cave_vines_plant") => &[("berries", "false")],
        (3463..=5023, "cake") => &[("bites", "0")],
        (3463..=5023, "sculk_catalyst") => &[("bloom", "false")],
        (3463..=5023, "scaffolding") => &[("bottom", "false"), ("distance", "7"),
            ("waterlogged", "false")],
        (3463..=5023, "sculk_shrieker") => &[("can_summon", "false"), ("shrieking", "false"),
            ("waterlogged", "false")],
        (3463..=5023, "black_candle" | "blue_candle" | "brown_candle" | "candle"
            | "cyan_candle" | "gray_candle" | "green_candle" | "light_blue_candle"
            | "light_gray_candle" | "lime_candle" | "magenta_candle" | "orange_candle"
            | "pink_candle" | "purple_candle" | "red_candle" | "white_candle"
            | "yellow_candle") => &[("candles", "1"), ("lit", "false"), ("waterlogged", "false")],
        (3463..=5023, "respawn_anchor") => &[("charges", "0")],
        (3463..=5023, "chain_command_block" | "command_block" | "repeating_command_block") => &[
            ("conditional", "false"), ("facing", "north")],
        (3463..=5023, "decorated_pot") => &[("cracked", "false"), ("facing", "north"),
            ("waterlogged", "false")],
        (3463..=5023, "repeater") => &[("delay", "1"), ("facing", "north"), ("locked", "false"),
            ("powered", "false")],
        (3463..=5023, "acacia_leaves" | "azalea_leaves" | "birch_leaves" | "cherry_leaves"
            | "dark_oak_leaves" | "flowering_azalea_leaves" | "jungle_leaves"
            | "mangrove_leaves" | "oak_leaves" | "spruce_leaves") => &[("distance", "7"),
            ("persistent", "false"), ("waterlogged", "false")],
        (3463..=5023, "glow_lichen" | "sculk_vein") => &[("down", "false"), ("east", "false"),
            ("north", "false"), ("south", "false"), ("up",
            "false"),
            ("waterlogged", "false"), ("west", "false")],
        (3463..=5023, "chorus_plant") => &[("down", "false"), ("east", "false"),
            ("north", "false"), ("south", "false"), ("up",
            "false"),
            ("west", "false")],
        (3463..=5023, "brown_mushroom_block" | "mushroom_stem" | "red_mushroom_block") => &[
            ("down", "true"), ("east", "true"), ("north", "true"), ("south", "true"),
            ("up",
            "true"), ("west", "true")],
        (3463..=5023, "bubble_column") => &[("drag", "true")],
        (3463..=5023, "suspicious_gravel" | "suspicious_sand") => &[("dusted", "0")],
        (3463..=5023, "vine") => &[("east", "false"), ("north", "false"), ("south", "false"),
            ("up", "false"), ("west",
            "false")],
        (3463..=5023, "acacia_fence" | "bamboo_fence" | "birch_fence"
            | "black_stained_glass_pane" | "blue_stained_glass_pane"
            | "brown_stained_glass_pane" | "cherry_fence" | "crimson_fence"
            | "cyan_stained_glass_pane" | "dark_oak_fence" | "glass_pane"
            | "gray_stained_glass_pane" | "green_stained_glass_pane" | "iron_bars"
            | "jungle_fence" | "light_blue_stained_glass_pane"
            | "light_gray_stained_glass_pane" | "lime_stained_glass_pane"
            | "magenta_stained_glass_pane" | "mangrove_fence" | "nether_brick_fence"
            | "oak_fence" | "orange_stained_glass_pane" | "pink_stained_glass_pane"
            | "purple_stained_glass_pane" | "red_stained_glass_pane" | "spruce_fence"
            | "warped_fence" | "white_stained_glass_pane" | "yellow_stained_glass_pane") => &[
            ("east", "false"), ("north", "false"), ("south", "false"), ("waterlogged", "false"),
            ("west", "false")],
        (3463..=5023, "redstone_wire") => &[("east", "none"), ("north", "none"), ("power", "0"),
            ("south", "none"), ("west",
            "none")],
        (3463..=5023, "andesite_wall" | "blackstone_wall" | "brick_wall"
            | "cobbled_deepslate_wall" | "cobblestone_wall" | "deepslate_brick_wall"
            | "deepslate_tile_wall" | "diorite_wall" | "end_stone_brick_wall"
            | "granite_wall" | "mossy_cobblestone_wall" | "mossy_stone_brick_wall"
            | "mud_brick_wall" | "nether_brick_wall" | "polished_blackstone_brick_wall"
            | "polished_blackstone_wall" | "polished_deepslate_wall" | "prismarine_wall"
            | "red_nether_brick_wall" | "red_sandstone_wall" | "sandstone_wall"
            | "stone_brick_wall") => &[("east", "none"), ("north", "none"), ("south", "none"),
            ("up", "true"), ("waterlogged", "false"), ("west", "none")],
        (3463..=5023, "turtle_egg") => &[("eggs", "1"), ("hatch", "0")],
        (3463..=5023, "hopper") => &[("enabled", "true"), ("facing", "down")],
        (3463..=5023, "piston" | "sticky_piston") => &[("extended", "false"),
            ("facing", "north")],
        (3463..=5023, "end_portal_frame") => &[("eye", "false"), ("facing", "north")],
        (3463..=5023, "grindstone") => &[("face", "wall"), ("facing", "north")],
        (3463..=5023, "acacia_button" | "bamboo_button" | "birch_button" | "cherry_button"
            | "crimson_button" | "dark_oak_button" | "jungle_button" | "lever"
            | "mangrove_button" | "oak_button" | "polished_blackstone_button"
            | "spruce_button" | "stone_button" | "warped_button") => &[("face", "wall"),
            ("facing", "north"), ("powered", "false")],
        (3463..=5023, "anvil" | "attached_melon_stem" | "attached_pumpkin_stem"
            | "black_glazed_terracotta" | "black_wall_banner" | "blue_glazed_terracotta"
            | "blue_wall_banner" | "brown_glazed_terracotta" | "brown_wall_banner"
            | "carved_pumpkin" | "chipped_anvil" | "cyan_glazed_terracotta"
            | "cyan_wall_banner" | "damaged_anvil" | "gray_glazed_terracotta"
            | "gray_wall_banner" | "green_glazed_terracotta" | "green_wall_banner"
            | "jack_o_lantern" | "light_blue_glazed_terracotta" | "light_blue_wall_banner"
            | "light_gray_glazed_terracotta" | "light_gray_wall_banner"
            | "lime_glazed_terracotta" | "lime_wall_banner" | "loom"
            | "magenta_glazed_terracotta" | "magenta_wall_banner"
            | "orange_glazed_terracotta" | "orange_wall_banner" | "pink_glazed_terracotta"
            | "pink_wall_banner" | "purple_glazed_terracotta" | "purple_wall_banner"
            | "red_glazed_terracotta" | "red_wall_banner" | "soul_wall_torch"
            | "stonecutter" | "wall_torch" | "white_glazed_terracotta" | "white_wall_banner"
            | "yellow_glazed_terracotta" | "yellow_wall_banner") => &[("facing", "north")],
        (3463..=5023, "pink_petals") => &[("facing", "north"), ("flower_amount", "1")],
        (3463..=5023, "acacia_trapdoor" | "bamboo_trapdoor" | "birch_trapdoor"
            | "cherry_trapdoor" | "crimson_trapdoor" | "dark_oak_trapdoor" | "iron_trapdoor"
            | "jungle_trapdoor" | "mangrove_trapdoor" | "oak_trapdoor" | "spruce_trapdoor"
            | "warped_trapdoor") => &[("facing", "north"), ("half", "bottom"), ("open", "false"),
            ("powered", "false"), ("waterlogged", "false")],
        (3463..=5023, "acacia_stairs" | "andesite_stairs" | "bamboo_mosaic_stairs"
            | "bamboo_stairs" | "birch_stairs" | "blackstone_stairs" | "brick_stairs"
            | "cherry_stairs" | "cobbled_deepslate_stairs" | "cobblestone_stairs"
            | "crimson_stairs" | "cut_copper_stairs" | "dark_oak_stairs"
            | "dark_prismarine_stairs" | "deepslate_brick_stairs" | "deepslate_tile_stairs"
            | "diorite_stairs" | "end_stone_brick_stairs" | "exposed_cut_copper_stairs"
            | "granite_stairs" | "jungle_stairs" | "mangrove_stairs"
            | "mossy_cobblestone_stairs" | "mossy_stone_brick_stairs" | "mud_brick_stairs"
            | "nether_brick_stairs" | "oak_stairs" | "oxidized_cut_copper_stairs"
            | "polished_andesite_stairs" | "polished_blackstone_brick_stairs"
            | "polished_blackstone_stairs" | "polished_deepslate_stairs"
            | "polished_diorite_stairs" | "polished_granite_stairs"
            | "prismarine_brick_stairs" | "prismarine_stairs" | "purpur_stairs"
            | "quartz_stairs" | "red_nether_brick_stairs" | "red_sandstone_stairs"
            | "sandstone_stairs" | "smooth_quartz_stairs" | "smooth_red_sandstone_stairs"
            | "smooth_sandstone_stairs" | "spruce_stairs" | "stone_brick_stairs"
            | "stone_stairs" | "warped_stairs" | "waxed_cut_copper_stairs"
            | "waxed_exposed_cut_copper_stairs" | "waxed_oxidized_cut_copper_stairs"
            | "waxed_weathered_cut_copper_stairs" | "weathered_cut_copper_stairs") => &[
            ("facing", "north"), ("half", "bottom"), ("shape", "straight"),
            ("waterlogged",
            "false")],
        (3463..=5023, "acacia_door" | "bamboo_door" | "birch_door" | "cherry_door"
            | "crimson_door" | "dark_oak_door" | "iron_door" | "jungle_door"
            | "mangrove_door" | "oak_door" | "spruce_door" | "warped_door") => &[
            ("facing", "north"), ("half", "lower"), ("hinge", "left"), ("open", "false"),
            ("powered", "false")],
        (3463..=5023, "small_dripleaf") => &[("facing", "north"), ("half", "lower"),
            ("waterlogged", "false")],
        (3463..=5023, "lectern") => &[("facing", "north"), ("has_book", "false"),
            ("powered", "false")],
        (3463..=5023, "bee_nest" | "beehive") => &[("facing", "north"), ("honey_level", "0")],
        (3463..=5023, "acacia_fence_gate" | "bamboo_fence_gate" | "birch_fence_gate"
            | "cherry_fence_gate" | "crimson_fence_gate" | "dark_oak_fence_gate"
            | "jungle_fence_gate" | "mangrove_fence_gate" | "oak_fence_gate"
            | "spruce_fence_gate" | "warped_fence_gate") => &[("facing", "north"),
            ("in_wall", "false"), ("open", "false"), ("powered", "false")],
        (3463..=5023, "blast_furnace" | "furnace" | "smoker") => &[("facing", "north"),
            ("lit", "false")],
        (3463..=5023, "redstone_wall_torch") => &[("facing", "north"), ("lit", "true")],
        (3463..=5023, "campfire" | "soul_campfire") => &[("facing", "north"), ("lit", "true"),
            ("signal_fire", "false"), ("waterlogged",
            "false")],
        (3463..=5023, "comparator") => &[("facing", "north"), ("mode", "compare"),
            ("powered", "false")],
        (3463..=5023, "black_bed" | "blue_bed" | "brown_bed" | "cyan_bed" | "gray_bed"
            | "green_bed" | "light_blue_bed" | "light_gray_bed" | "lime_bed" | "magenta_bed"
            | "orange_bed" | "pink_bed" | "purple_bed" | "red_bed" | "white_bed"
            | "yellow_bed") => &[("facing", "north"), ("occupied", "false"), ("part", "foot")],
        (3463..=5023, "barrel") => &[("facing", "north"), ("open", "false")],
        (3463..=5023, "calibrated_sculk_sensor") => &[("facing", "north"), ("power", "0"),
            ("sculk_sensor_phase", "inactive"), ("waterlogged", "false")],
        (3463..=5023, "piston_head") => &[("facing", "north"), ("short", "false"),
            ("type", "normal")],
        (3463..=5023, "chiseled_bookshelf") => &[("facing", "north"),
            ("slot_0_occupied", "false"), ("slot_1_occupied", "false"),
            ("slot_2_occupied", "false"), ("slot_3_occupied", "false"),
            ("slot_4_occupied",
            "false"), ("slot_5_occupied", "false")],
        (3463..=5023, "big_dripleaf") => &[("facing", "north"), ("tilt", "none"),
            ("waterlogged", "false")],
        (3463..=5023, "dispenser" | "dropper") => &[("facing", "north"), ("triggered", "false")],
        (3463..=5023, "moving_piston") => &[("facing", "north"), ("type", "normal")],
        (3463..=5023, "chest" | "trapped_chest") => &[("facing", "north"), ("type", "single"),
            ("waterlogged", "false")],
        (3463..=5023, "acacia_wall_hanging_sign" | "acacia_wall_sign"
            | "bamboo_wall_hanging_sign" | "bamboo_wall_sign" | "big_dripleaf_stem"
            | "birch_wall_hanging_sign" | "birch_wall_sign" | "cherry_wall_hanging_sign"
            | "cherry_wall_sign" | "crimson_wall_hanging_sign" | "crimson_wall_sign"
            | "dark_oak_wall_hanging_sign" | "dark_oak_wall_sign" | "ender_chest"
            | "jungle_wall_hanging_sign" | "jungle_wall_sign" | "ladder"
            | "mangrove_wall_hanging_sign" | "mangrove_wall_sign" | "oak_wall_hanging_sign"
            | "oak_wall_sign" | "spruce_wall_hanging_sign" | "spruce_wall_sign"
            | "warped_wall_hanging_sign" | "warped_wall_sign") => &[("facing", "north"),
            ("waterlogged", "false")],
        (3463..=5023, "brain_coral_wall_fan" | "bubble_coral_wall_fan"
            | "dead_brain_coral_wall_fan" | "dead_bubble_coral_wall_fan"
            | "dead_fire_coral_wall_fan" | "dead_horn_coral_wall_fan"
            | "dead_tube_coral_wall_fan" | "fire_coral_wall_fan" | "horn_coral_wall_fan"
            | "tube_coral_wall_fan") => &[("facing", "north"), ("waterlogged", "true")],
        (3463..=5023, "observer") => &[("facing", "south"), ("powered", "false")],
        (3463..=5023, "black_shulker_box" | "blue_shulker_box" | "brown_shulker_box"
            | "cyan_shulker_box" | "end_rod" | "gray_shulker_box" | "green_shulker_box"
            | "light_blue_shulker_box" | "light_gray_shulker_box" | "lime_shulker_box"
            | "magenta_shulker_box" | "orange_shulker_box" | "pink_shulker_box"
            | "purple_shulker_box" | "red_shulker_box" | "shulker_box" | "white_shulker_box"
            | "yellow_shulker_box") => &[("facing", "up")],
        (3463..=5023, "lightning_rod") => &[("facing", "up"), ("powered", "false"),
            ("waterlogged", "false")],
        (3463..=5023, "amethyst_cluster" | "large_amethyst_bud" | "medium_amethyst_bud"
            | "small_amethyst_bud") => &[("facing", "up"), ("waterlogged", "false")],
        (3463..=5023, "large_fern" | "lilac" | "peony" | "pitcher_plant" | "rose_bush"
            | "sunflower" | "tall_grass" | "tall_seagrass") => &[("half", "lower")],
        (3463..=5023, "lantern" | "soul_lantern") => &[("hanging", "false"),
            ("waterlogged", "false")],
        (3463..=5023, "brewing_stand") => &[("has_bottle_0", "false"), ("has_bottle_1", "false"),
            ("has_bottle_2", "false")],
        (3463..=5023, "jukebox") => &[("has_record", "false")],
        (3463..=5023, "sniffer_egg") => &[("hatch", "0")],
        (3463..=5023, "note_block") => &[("instrument", "harp"), ("note", "0"),
            ("powered", "false")],
        (3463..=5023, "daylight_detector") => &[("inverted", "false"), ("power", "0")],
        (3463..=5023, "snow") => &[("layers", "1")],
        (3463..=5023, "composter" | "lava" | "water") => &[("level", "0")],
        (3463..=5023, "powder_snow_cauldron" | "water_cauldron") => &[("level", "1")],
        (3463..=5023, "light") => &[("level", "15"), ("waterlogged", "false")],
        (3463..=5023, "black_candle_cake" | "blue_candle_cake" | "brown_candle_cake"
            | "candle_cake" | "cyan_candle_cake" | "deepslate_redstone_ore"
            | "gray_candle_cake" | "green_candle_cake" | "light_blue_candle_cake"
            | "light_gray_candle_cake" | "lime_candle_cake" | "magenta_candle_cake"
            | "orange_candle_cake" | "pink_candle_cake" | "purple_candle_cake"
            | "red_candle_cake" | "redstone_lamp" | "redstone_ore" | "white_candle_cake"
            | "yellow_candle_cake") => &[("lit", "false")],
        (3463..=5023, "redstone_torch") => &[("lit", "true")],
        (3463..=5023, "structure_block") => &[("mode", "load")],
        (3463..=5023, "farmland") => &[("moisture", "0")],
        (3463..=5023, "jigsaw") => &[("orientation", "north_up")],
        (3463..=5023, "sea_pickle") => &[("pickles", "1"), ("waterlogged", "true")],
        (3463..=5023, "heavy_weighted_pressure_plate" | "light_weighted_pressure_plate"
            | "target") => &[("power", "0")],
        (3463..=5023, "sculk_sensor") => &[("power", "0"), ("sculk_sensor_phase", "inactive"),
            ("waterlogged", "false")],
        (3463..=5023, "acacia_pressure_plate" | "bamboo_pressure_plate"
            | "birch_pressure_plate" | "cherry_pressure_plate" | "crimson_pressure_plate"
            | "dark_oak_pressure_plate" | "jungle_pressure_plate"
            | "mangrove_pressure_plate" | "oak_pressure_plate"
            | "polished_blackstone_pressure_plate" | "spruce_pressure_plate"
            | "stone_pressure_plate" | "warped_pressure_plate") => &[("powered", "false")],
        (3463..=5023, "activator_rail" | "detector_rail" | "powered_rail") => &[
            ("powered", "false"), ("shape", "north_south"), ("waterlogged", "false")],
        (3463..=5023, "rail") => &[("shape", "north_south"), ("waterlogged", "false")],
        (3463..=5023, "grass_block" | "mycelium" | "podzol") => &[("snowy", "false")],
        (3463..=5023, "acacia_sapling" | "birch_sapling" | "cherry_sapling"
            | "dark_oak_sapling" | "jungle_sapling" | "oak_sapling" | "spruce_sapling") => &[
            ("stage", "0")],
        (3463..=5023, "pointed_dripstone") => &[("thickness", "tip"),
            ("vertical_direction", "up"), ("waterlogged", "false")],
        (3463..=5023, "acacia_slab" | "andesite_slab" | "bamboo_mosaic_slab" | "bamboo_slab"
            | "birch_slab" | "blackstone_slab" | "brick_slab" | "cherry_slab"
            | "cobbled_deepslate_slab" | "cobblestone_slab" | "crimson_slab"
            | "cut_copper_slab" | "cut_red_sandstone_slab" | "cut_sandstone_slab"
            | "dark_oak_slab" | "dark_prismarine_slab" | "deepslate_brick_slab"
            | "deepslate_tile_slab" | "diorite_slab" | "end_stone_brick_slab"
            | "exposed_cut_copper_slab" | "granite_slab" | "jungle_slab" | "mangrove_slab"
            | "mossy_cobblestone_slab" | "mossy_stone_brick_slab" | "mud_brick_slab"
            | "nether_brick_slab" | "oak_slab" | "oxidized_cut_copper_slab"
            | "petrified_oak_slab" | "polished_andesite_slab"
            | "polished_blackstone_brick_slab" | "polished_blackstone_slab"
            | "polished_deepslate_slab" | "polished_diorite_slab" | "polished_granite_slab"
            | "prismarine_brick_slab" | "prismarine_slab" | "purpur_slab" | "quartz_slab"
            | "red_nether_brick_slab" | "red_sandstone_slab" | "sandstone_slab"
            | "smooth_quartz_slab" | "smooth_red_sandstone_slab" | "smooth_sandstone_slab"
            | "smooth_stone_slab" | "spruce_slab" | "stone_brick_slab" | "stone_slab"
            | "warped_slab" | "waxed_cut_copper_slab" | "waxed_exposed_cut_copper_slab"
            | "waxed_oxidized_cut_copper_slab" | "waxed_weathered_cut_copper_slab"
            | "weathered_cut_copper_slab") => &[("type", "bottom"), ("waterlogged", "false")],
        (3463..=5023, "tnt") => &[("unstable", "false")],
        (3463..=5023, "hanging_roots" | "mangrove_roots") => &[("waterlogged", "false")],
        (3463..=5023, "brain_coral" | "brain_coral_fan" | "bubble_coral"
            | "bubble_coral_fan" | "conduit" | "dead_brain_coral" | "dead_brain_coral_fan"
            | "dead_bubble_coral" | "dead_bubble_coral_fan" | "dead_fire_coral"
            | "dead_fire_coral_fan" | "dead_horn_coral" | "dead_horn_coral_fan"
            | "dead_tube_coral" | "dead_tube_coral_fan" | "fire_coral" | "fire_coral_fan"
            | "horn_coral" | "horn_coral_fan" | "tube_coral" | "tube_coral_fan") => &[
            ("waterlogged", "true")],
        (3578..=5023, "creeper_wall_head" | "dragon_wall_head" | "piglin_wall_head"
            | "player_wall_head" | "skeleton_wall_skull" | "wither_skeleton_wall_skull"
            | "zombie_wall_head") => &[("facing", "north"), ("powered", "false")],
        (3578..=5023, "creeper_head" | "dragon_head" | "piglin_head" | "player_head"
            | "skeleton_skull" | "wither_skeleton_skull" | "zombie_head") => &[
            ("powered", "false"), ("rotation", "0")],
        (3578..=5023, "barrier") => &[("waterlogged", "false")],
        (3698..=3836, "trial_spawner") => &[("trial_spawner_state", "inactive")],
        (3698..=5023, "crafter") => &[("crafting", "false"), ("orientation", "north_up"),
            ("triggered", "false")],
        (3698..=5023, "polished_tuff_wall" | "tuff_brick_wall" | "tuff_wall") => &[
            ("east", "none"), ("north", "none"), ("south", "none"), ("up", "true"),
            ("waterlogged", "false"), ("west", "none")],
        (3698..=5023, "copper_trapdoor" | "exposed_copper_trapdoor"
            | "oxidized_copper_trapdoor" | "waxed_copper_trapdoor"
            | "waxed_exposed_copper_trapdoor" | "waxed_oxidized_copper_trapdoor"
            | "waxed_weathered_copper_trapdoor" | "weathered_copper_trapdoor") => &[
            ("facing", "north"), ("half", "bottom"), ("open", "false"), ("powered", "false"),
            ("waterlogged", "false")],
        (3698..=5023, "polished_tuff_stairs" | "tuff_brick_stairs" | "tuff_stairs") => &[
            ("facing", "north"), ("half", "bottom"), ("shape", "straight"),
            ("waterlogged",
            "false")],
        (3698..=5023, "copper_door" | "exposed_copper_door" | "oxidized_copper_door"
            | "waxed_copper_door" | "waxed_exposed_copper_door"
            | "waxed_oxidized_copper_door" | "waxed_weathered_copper_door"
            | "weathered_copper_door") => &[("facing", "north"), ("half", "lower"),
            ("hinge", "left"), ("open", "false"), ("powered", "false")],
        (3698..=5023, "copper_bulb" | "exposed_copper_bulb" | "oxidized_copper_bulb"
            | "waxed_copper_bulb" | "waxed_exposed_copper_bulb"
            | "waxed_oxidized_copper_bulb" | "waxed_weathered_copper_bulb"
            | "weathered_copper_bulb") => &[("lit", "false"), ("powered", "false")],
        (3698..=5023, "polished_tuff_slab" | "tuff_brick_slab" | "tuff_slab") => &[
            ("type", "bottom"), ("waterlogged", "false")],
        (3698..=5023, "copper_grate" | "exposed_copper_grate" | "oxidized_copper_grate"
            | "waxed_copper_grate" | "waxed_exposed_copper_grate"
            | "waxed_oxidized_copper_grate" | "waxed_weathered_copper_grate"
            | "weathered_copper_grate") => &[("waterlogged", "false")],
        (3837..=5023, "vault") => &[("facing", "north"), ("ominous", "false"),
            ("vault_state", "inactive")],
        (3837..=5023, "trial_spawner") => &[("ominous", "false"),
            ("trial_spawner_state", "inactive")],
        (3837..=5023, "heavy_core") => &[("waterlogged", "false")],
        (4080..=4188, "creaking_heart") => &[("axis", "y"), ("creaking", "disabled")],
        (4080..=4785, "pale_oak_hanging_sign") => &[("attached", "false"), ("rotation", "0"),
            ("waterlogged", "false")],
        (4080..=4785, "pale_oak_sign") => &[("rotation", "0"), ("waterlogged", "false")],
        (4080..=5023, "pale_oak_log" | "pale_oak_wood" | "stripped_pale_oak_log"
            | "stripped_pale_oak_wood") => &[("axis", "y")],
        (4080..=5023, "pale_moss_carpet") => &[("bottom", "true"), ("east", "none"),
            ("north", "none"), ("south", "none"), ("west",
            "none")],
        (4080..=5023, "pale_oak_leaves") => &[("distance", "7"), ("persistent", "false"),
            ("waterlogged", "false")],
        (4080..=5023, "pale_oak_fence") => &[("east", "false"), ("north", "false"),
            ("south", "false"), ("waterlogged", "false"), ("west", "false")],
        (4080..=5023, "pale_oak_button") => &[("face", "wall"), ("facing", "north"),
            ("powered", "false")],
        (4080..=5023, "pale_oak_trapdoor") => &[("facing", "north"), ("half", "bottom"),
            ("open", "false"), ("powered", "false"), ("waterlogged", "false")],
        (4080..=5023, "pale_oak_stairs") => &[("facing", "north"), ("half", "bottom"),
            ("shape", "straight"), ("waterlogged",
            "false")],
        (4080..=5023, "pale_oak_door") => &[("facing", "north"), ("half", "lower"),
            ("hinge", "left"), ("open", "false"), ("powered", "false")],
        (4080..=5023, "pale_oak_fence_gate") => &[("facing", "north"), ("in_wall", "false"),
            ("open", "false"), ("powered", "false")],
        (4080..=5023, "pale_oak_wall_hanging_sign" | "pale_oak_wall_sign") => &[
            ("facing", "north"), ("waterlogged", "false")],
        (4080..=5023, "pale_oak_pressure_plate") => &[("powered", "false")],
        (4080..=5023, "pale_oak_sapling") => &[("stage", "0")],
        (4080..=5023, "pale_hanging_moss") => &[("tip", "true")],
        (4080..=5023, "pale_oak_slab") => &[("type", "bottom"), ("waterlogged", "false")],
        (4189..=4324, "creaking_heart") => &[("active", "false"), ("axis", "y"),
            ("natural", "false")],
        (4189..=5023, "resin_clump") => &[("down", "false"), ("east", "false"),
            ("north", "false"), ("south", "false"), ("up",
            "false"),
            ("waterlogged", "false"), ("west", "false")],
        (4189..=5023, "resin_brick_wall") => &[("east", "none"), ("north", "none"),
            ("south", "none"), ("up", "true"), ("waterlogged", "false"), ("west", "none")],
        (4189..=5023, "resin_brick_stairs") => &[("facing", "north"), ("half", "bottom"),
            ("shape", "straight"), ("waterlogged",
            "false")],
        (4189..=5023, "resin_brick_slab") => &[("type", "bottom"), ("waterlogged", "false")],
        (4325..=5023, "creaking_heart") => &[("axis", "y"), ("creaking_heart_state", "uprooted"),
            ("natural", "false")],
        (4325..=5023, "wildflowers") => &[("facing", "north"), ("flower_amount", "1")],
        (4325..=5023, "leaf_litter") => &[("facing", "north"), ("segment_amount", "1")],
        (4325..=5023, "test_block") => &[("mode", "start")],
        (4435..=5023, "dried_ghast") => &[("facing", "north"), ("hydration", "0"),
            ("waterlogged", "false")],
        (4554..=5023, "copper_chain" | "exposed_copper_chain" | "iron_chain"
            | "oxidized_copper_chain" | "waxed_copper_chain" | "waxed_exposed_copper_chain"
            | "waxed_oxidized_copper_chain" | "waxed_weathered_copper_chain"
            | "weathered_copper_chain") => &[("axis", "y"), ("waterlogged", "false")],
        (4554..=5023, "copper_golem_statue" | "exposed_copper_golem_statue"
            | "oxidized_copper_golem_statue" | "waxed_copper_golem_statue"
            | "waxed_exposed_copper_golem_statue" | "waxed_oxidized_copper_golem_statue"
            | "waxed_weathered_copper_golem_statue" | "weathered_copper_golem_statue") => &[
            ("copper_golem_pose", "standing"), ("facing", "north"), ("waterlogged", "false")],
        (4554..=5023, "copper_bars" | "exposed_copper_bars" | "oxidized_copper_bars"
            | "waxed_copper_bars" | "waxed_exposed_copper_bars"
            | "waxed_oxidized_copper_bars" | "waxed_weathered_copper_bars"
            | "weathered_copper_bars") => &[("east", "false"), ("north", "false"),
            ("south", "false"), ("waterlogged", "false"), ("west", "false")],
        (4554..=5023, "copper_wall_torch") => &[("facing", "north")],
        (4554..=5023, "acacia_shelf" | "bamboo_shelf" | "birch_shelf" | "cherry_shelf"
            | "crimson_shelf" | "dark_oak_shelf" | "jungle_shelf" | "mangrove_shelf"
            | "oak_shelf" | "pale_oak_shelf" | "spruce_shelf" | "warped_shelf") => &[
            ("facing", "north"), ("powered", "false"), ("side_chain", "unconnected"),
            ("waterlogged", "false")],
        (4554..=5023, "copper_chest" | "exposed_copper_chest" | "oxidized_copper_chest"
            | "waxed_copper_chest" | "waxed_exposed_copper_chest"
            | "waxed_oxidized_copper_chest" | "waxed_weathered_copper_chest"
            | "weathered_copper_chest") => &[("facing", "north"), ("type", "single"),
            ("waterlogged", "false")],
        (4554..=5023, "exposed_lightning_rod" | "oxidized_lightning_rod"
            | "waxed_exposed_lightning_rod" | "waxed_lightning_rod"
            | "waxed_oxidized_lightning_rod" | "waxed_weathered_lightning_rod"
            | "weathered_lightning_rod") => &[("facing", "up"), ("powered", "false"),
            ("waterlogged", "false")],
        (4554..=5023, "copper_lantern" | "exposed_copper_lantern"
            | "oxidized_copper_lantern" | "waxed_copper_lantern"
            | "waxed_exposed_copper_lantern" | "waxed_oxidized_copper_lantern"
            | "waxed_weathered_copper_lantern" | "weathered_copper_lantern") => &[
            ("hanging", "false"), ("waterlogged", "false")],
        (4786..=5023, "acacia_hanging_sign" | "bamboo_hanging_sign" | "birch_hanging_sign"
            | "cherry_hanging_sign" | "crimson_hanging_sign" | "dark_oak_hanging_sign"
            | "jungle_hanging_sign" | "mangrove_hanging_sign" | "oak_hanging_sign"
            | "pale_oak_hanging_sign" | "spruce_hanging_sign" | "warped_hanging_sign") => &[
            ("attached", "false"), ("rotation", "8"), ("waterlogged", "false")],
        (4786..=5023, "black_banner" | "blue_banner" | "brown_banner" | "cyan_banner"
            | "gray_banner" | "green_banner" | "light_blue_banner" | "light_gray_banner"
            | "lime_banner" | "magenta_banner" | "orange_banner" | "pink_banner"
            | "purple_banner" | "red_banner" | "white_banner" | "yellow_banner") => &[
            ("rotation", "8")],
        (4786..=5023, "acacia_sign" | "bamboo_sign" | "birch_sign" | "cherry_sign"
            | "crimson_sign" | "dark_oak_sign" | "jungle_sign" | "mangrove_sign"
            | "oak_sign" | "pale_oak_sign" | "spruce_sign" | "warped_sign") => &[
            ("rotation", "8"), ("waterlogged", "false")],
        (4903..=5023, "cinnabar_brick_wall" | "cinnabar_wall" | "polished_cinnabar_wall"
            | "polished_sulfur_wall" | "sulfur_brick_wall" | "sulfur_wall") => &[
            ("east", "none"), ("north", "none"), ("south", "none"), ("up", "true"),
            ("waterlogged", "false"), ("west", "none")],
        (4903..=5023, "cinnabar_brick_stairs" | "cinnabar_stairs"
            | "polished_cinnabar_stairs" | "polished_sulfur_stairs" | "sulfur_brick_stairs"
            | "sulfur_stairs") => &[("facing", "north"), ("half", "bottom"),
            ("shape", "straight"), ("waterlogged",
            "false")],
        (4903..=5023, "potent_sulfur") => &[("potent_sulfur_state", "dry")],
        (4903..=5023, "sulfur_spike") => &[("thickness", "tip"), ("vertical_direction", "up"),
            ("waterlogged", "false")],
        (4903..=5023, "cinnabar_brick_slab" | "cinnabar_slab" | "polished_cinnabar_slab"
            | "polished_sulfur_slab" | "sulfur_brick_slab" | "sulfur_slab") => &[
            ("type", "bottom"), ("waterlogged", "false")],
        (5023..=5023, "shelf_mushroom") => &[("age", "0"), ("facing", "north")],
        (5023..=5023, "poplar_hanging_sign") => &[("attached", "false"), ("rotation", "8"),
            ("waterlogged", "false")],
        (5023..=5023, "poplar_log" | "poplar_wood" | "stripped_poplar_log"
            | "stripped_poplar_wood") => &[("axis", "y")],
        (5023..=5023, "orange_poplar_leaves" | "red_poplar_leaves" | "yellow_poplar_leaves") => &[
            ("distance", "7"), ("persistent", "false"), ("waterlogged", "false")],
        (5023..=5023, "poplar_fence") => &[("east", "false"), ("north", "false"),
            ("south", "false"), ("waterlogged", "false"), ("west", "false")],
        (5023..=5023, "poplar_button") => &[("face", "wall"), ("facing", "north"),
            ("powered", "false")],
        (5023..=5023, "poplar_trapdoor") => &[("facing", "north"), ("half", "bottom"),
            ("open", "false"), ("powered", "false"), ("waterlogged", "false")],
        (5023..=5023, "black_concrete_stairs" | "black_wool_stairs" | "blue_concrete_stairs"
            | "blue_wool_stairs" | "brown_concrete_stairs" | "brown_wool_stairs"
            | "cyan_concrete_stairs" | "cyan_wool_stairs" | "gray_concrete_stairs"
            | "gray_wool_stairs" | "green_concrete_stairs" | "green_wool_stairs"
            | "light_blue_concrete_stairs" | "light_blue_wool_stairs"
            | "light_gray_concrete_stairs" | "light_gray_wool_stairs"
            | "lime_concrete_stairs" | "lime_wool_stairs" | "magenta_concrete_stairs"
            | "magenta_wool_stairs" | "orange_concrete_stairs" | "orange_wool_stairs"
            | "pink_concrete_stairs" | "pink_wool_stairs" | "poplar_stairs"
            | "purple_concrete_stairs" | "purple_wool_stairs" | "red_concrete_stairs"
            | "red_wool_stairs" | "white_concrete_stairs" | "white_wool_stairs"
            | "yellow_concrete_stairs" | "yellow_wool_stairs") => &[("facing", "north"),
            ("half", "bottom"), ("shape", "straight"), ("waterlogged",
            "false")],
        (5023..=5023, "poplar_door") => &[("facing", "north"), ("half", "lower"),
            ("hinge", "left"), ("open", "false"), ("powered", "false")],
        (5023..=5023, "poplar_fence_gate") => &[("facing", "north"), ("in_wall", "false"),
            ("open", "false"), ("powered", "false")],
        (5023..=5023, "straw_bed") => &[("facing", "north"), ("occupied", "false"),
            ("part", "foot")],
        (5023..=5023, "poplar_shelf") => &[("facing", "north"), ("powered", "false"),
            ("side_chain", "unconnected"), ("waterlogged", "false")],
        (5023..=5023, "poplar_wall_hanging_sign" | "poplar_wall_sign") => &[("facing", "north"),
            ("waterlogged", "false")],
        (5023..=5023, "poplar_pressure_plate") => &[("powered", "false")],
        (5023..=5023, "poplar_sign") => &[("rotation", "8"), ("waterlogged", "false")],
        (5023..=5023, "poplar_sapling") => &[("stage", "0")],
        (5023..=5023, "black_concrete_slab" | "black_wool_slab" | "blue_concrete_slab"
            | "blue_wool_slab" | "brown_concrete_slab" | "brown_wool_slab"
            | "cyan_concrete_slab" | "cyan_wool_slab" | "gray_concrete_slab"
            | "gray_wool_slab" | "green_concrete_slab" | "green_wool_slab"
            | "light_blue_concrete_slab" | "light_blue_wool_slab"
            | "light_gray_concrete_slab" | "light_gray_wool_slab" | "lime_concrete_slab"
            | "lime_wool_slab" | "magenta_concrete_slab" | "magenta_wool_slab"
            | "orange_concrete_slab" | "orange_wool_slab" | "pink_concrete_slab"
            | "pink_wool_slab" | "poplar_slab" | "purple_concrete_slab" | "purple_wool_slab"
            | "red_concrete_slab" | "red_wool_slab" | "white_concrete_slab"
            | "white_wool_slab" | "yellow_concrete_slab" | "yellow_wool_slab") => &[
            ("type", "bottom"), ("waterlogged", "false")],
        _ => &[],
    }
}
