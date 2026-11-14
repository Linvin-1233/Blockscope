//! Local reflection dumper for vanilla model layers.
//!
//! The dumper is a Java helper compiled on demand against a user-supplied
//! client jar. It never writes game code or assets into the repository; the
//! Rust side only relays JSON to stdout.

use crate::error::{Error, Result};
use blockscope_entity::{EntityCatalog, ModelFamily, ModelPart};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const SOURCE: &str = include_str!("../tools/ModelDump.java");
const CLASS_NAME: &str = "ModelDump";
const HEIGHT: f64 = 24.0;
const EPSILON: f64 = 1e-3;

#[path = "model_audit_matching.rs"]
mod matching;
use matching::boxes_match;

pub fn dump(
    jar: &str,
    class: &str,
    method: &str,
    width: u32,
    height: u32,
    deformation: f32,
    libraries: Option<&str>,
) -> Result<()> {
    let output = run_dump(
        jar,
        &[
            class.to_string(),
            method.to_string(),
            width.to_string(),
            height.to_string(),
            deformation.to_string(),
        ],
        libraries,
    )?;
    print!("{output}");
    Ok(())
}

pub fn dump_layer(jar: &str, layer: &str, libraries: Option<&str>) -> Result<()> {
    let output = dump_layer_json(jar, layer, libraries)?;
    print!("{output}");
    Ok(())
}

fn dump_layer_json(jar: &str, layer: &str, libraries: Option<&str>) -> Result<String> {
    run_dump(jar, &[format!("layer:{layer}")], libraries)
}

fn run_dump(jar: &str, args: &[String], libraries: Option<&str>) -> Result<String> {
    let jar = Path::new(jar);
    if !jar.is_file() {
        return Err(Error::message(format!(
            "client jar does not exist: {}",
            jar.display()
        )));
    }
    let libraries = libraries
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("MINECRAFT_LIBRARIES").map(PathBuf::from))
        .ok_or_else(|| {
            Error::message(
                "missing --libraries <dir> (or MINECRAFT_LIBRARIES); \
                 point it at the 26.2 library jars",
            )
        })?;
    if !libraries.is_dir() {
        return Err(Error::message(format!(
            "library directory does not exist: {}",
            libraries.display()
        )));
    }

    let work = std::env::temp_dir().join("blockscope-model-dump");
    fs::create_dir_all(&work).map_err(|error| Error::message(error.to_string()))?;
    let source = work.join("ModelDump.java");
    let compiled = work.join(format!("{CLASS_NAME}.class"));
    if fs::read_to_string(&source).ok().as_deref() != Some(SOURCE) || !compiled.is_file() {
        fs::write(&source, SOURCE).map_err(|error| Error::message(error.to_string()))?;
        let classpath = classpath(jar, &libraries);
        let output = Command::new("javac")
            .arg("-cp")
            .arg(&classpath)
            .arg("-d")
            .arg(&work)
            .arg(&source)
            .output()
            .map_err(|error| Error::message(format!("javac: {error}")))?;
        if !output.status.success() {
            return Err(Error::message(format!(
                "javac failed:\n{}",
                String::from_utf8_lossy(&output.stderr)
            )));
        }
    }

    let classpath = format!(
        "{}{}{}",
        work.display(),
        path_separator(),
        classpath(jar, &libraries)
    );
    let output = Command::new("java")
        .arg("-cp")
        .arg(classpath)
        .arg(CLASS_NAME)
        .args(args)
        .output()
        .map_err(|error| Error::message(format!("java: {error}")))?;
    if !output.status.success() {
        return Err(Error::message(format!(
            "model dump failed:\n{}",
            String::from_utf8_lossy(&output.stderr)
        )));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn classpath(jar: &Path, libraries: &Path) -> String {
    let mut entries = vec![jar.to_string_lossy().into_owned()];
    if let Ok(read_dir) = fs::read_dir(libraries) {
        let mut jars = read_dir
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.path())
            .filter(|path| {
                path.extension()
                    .is_some_and(|extension| extension.eq_ignore_ascii_case("jar"))
            })
            .collect::<Vec<_>>();
        jars.sort();
        entries.extend(
            jars.into_iter()
                .map(|path| path.to_string_lossy().into_owned()),
        );
    }
    entries.join(path_separator())
}

