//! Measurement-only record compressibility.
//!
//! Run with a fixture and a client jar:
//!
//! ```text
//! BLOCKSCOPE_COMPRESS_LITEMATIC=fixtures/private/000001.litematic \
//! BLOCKSCOPE_COMPRESS_JAR=fixtures/private/texture/26.2-Fabric.jar \
//! cargo test --release -p blockscope-render --features gpu --lib record_compress_probe -- \
//!     --ignored --nocapture --test-threads=1
//! ```
//!
//! The question is how much of the 32-byte compact record and the 92-byte
//! fallback record is actually used. Every page is meshed and encoded exactly
//! as the residency session does, and each field is reduced to its observed
//! range and distinct-value count. The estimated size is the sum of
//! `ceil(log2(distinct))` per field, which ignores cross-field correlation and
//! is therefore optimistic in one direction and pessimistic in the other: it
//! cannot see that fields are jointly predictable, and it cannot see that a
//! field constant per page costs nothing per record. Fields that are constant
//! per page are reported separately rather than folded into the estimate.

use super::{instance, residency_encode};
use crate::{Camera, RenderOptions};
use blockscope_core::{DecodeLimits, LitematicFile, LitematicLimits};
use blockscope_material::{AssetSource, MaterialSet};
use blockscope_mesh::{MeshBuildOptions, MeshLimits, PageMesher};
use std::collections::HashSet;

const DISTINCT_CAP: usize = 1 << 20;

struct IntStats {
    min: i64,
    max: i64,
    seen: Vec<bool>,
    count: u64,
}

impl IntStats {
    fn new() -> Self {
        Self {
            min: i64::MAX,
            max: i64::MIN,
            seen: vec![false; 1 << 16],
            count: 0,
        }
    }

    fn add(&mut self, value: i64) {
        self.min = self.min.min(value);
        self.max = self.max.max(value);
        self.seen[value as i16 as u16 as usize] = true;
        self.count += 1;
    }

    fn distinct(&self) -> u64 {
        self.seen.iter().filter(|seen| **seen).count() as u64
    }

    fn bits(&self) -> u32 {
        match self.distinct() {
            0 | 1 => 0,
            distinct => 64 - (distinct - 1).leading_zeros(),
        }
    }
}

struct FloatStats {
    min: f64,
    max: f64,
    distinct: HashSet<u32>,
    capped: bool,
    on_grid: u64,
    count: u64,
}

impl FloatStats {
    fn new() -> Self {
        Self {
            min: f64::INFINITY,
            max: f64::NEG_INFINITY,
            distinct: HashSet::new(),
            capped: false,
            on_grid: 0,
            count: 0,
        }
    }

    fn add(&mut self, value: f32, check_grid: bool) {
        let value64 = f64::from(value);
        self.min = self.min.min(value64);
        self.max = self.max.max(value64);
        if check_grid && (value64 * 16.0 - (value64 * 16.0).round()).abs() < 1e-4 {
            self.on_grid += 1;
        }
        if !self.capped {
            self.distinct.insert(value.to_bits());
            if self.distinct.len() >= DISTINCT_CAP {
                self.capped = true;
            }
        }
        self.count += 1;
    }

    fn distinct(&self) -> u64 {
        self.distinct.len() as u64
    }

    fn bits(&self) -> u32 {
        if self.capped {
            return 32;
        }
        match self.distinct() {
            0 | 1 => 0,
            distinct => 64 - (distinct - 1).leading_zeros(),
        }
    }
}

struct Field {
    name: &'static str,
    bytes: u64,
    ints: Option<IntStats>,
    floats: Option<FloatStats>,
}

impl Field {
    fn int(name: &'static str, bytes: u64) -> Self {
        Self {
            name,
            bytes,
            ints: Some(IntStats::new()),
            floats: None,
        }
    }

    fn float(name: &'static str, bytes: u64) -> Self {
        Self {
            name,
            bytes,
            ints: None,
            floats: Some(FloatStats::new()),
        }
    }
}