fn path_separator() -> &'static str {
    if cfg!(windows) { ";" } else { ":" }
}

// ---------------------------------------------------------------------------
// Normalized model audit
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
struct RawLayer {
    #[serde(rename = "textureWidth")]
    texture_width: u32,
    #[serde(rename = "textureHeight")]
    texture_height: u32,
    parts: Vec<RawPart>,
}

#[derive(Debug, Deserialize)]
struct RawPart {
    name: String,
    x: f64,
    y: f64,
    z: f64,
    #[serde(rename = "xRot")]
    x_rot: f64,
    #[serde(rename = "yRot")]
    y_rot: f64,
    #[serde(rename = "zRot")]
    z_rot: f64,
    #[serde(rename = "xScale", default = "one")]
    x_scale: f64,
    #[serde(rename = "yScale", default = "one")]
    y_scale: f64,
    #[serde(rename = "zScale", default = "one")]
    z_scale: f64,
    #[serde(default)]
    boxes: Vec<RawBox>,
    #[serde(default)]
    children: Vec<RawPart>,
}

#[derive(Debug, Deserialize)]
struct RawBox {
    origin: [f64; 3],
    dimensions: [f64; 3],
    grow: [f64; 3],
    mirror: bool,
    u: f64,
    v: f64,
    #[serde(rename = "uScale", default = "one")]
    u_scale: f64,
    #[serde(rename = "vScale", default = "one")]
    v_scale: f64,
}

fn one() -> f64 {
    1.0
}

#[derive(Debug, Clone)]
struct NormalizedPart {
    pivot: [f64; 3],
    rotation: [f64; 3],
    boxes: Vec<NormalizedBox>,
}

#[derive(Debug, Clone)]
struct NormalizedBox {
    from: [f64; 3],
    to: [f64; 3],
    uv: [f64; 2],
    inflate: f64,
    mirror: bool,
}

#[derive(Debug, Clone, Copy)]
struct RootTransform {
    scale: [f64; 3],
    translation: [f64; 3],
    height: f64,
}

impl RootTransform {
    fn from_layer(dump: &RawLayer) -> Result<Self> {
        if dump.parts.len() != 1 {
            return Err(Error::message("normalizer requires exactly one root part"));
        }
        let Some(root) = dump.parts.first() else {
            return Err(Error::message("model dump has no root part"));
        };
        if !root.boxes.is_empty() {
            return Err(Error::message(
                "root boxes are not supported by the normalizer",
            ));
        }
        if root.x_rot != 0.0 || root.y_rot != 0.0 || root.z_rot != 0.0 {
            return Err(Error::message(format!(
                "root rotation is not supported by the normalizer: {} / {} / {}",
                root.x_rot, root.y_rot, root.z_rot
            )));
        }
        let scale = [root.x_scale, root.y_scale, root.z_scale];
        let translation = [root.x, root.y, root.z];
        Ok(Self {
            scale,
            translation,
            height: scale[1] * HEIGHT + translation[1],
        })
    }
}

fn normalize_layer(
    dump: &RawLayer,
    inflate_offset: f64,
) -> Result<BTreeMap<String, NormalizedPart>> {
    let root = RootTransform::from_layer(dump)?;
    let mut out = BTreeMap::new();
    for part in &dump.parts {
        for child in &part.children {
            normalize_part(child, [0.0; 3], "", root, inflate_offset, &mut out)?;
        }
    }
    Ok(out)
}

fn normalize_part(
    part: &RawPart,
    raw_parent: [f64; 3],
    prefix: &str,
    root: RootTransform,
    inflate_offset: f64,
    out: &mut BTreeMap<String, NormalizedPart>,
) -> Result<()> {
    if [part.x_scale, part.y_scale, part.z_scale] != [1.0; 3] {
        return Err(Error::message(format!(
            "non-root scale is not supported by the normalizer: {}",
            part.name
        )));
    }
    let raw = [
        raw_parent[0] + part.x,
        raw_parent[1] + part.y,
        raw_parent[2] + part.z,
    ];
    let pivot = [
        root.scale[0] * raw[0] + root.translation[0],
        root.scale[1] * raw[1] + root.translation[1],
        root.scale[2] * raw[2] + root.translation[2],
    ];
    let pivot = [pivot[0], root.height - pivot[1], pivot[2]];
    let path = if prefix.is_empty() {
        part.name.clone()
    } else {
        format!("{prefix}/{}", part.name)
    };

    let mut boxes = Vec::with_capacity(part.boxes.len());
    for raw_box in &part.boxes {
        if raw_box.u_scale != 1.0 || raw_box.v_scale != 1.0 {
            return Err(Error::message(format!(
                "UV scale is not supported on part {path}"
            )));
        }
        if root.scale != [1.0; 3] {
            return Err(Error::message(format!(
                "root scale on part {path} requires independent UV dimensions before it can be audited"
            )));
        }
        let grow = uniform_grow(&raw_box.grow, &path)?;
        let raw_x = raw[0] + raw_box.origin[0];
        let raw_y = raw[1] + raw_box.origin[1];
        let raw_z = raw[2] + raw_box.origin[2];
        let from = [
            root.scale[0] * raw_x + root.translation[0],
            root.height - (root.scale[1] * (raw_y + raw_box.dimensions[1]) + root.translation[1]),
            root.scale[2] * raw_z + root.translation[2],
        ];
        let to = [
            root.scale[0] * (raw_x + raw_box.dimensions[0]) + root.translation[0],
            root.height - (root.scale[1] * raw_y + root.translation[1]),
            root.scale[2] * (raw_z + raw_box.dimensions[2]) + root.translation[2],
        ];
        boxes.push(NormalizedBox {
            from,
            to,
            uv: [raw_box.u, raw_box.v],
            inflate: grow + inflate_offset,
            mirror: raw_box.mirror,
        });
    }

    let previous = out.insert(
        path.clone(),
        NormalizedPart {
            pivot,
            rotation: [
                radians_to_degrees(-part.x_rot),
                radians_to_degrees(part.y_rot),
                radians_to_degrees(-part.z_rot),
            ],
            boxes,
        },
    );
    if previous.is_some() {
        return Err(Error::message(format!("duplicate part path: {path}")));
    }

    for child in &part.children {
        normalize_part(child, raw, &path, root, inflate_offset, out)?;
    }
    Ok(())
}

fn uniform_grow(grow: &[f64; 3], path: &str) -> Result<f64> {
    let min = grow.iter().copied().fold(f64::INFINITY, f64::min);
    let max = grow.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    if (max - min).abs() > 1e-9 {
        return Err(Error::message(format!(
            "non-uniform cube grow on part {path}: {grow:?}"
        )));
    }
    Ok(max)
}

fn radians_to_degrees(value: f64) -> f64 {
    let degrees = value.to_degrees();
    if degrees.abs() < 1e-9 { 0.0 } else { degrees }
}

#[derive(Debug)]
struct TargetPart {
    pivot: [f64; 3],
    rotation: [f64; 3],
    scale: [f64; 3],
    boxes: Vec<TargetBox>,
}

#[derive(Debug, Clone)]
struct TargetBox {
    texture: usize,
    from: [f64; 3],
    to: [f64; 3],
    uv: [f64; 2],
    inflate: f64,
    mirror: bool,
}

fn flatten_target(parts: &[ModelPart], prefix: &str, out: &mut BTreeMap<String, TargetPart>) {
    for part in parts {
        let path = if prefix.is_empty() {
            part.name.clone()
        } else {
            format!("{prefix}/{}", part.name)
        };
        out.insert(
            path.clone(),
            TargetPart {
                pivot: part.pivot.map(f64::from),
                rotation: part.rotation.map(f64::from),
                scale: part.scale.map(f64::from),
                boxes: part
                    .boxes
                    .iter()
                    .map(|model_box| TargetBox {
                        texture: model_box.texture,
                        from: model_box.from.map(f64::from),
                        to: model_box.to.map(f64::from),
                        uv: model_box.uv.map(f64::from),
                        inflate: f64::from(model_box.inflate),
                        mirror: model_box.mirror,
                    })
                    .collect(),
            },
        );
        flatten_target(&part.children, &path, out);
    }
}

struct ExpectedLayer {
    layer: &'static str,
    texture: usize,
    inflate_offset: f64,
}