fn report(kind: &str, fields: &[Field], records: u64, actual_bytes: u64) {
    let mut bits = 0u64;
    let mut accounted = 0u64;
    for field in fields {
        let (distinct, field_bits, extra) = match (&field.ints, &field.floats) {
            (Some(stats), _) => (stats.distinct(), stats.bits(), String::new()),
            (None, Some(stats)) => (
                stats.distinct(),
                stats.bits(),
                format!(
                    " on_grid={}/{} capped={}",
                    stats.on_grid, stats.count, stats.capped
                ),
            ),
            (None, None) => (0, 0, String::new()),
        };
        bits += u64::from(field_bits);
        accounted += field.bytes;
        let range = match (&field.ints, &field.floats) {
            (Some(stats), _) => format!("min={} max={}", stats.min, stats.max),
            (None, Some(stats)) => format!("min={:.4} max={:.4}", stats.min, stats.max),
            (None, None) => String::new(),
        };
        eprintln!(
            "compress {kind} field={:<16} bytes={:>2} {range} distinct={distinct} bits={field_bits}{extra}",
            field.name, field.bytes
        );
    }
    let estimated_bytes = bits.div_ceil(8);
    eprintln!(
        "compress {kind} total records={records} actual_bytes_per_record={:.1} field_bytes={accounted} estimated_bits={bits} estimated_bytes_per_record={estimated_bytes} ratio={:.2}",
        actual_bytes as f64 / records.max(1) as f64,
        actual_bytes as f64 / (estimated_bytes.max(1) as f64 * records.max(1) as f64),
    );
}