struct AuditSpec {
    family: &'static str,
    layers: &'static [ExpectedLayer],
    ignored_parts: &'static [&'static str],
}

const AUDIT_SPECS: &[AuditSpec] = &[
    spec("humanoid_adult", &[layer("ZOMBIE", 0)]),
    spec("zombie_adult", &[layer("ZOMBIE", 0)]),
    spec("zombie_baby", &[layer("ZOMBIE_BABY", 0)]),
    spec("husk_adult", &[layer("HUSK", 0)]),
    spec("husk_baby", &[layer("HUSK_BABY", 0)]),
    spec(
        "drowned_adult",
        &[layer("DROWNED", 0), layer("DROWNED_OUTER_LAYER", 1)],
    ),
    spec(
        "drowned_baby",
        &[
            layer("DROWNED_BABY", 0),
            layer("DROWNED_BABY_OUTER_LAYER", 1),
        ],
    ),
    spec("skeleton_adult", &[layer("SKELETON", 0)]),
    spec(
        "stray_adult",
        &[layer("STRAY", 0), layer("STRAY_OUTER_LAYER", 1)],
    ),
    spec(
        "bogged_adult",
        &[layer("BOGGED", 0), layer("BOGGED_OUTER_LAYER", 1)],
    ),
    spec("parched_adult", &[layer("PARCHED", 0)]),
    spec("wither_skeleton_adult", &[layer("WITHER_SKELETON", 0)]),
    spec(
        "villager_adult",
        &[
            layer("VILLAGER", 0),
            layer_with_offset("VILLAGER", 1, 0.01),
            layer_with_offset("VILLAGER_NO_HAT", 2, 0.01),
            layer_with_offset("VILLAGER_NO_HAT", 3, 0.01),
        ],
    ),
    spec(
        "villager_baby",
        &[
            layer("VILLAGER_BABY", 0),
            layer_with_offset("VILLAGER_BABY", 1, 0.01),
        ],
    ),
    spec("wandering_trader_adult", &[layer("WANDERING_TRADER", 0)]),
    spec(
        "zombie_villager_adult",
        &[
            layer("ZOMBIE_VILLAGER", 0),
            layer_with_offset("ZOMBIE_VILLAGER", 1, 0.01),
            layer_with_offset("ZOMBIE_VILLAGER_NO_HAT", 2, 0.01),
            layer_with_offset("ZOMBIE_VILLAGER_NO_HAT", 3, 0.01),
        ],
    ),
    spec(
        "zombie_villager_baby",
        &[
            layer("ZOMBIE_VILLAGER_BABY", 0),
            layer_with_offset("ZOMBIE_VILLAGER_BABY", 1, 0.01),
        ],
    ),
    AuditSpec {
        family: "illager_adult",
        layers: &[layer("PILLAGER", 0)],
        ignored_parts: &["head/hat", "right_arm", "left_arm"],
    },
    spec("witch_adult", &[layer("WITCH", 0)]),
    spec("piglin_adult", &[layer("PIGLIN", 0)]),
    spec("piglin_baby", &[layer("PIGLIN_BABY", 0)]),
    spec("piglin_brute_adult", &[layer("PIGLIN_BRUTE", 0)]),
    spec("zombified_piglin_adult", &[layer("ZOMBIFIED_PIGLIN", 0)]),
    spec(
        "zombified_piglin_baby",
        &[layer("ZOMBIFIED_PIGLIN_BABY", 0)],
    ),
    spec("mannequin_wide", &[layer("PLAYER", 0)]),
    spec("mannequin_slim", &[layer("PLAYER_SLIM", 0)]),
    spec("cow_adult", &[layer("COW", 0)]),
    spec("cow_baby", &[layer("COW_BABY", 0)]),
    spec("cold_cow_adult", &[layer("COLD_COW", 0)]),
    spec("cold_cow_baby", &[layer("COLD_COW_BABY", 0)]),
    spec("warm_cow_adult", &[layer("WARM_COW", 0)]),
    spec("warm_cow_baby", &[layer("WARM_COW_BABY", 0)]),
    spec("pig_adult", &[layer("PIG", 0)]),
    spec("pig_baby", &[layer("PIG_BABY", 0)]),
    spec("cold_pig_adult", &[layer("COLD_PIG", 0)]),
    spec("chicken_adult", &[layer("CHICKEN", 0)]),
    spec("chicken_baby", &[layer("CHICKEN_BABY", 0)]),
    spec("cold_chicken_adult", &[layer("COLD_CHICKEN", 0)]),
    spec("sheep_adult", &[layer("SHEEP", 0)]),
    spec("sheep_adult_sheared", &[layer("SHEEP", 0)]),
    spec(
        "sheep_adult_wool",
        &[layer("SHEEP", 0), layer("SHEEP_WOOL", 1)],
    ),
    spec("sheep_baby", &[layer("SHEEP_BABY", 0)]),
    spec(
        "sheep_baby_wool",
        &[layer("SHEEP_BABY", 0), layer("SHEEP_BABY_WOOL", 1)],
    ),
    spec("horse_adult", &[layer("HORSE", 0)]),
    spec("horse_baby", &[layer("HORSE_BABY", 0)]),
    spec("creeper", &[layer("CREEPER", 0)]),
    spec(
        "creeper_charged",
        &[layer("CREEPER", 0), layer("CREEPER_ARMOR", 1)],
    ),
    spec(
        "spider",
        &[layer("SPIDER", 0), layer_with_offset("SPIDER", 1, 0.01)],
    ),
    spec(
        "cave_spider",
        &[
            layer("CAVE_SPIDER", 0),
            layer_with_offset("CAVE_SPIDER", 1, 0.01),
        ],
    ),
    spec(
        "enderman",
        &[layer("ENDERMAN", 0), layer_with_offset("ENDERMAN", 1, 0.01)],
    ),
];

const fn spec(family: &'static str, layers: &'static [ExpectedLayer]) -> AuditSpec {
    AuditSpec {
        family,
        layers,
        ignored_parts: &[],
    }
}

const fn layer(name: &'static str, texture: usize) -> ExpectedLayer {
    ExpectedLayer {
        layer: name,
        texture,
        inflate_offset: 0.0,
    }
}

const fn layer_with_offset(
    name: &'static str,
    texture: usize,
    inflate_offset: f64,
) -> ExpectedLayer {
    ExpectedLayer {
        layer: name,
        texture,
        inflate_offset,
    }
}

pub fn audit(jar: &str, libraries: Option<&str>, only_family: Option<&str>) -> Result<()> {
    let catalog = EntityCatalog::builtin().map_err(|error| Error::message(error.to_string()))?;
    let mut cache: HashMap<&str, RawLayer> = HashMap::new();
    let mut failures = 0usize;
    let mut audited = 0usize;

    for spec in AUDIT_SPECS {
        if only_family.is_some_and(|filter| filter != spec.family) {
            continue;
        }
        let Some(family) = catalog.families().find(|family| family.id == spec.family) else {
            println!("{}: missing family", spec.family);
            failures += 1;
            continue;
        };
        audited += 1;
        let report = audit_family(family, spec, jar, libraries, &mut cache);
        match report {
            Ok(mismatches) if mismatches.is_empty() => {
                println!("{}: ok", spec.family);
            }
            Ok(mismatches) => {
                println!("{}: {} mismatch(es)", spec.family, mismatches.len());
                for mismatch in mismatches {
                    println!("  {mismatch}");
                }
                failures += 1;
            }
            Err(error) => {
                println!("{}: {}", spec.family, error);
                failures += 1;
            }
        }
    }

    if audited == 0 {
        return Err(Error::message(format!(
            "no audit family matched {}",
            only_family.unwrap_or("<all>")
        )));
    }
    if failures > 0 {
        return Err(Error::message(format!(
            "entity model audit failed for {failures} family/families"
        )));
    }
    println!("audited {audited} families");
    Ok(())
}