#[test]
#[ignore = "measurement only"]
fn record_compressibility() {
    let (Ok(litematic), Ok(jar)) = (
        std::env::var("BLOCKSCOPE_COMPRESS_LITEMATIC"),
        std::env::var("BLOCKSCOPE_COMPRESS_JAR"),
    ) else {
        eprintln!("set BLOCKSCOPE_COMPRESS_LITEMATIC and BLOCKSCOPE_COMPRESS_JAR");
        return;
    };
    let input = std::fs::read(&litematic).expect("fixture");
    let scene = LitematicFile::parse_bytes(
        &input,
        &DecodeLimits {
            max_input_bytes: 1 << 36,
            max_decompressed_bytes: 1 << 36,
            max_total_bytes: 1 << 36,
            ignore_block_entity_nbt: true,
            ..Default::default()
        },
        &LitematicLimits {
            max_volume_per_region: 1 << 36,
            max_total_volume: 1 << 36,
            max_regions: 4096,
            ..Default::default()
        },
    )
    .expect("parse")
    .into_scene()
    .expect("scene");
    let mut source = AssetSource::new();
    source.add_jar(std::path::Path::new(&jar)).expect("jar");
    let materials = MaterialSet::open(source).expect("materials");
    let snapshot = materials.snapshot(scene.regions.iter().flat_map(|r| r.palette.iter().cloned()));
    let mut mesher = PageMesher::new(
        &scene,
        &snapshot,
        &MeshLimits {
            max_pages: usize::MAX,
            max_quads: usize::MAX,
            max_vertices: usize::MAX,
        },
        MeshBuildOptions::default(),
    )
    .expect("mesher");

    let options = RenderOptions {
        width: 1280,
        height: 720,
        supersample: 1,
        sphere_fit: true,
        yaw: 45.0,
        elevation: 30.0,
        ..Default::default()
    };
    let camera = Camera::new(&scene.bounds, &options).expect("camera");
    let frame_origin = camera.frame_origin().expect("frame origin");

    let mut compact_fields = vec![
        Field::int("origin.x", 2),
        Field::int("origin.y", 2),
        Field::int("origin.z", 2),
        Field::int("origin.w", 2),
        Field::int("uv_rect.0", 2),
        Field::int("uv_rect.1", 2),
        Field::int("uv_rect.2", 2),
        Field::int("uv_rect.3", 2),
        Field::int("size.0", 2),
        Field::int("size.1", 2),
        Field::int("color.0", 1),
        Field::int("color.1", 1),
        Field::int("color.2", 1),
        Field::int("color.3", 1),
        Field::int("ao.0", 1),
        Field::int("ao.1", 1),
        Field::int("ao.2", 1),
        Field::int("ao.3", 1),
        Field::int("texture", 2),
        Field::int("packed", 2),
    ];
    let mut fallback_fields = vec![
        Field::float("positions.x0", 4),
        Field::float("positions.y0", 4),
        Field::float("positions.z0", 4),
        Field::float("positions.x1", 4),
        Field::float("positions.y1", 4),
        Field::float("positions.z1", 4),
        Field::float("positions.x2", 4),
        Field::float("positions.y2", 4),
        Field::float("positions.z2", 4),
        Field::float("positions.x3", 4),
        Field::float("positions.y3", 4),
        Field::float("positions.z3", 4),
        Field::int("uvs.u0", 2),
        Field::int("uvs.v0", 2),
        Field::int("uvs.u1", 2),
        Field::int("uvs.v1", 2),
        Field::int("uvs.u2", 2),
        Field::int("uvs.v2", 2),
        Field::int("uvs.u3", 2),
        Field::int("uvs.v3", 2),
        Field::float("page_offset.x", 4),
        Field::float("page_offset.y", 4),
        Field::float("page_offset.z", 4),
        Field::int("color.0", 1),
        Field::int("color.1", 1),
        Field::int("color.2", 1),
        Field::int("color.3", 1),
        Field::int("ao.0", 1),
        Field::int("ao.1", 1),
        Field::int("ao.2", 1),
        Field::int("ao.3", 1),
        Field::float("shade", 4),
        Field::int("texture", 2),
        Field::int("flags", 1),
        Field::int("pad", 1),
    ];

    let mut compact_records = 0u64;
    let mut fallback_records = 0u64;
    let mut compact_bytes = 0u64;
    let mut fallback_bytes = 0u64;
    let mut pages = 0u64;
    let mut page_offsets: HashSet<[u32; 3]> = HashSet::new();
    let mut shared_offset_records = 0u64;
    let mut shared_offset_verified = true;
    let mut grid_records = 0u64;
    let mut grid_verified = true;
    let mut compact_field_verified = true;

    let origins: Vec<[i32; 3]> = mesher.page_origins().collect();
    for origin in origins {
        let page = mesher.build_page(origin).expect("page");
        let records = residency_encode::encode_page(
            &page,
            &options,
            frame_origin,
            residency_encode::SLOT_QUADS,
        );
        let expected_offset = instance::page_offset(page.origin, frame_origin);
        for layer in [&records.opaque, &records.translucent] {
            for record in &layer.compact {
                compact_field_verified &= record.origin[3] == 0
                    && record.color[3] == 255
                    && i16::try_from(record.texture).is_ok()
                    && record.packed < 64;
                let mut fields = compact_fields.iter_mut();
                for value in record.origin {
                    fields
                        .next()
                        .unwrap()
                        .ints
                        .as_mut()
                        .unwrap()
                        .add(i64::from(value));
                }
                for value in record.uv_rect {
                    fields
                        .next()
                        .unwrap()
                        .ints
                        .as_mut()
                        .unwrap()
                        .add(i64::from(value));
                }
                for value in record.size {
                    fields
                        .next()
                        .unwrap()
                        .ints
                        .as_mut()
                        .unwrap()
                        .add(i64::from(value));
                }
                for value in record.color {
                    fields
                        .next()
                        .unwrap()
                        .ints
                        .as_mut()
                        .unwrap()
                        .add(i64::from(value));
                }
                for value in record.ao {
                    fields
                        .next()
                        .unwrap()
                        .ints
                        .as_mut()
                        .unwrap()
                        .add(i64::from(value));
                }
                fields
                    .next()
                    .unwrap()
                    .ints
                    .as_mut()
                    .unwrap()
                    .add(i64::from(record.texture));
                fields
                    .next()
                    .unwrap()
                    .ints
                    .as_mut()
                    .unwrap()
                    .add(i64::from(record.packed));
                compact_records += 1;
            }
            compact_bytes += layer.compact.len() as u64 * 32;
            let super::indexed::Fallback::Full(fallback) = &layer.fallback else {
                unreachable!("probe reads original records before RAM preparation")
            };
            for record in fallback {
                let mut fields = fallback_fields.iter_mut();
                for corner in record.positions {
                    for value in corner {
                        fields
                            .next()
                            .unwrap()
                            .floats
                            .as_mut()
                            .unwrap()
                            .add(value, true);
                    }
                }
                for corner in record.uvs {
                    for value in corner {
                        fields
                            .next()
                            .unwrap()
                            .ints
                            .as_mut()
                            .unwrap()
                            .add(i64::from(value));
                    }
                }
                for value in record.page_offset {
                    fields
                        .next()
                        .unwrap()
                        .floats
                        .as_mut()
                        .unwrap()
                        .add(value, false);
                }
                page_offsets.insert([
                    record.page_offset[0].to_bits(),
                    record.page_offset[1].to_bits(),
                    record.page_offset[2].to_bits(),
                ]);
                for value in record.color {
                    fields
                        .next()
                        .unwrap()
                        .ints
                        .as_mut()
                        .unwrap()
                        .add(i64::from(value));
                }
                for value in record.ao {
                    fields
                        .next()
                        .unwrap()
                        .ints
                        .as_mut()
                        .unwrap()
                        .add(i64::from(value));
                }
                fields
                    .next()
                    .unwrap()
                    .floats
                    .as_mut()
                    .unwrap()
                    .add(record.shade, false);
                fields
                    .next()
                    .unwrap()
                    .ints
                    .as_mut()
                    .unwrap()
                    .add(i64::from(record.texture));
                fields
                    .next()
                    .unwrap()
                    .ints
                    .as_mut()
                    .unwrap()
                    .add(i64::from(record.flags));
                fields
                    .next()
                    .unwrap()
                    .ints
                    .as_mut()
                    .unwrap()
                    .add(i64::from(record._pad));
                fallback_records += 1;
            }
            fallback_bytes += fallback.len() as u64 * 92;
            for record in fallback {
                shared_offset_records += 1;
                shared_offset_verified &= record.page_offset == expected_offset;
                let mut restored = *record;
                restored.page_offset = expected_offset;
                shared_offset_verified &=
                    bytemuck::bytes_of(&restored) == bytemuck::bytes_of(record);
                let mut grid = [0i16; 12];
                let mut on_grid = true;
                for (encoded, value) in grid.iter_mut().zip(record.positions.as_flattened()) {
                    let scaled = value * 16.0;
                    on_grid &= scaled.is_finite()
                        && scaled.fract() == 0.0
                        && scaled >= f32::from(i16::MIN)
                        && scaled <= f32::from(i16::MAX);
                    *encoded = scaled as i16;
                }
                if on_grid {
                    let restored = grid.map(|value| f32::from(value) / 16.0);
                    grid_verified &= restored
                        .iter()
                        .zip(record.positions.as_flattened())
                        .all(|(restored, original)| restored.to_bits() == original.to_bits());
                    grid_records += 1;
                }
            }
        }
        pages += 1;
    }

    eprintln!("compress scene pages={pages} frame_origin={frame_origin:?}");
    report("compact", &compact_fields, compact_records, compact_bytes);
    report(
        "fallback",
        &fallback_fields,
        fallback_records,
        fallback_bytes,
    );
    eprintln!(
        "compress page_offset distinct_values={} pages={pages} constant_per_page={}",
        page_offsets.len(),
        page_offsets.len() as u64 == pages
    );
    eprintln!(
        "compress totals compact_bytes={compact_bytes} fallback_bytes={fallback_bytes} total_bytes={} total_records={}",
        compact_bytes + fallback_bytes,
        compact_records + fallback_records
    );
    assert!(
        shared_offset_verified,
        "page-shared offset must round-trip every full record bit-exactly"
    );
    assert!(grid_verified, "grid positions must round-trip f32 bits");
    let shared_savings = shared_offset_records * 12;
    let grid_bytes =
        fallback_records * 92 - grid_records * 52 - (fallback_records - grid_records) * 80;
    eprintln!(
        "roundtrip shared_offset verified=true records={shared_offset_records} candidate_bytes=80 original_bytes={} candidate_bytes_total={} saved_bytes={shared_savings} coverage=1.0",
        fallback_records * 92,
        fallback_records * 80,
    );
    eprintln!(
        "roundtrip grid52 verified=true grid_records={grid_records} fallback_records={fallback_records} coverage={} grid_bytes_with_80_fallback={grid_bytes} saved_vs_original={} note=page_table_and_binding_not_charged",
        grid_records as f64 / fallback_records.max(1) as f64,
        fallback_records * 92 - grid_bytes,
    );
    eprintln!(
        "roundtrip compact20 field_constraints_verified={compact_field_verified} records={compact_records} note=synthetic_shader_verification_separate_not_real_record_layout_proof",
    );
}