fn audit_family(
    family: &ModelFamily,
    spec: &AuditSpec,
    jar: &str,
    libraries: Option<&str>,
    cache: &mut HashMap<&str, RawLayer>,
) -> Result<Vec<String>> {
    let mut mismatches = Vec::new();
    if family.translation != [0.0; 3] {
        mismatches
            .push("nonzero family translation is not represented by the layer audit".to_string());
    }
    let mut target = BTreeMap::new();
    flatten_target(&family.parts, "", &mut target);
    for (path, part) in &target {
        if part.scale != [1.0; 3] {
            mismatches.push(format!(
                "{path}: target part scale requires final transformed vertex audit"
            ));
        }
    }
    let mut expected_slots = BTreeSet::new();

    for expected in spec.layers {
        let dump = if let Some(dump) = cache.get(expected.layer) {
            dump
        } else {
            let json = dump_layer_json(jar, expected.layer, libraries)?;
            let parsed: RawLayer = serde_json::from_str(&json).map_err(|error| {
                Error::message(format!("invalid dump for {}: {error}", expected.layer))
            })?;
            cache.insert(expected.layer, parsed);
            cache.get(expected.layer).expect("inserted")
        };

        let texture_size = family
            .texture_sizes
            .get(&expected.texture)
            .unwrap_or(&family.texture_size);
        if dump.texture_width != texture_size[0] || dump.texture_height != texture_size[1] {
            mismatches.push(format!(
                "texture size {}x{} != {}x{}",
                dump.texture_width, dump.texture_height, texture_size[0], texture_size[1]
            ));
        }

        let normalized = normalize_layer(dump, expected.inflate_offset)?;
        for (path, expected_part) in normalized {
            expected_slots.insert((path.clone(), expected.texture));
            if is_ignored(&path, spec.ignored_parts) {
                continue;
            }
            let Some(target_part) = target.get(&path) else {
                mismatches.push(format!("{path}: missing part"));
                continue;
            };
            // An unrotated overlay can share absolute box coordinates despite
            // differing pivots. Once rotated, that equivalence no longer holds.
            if (expected.texture == 0
                || !close3(expected_part.rotation, [0.0; 3])
                || !close3(target_part.rotation, [0.0; 3]))
                && !close3(expected_part.pivot, target_part.pivot)
            {
                mismatches.push(format!(
                    "{path}: pivot {:?} != {:?}",
                    expected_part.pivot, target_part.pivot
                ));
            }
            if !close3(expected_part.rotation, target_part.rotation) {
                mismatches.push(format!(
                    "{path}: rotation {:?} != {:?}",
                    expected_part.rotation, target_part.rotation
                ));
            }

            let actual = target_part
                .boxes
                .iter()
                .filter(|box_| box_.texture == expected.texture)
                .cloned()
                .collect::<Vec<_>>();
            let wanted = &expected_part.boxes;
            if actual.len() != wanted.len() {
                mismatches.push(format!(
                    "{path}: texture slot {} has {} boxes, expected {}",
                    expected.texture,
                    actual.len(),
                    wanted.len()
                ));
                continue;
            }
            if !boxes_match(&actual, wanted) {
                mismatches.push(format!(
                    "{path}: texture slot {} boxes have no one-to-one match within tolerance",
                    expected.texture
                ));
            }
        }
    }

    mismatches.extend(target_coverage(
        &target,
        &expected_slots,
        spec.ignored_parts,
    ));
    Ok(mismatches)
}

fn target_coverage(
    target: &BTreeMap<String, TargetPart>,
    expected: &BTreeSet<(String, usize)>,
    ignored: &[&str],
) -> Vec<String> {
    let mut mismatches = Vec::new();
    for (path, part) in target {
        if is_ignored(path, ignored) {
            continue;
        }
        if !expected.iter().any(|(wanted, _)| wanted == path) {
            mismatches.push(format!("{path}: unexpected part"));
        }
        for slot in part
            .boxes
            .iter()
            .map(|box_| box_.texture)
            .collect::<BTreeSet<_>>()
        {
            if !expected.contains(&(path.clone(), slot)) {
                mismatches.push(format!("{path}: unexpected texture slot {slot}"));
            }
        }
    }
    mismatches
}

fn is_ignored(path: &str, ignored: &[&str]) -> bool {
    ignored
        .iter()
        .any(|ignored| path == *ignored || path.starts_with(&format!("{ignored}/")))
}

fn close3(a: [f64; 3], b: [f64; 3]) -> bool {
    (0..3).all(|axis| (a[axis] - b[axis]).abs() <= EPSILON)
}

#[cfg(test)]
#[path = "model_audit_tests.rs"]
mod regression_tests;

#[cfg(test)]
#[path = "model_audit_coordinate_tests.rs"]
mod coordinate_tests;
