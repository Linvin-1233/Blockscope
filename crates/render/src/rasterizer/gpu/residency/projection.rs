use std::collections::HashMap;

const QUEUE_BYTES: u64 = 4 * (1 + 65536);
// One pixel, depth and four unquantized color channels. Fits at least
// one 128-row band at 4K. Keep in sync with CLIP_WORDS in drag_replay.
const CLIP_BYTES: u64 = 4 * (1 + 6 * 524288);
const DISPATCH_BYTES: u64 = 3 * 4;

// Keep in sync with drag_strips.wgsl. The final two pages allow a bounded
// lookahead at the very last column, including when its last page is empty.
pub(super) fn strip_bytes(x: u32, z: u32) -> u64 {
    (4096 * u64::from((x + z).div_ceil(8)) + 2) * 40 * 4
}

// A failure flag and 256² counters followed by 96 (coverage, leaf)
// records per tile. The frame only clears the counters, never the records.
const TILE_COUNTERS: u64 = 4 * (1 + 256 * 256);
pub(super) const TILE_BYTES: u64 = TILE_COUNTERS + 8 * 96 * 256 * 256;
pub(super) const TILED_OVERHEAD: u64 = TILE_BYTES + CLIP_BYTES + DISPATCH_BYTES;

impl super::NavigationPipeline {
    pub(super) fn replay_bytes(&self) -> u64 {
        match self {
            Self::Compute(_, Some(shaders)) => {
                u64::from(shaders.ordered.is_some()) * shaders.queue_bytes
                    + u64::from(shaders.size.is_some()) * DISPATCH_BYTES
                    + u64::from(shaders.split.is_some()) * super::surface::BYTES
            }
            _ => 0,
        }
    }
}

// Two source offsets, an optional depth table, five entry masks and three sets of 32
// projected bins. All shader addresses are relative to Grid.words, not its header.
const STRIDE: usize = 104;
const MASK_WORDS: usize = 85;
const FACE_WORDS: usize = 19;
const MODEL_WORDS: usize = 19;
// Up to eight 32-face groups, irrespective of a shell tag or projection address.
pub(super) const GROUP_MASK: u32 = 15;

// Keep the original masks intact for adapters without compute and for grids
// that only fit without the optional table. Build once per palette, not per cell.
pub(in super::super) fn append(data: &mut Vec<u32>, models: &[u32], limit: usize) {
    let header = data[7] as usize + 9;
    // The bin expansion only covers short rays. Oversized translucent
    // faces require the original sort even when the scene is also stacked.
    if data[header + 64] & 2 != 0 || data[4..7].iter().sum::<u32>() > 1024 {
        return;
    }
    let sheets = match super::Layers::select(data, header, false, false) {
        super::Layers::Dense => false,
        super::Layers::Stacked => true,
        _ => return,
    };
    let mut layouts = HashMap::<Box<[u32]>, u32>::new();
    let mut key = Vec::new();
    let mut assignments = Vec::new();
    let mut cutouts = 0;
    let mut sources = Vec::new();
    let base = data.len() - 8;
    let capacity = ((limit - data.len()) / STRIDE).min(65535);
    for &id in models.iter().filter(|&&id| id != 0) {
        let model = 8 + data[7] as usize + id as usize;
        let count = (data[model] & GROUP_MASK) as usize;
        if sheets && !sheet_model(&data[model..], count) {
            return;
        }
        if count == 0 {
            assignments.push((model, 0));
            continue;
        }
        let masks = model + MODEL_WORDS;
        let faces = masks + count * MASK_WORDS;
        // A material, tint, UV or light change does not change ray coverage.
        // Include all static culling masks, including the overhang entry.
        key.clear();
        key.push(count as u32);
        let groups = data[masks..faces].as_chunks::<MASK_WORDS>().0;
        for (i, group) in groups.iter().enumerate() {
            key.extend_from_slice(&group[..13]);
            let start = faces + i * 32 * FACE_WORDS;
            let len = group[11].count_ones() as usize * FACE_WORDS;
            for face in data[start..start + len].as_chunks::<FACE_WORDS>().0 {
                key.extend_from_slice(&face[..12]);
                if !sheets && (face[16] >> 16) & 3 == 1 {
                    // A tinted alpha changes the coverage threshold. Keep
                    // that material on the general sampling path.
                    cutouts = if face[15] >> 24 == 255 {
                        cutouts.max((face[16] & 65535) + 1)
                    } else {
                        u32::MAX
                    };
                }
            }
        }
        let offset = if let Some(&offset) = layouts.get(key.as_slice()) {
            offset
        } else {
            if sources.len() + count > capacity {
                return;
            }
            let offset = (base + sources.len() * STRIDE) as u32;
            layouts.insert(key.clone().into_boxed_slice(), offset);
            for i in 0..count {
                sources.push([
                    (masks + i * MASK_WORDS - 8) as u32,
                    (faces + i * 32 * FACE_WORDS - 8) as u32,
                ]);
            }
            offset
        };
        assignments.push((model, offset));
    }
    if sources.is_empty() {
        return;
    }
    // Only now replace the shell tag with a raw projection address. A
    // zero-group fluid must read as zero in the sheet shader. The original
    // masks and group count remain usable if the device declines the suffix.
    for (model, offset) in assignments {
        data[model] = (data[model] & GROUP_MASK) | (offset << 4);
    }
    data[header + 45] = cutouts;
    data[header + 59] = base as u32;
    data[header + 60] = sources.len() as u32;
    for source in sources {
        data.extend(source);
        data.resize(data.len() + STRIDE - 2, 0);
    }
}

#[test]
fn shell_and_water_tags_change_only_when_the_projection_fits() {
    let header = 8 + 27;
    let water = header + 65;
    let shell = water + MODEL_WORDS;
    let masks = shell + MODEL_WORDS;
    let face = masks + MASK_WORDS;
    let mut data = vec![0; face + FACE_WORDS];
    data[4..7].fill(3);
    data[7] = header as u32 - 9;
    data[header + 64] = 5; // Replay and stacked.
    data[water] = 1 << 31;
    for style in data[water + 1..shell].as_chunks_mut::<3>().0 {
        style[0] = u32::MAX;
        style[1] = 2 << 16;
    }
    data[shell] = (1 << 31) | 1;
    data[masks + 11] = 1;
    data[face + 15] = u32::MAX;
    data[face + 16] = 2 << 16;
    let models = [66, 66 + MODEL_WORDS as u32];
    let base = data.len() - 8;
    let limit = data.len() + STRIDE;
    for (flags, width, budget) in [(7, 3, limit), (5, 1019, limit), (5, 3, limit - 1)] {
        let mut fallback = data.clone();
        fallback[header + 64] = flags;
        fallback[4] = width;
        let original = fallback.clone();
        append(&mut fallback, &models, budget);
        assert_eq!(fallback, original);
    }
    append(&mut data, &models, limit);
    assert_eq!(data[water], 0);
    assert_eq!(data[shell], ((base as u32) << 4) | 1);
    assert_eq!(data[base + 8], (masks - 8) as u32);
}

// One mask per cell, no overhangs, and no opaque cut through a transparent
// model. Pure fluids use their six face styles instead of a quad list.
// Keep vertex alpha at one so the atlas lower bound applies to shaded hits.
fn sheet_model(model: &[u32], groups: usize) -> bool {
    if groups == 0 {
        return model[1..MODEL_WORDS]
            .as_chunks::<3>()
            .0
            .iter()
            .all(|face| face[0] >> 24 == 255 && face[1] >> 16 == 2);
    }
    if groups != 1 || model[MODEL_WORDS + 12] != 0 {
        return false;
    }
    let count = model[MODEL_WORDS + 11].count_ones() as usize;
    let faces = &model[MODEL_WORDS + MASK_WORDS..][..count * FACE_WORDS];
    let layer = (faces[16] >> 16) & 3;
    matches!(layer, 0 | 2)
        && faces
            .as_chunks::<FACE_WORDS>()
            .0
            .iter()
            .all(|q| q[15] >> 24 == 255 && (q[16] >> 16) & 3 == layer)
}

pub(super) fn hidden_faces(cells: &[u32], i: usize, id: u32, x: usize, xy: usize) -> u32 {
    let mut mask = 0;
    for (face, j) in [i - x, i + x, i - xy, i + xy, i - 1, i + 1]
        .into_iter()
        .enumerate()
    {
        let other = cells[j];
        if other >> 31 != 0 || other & 0x1ffffff == id {
            mask |= 1 << face;
        }
    }
    mask
}

// In a non-waterlogged grid a model never needs the six liquid visibility
// bits. Cache its neighbour culling tests there. The low 24 address bits
// and the AO bit stay intact, so the calculation is independent of scan order.
pub(super) fn cache_culling(data: &mut [u32], header: usize) {
    let x = data[4] as usize;
    let xy = x * data[5] as usize;
    let (cells, models) = data.split_at_mut(header);
    for i in 8..cells.len() {
        let word = cells[i];
        let id = (word & 0xffffff) as usize;
        if word & 0x1000000 != 0 || id == 0 || models[id - 1] & GROUP_MASK == 0 {
            continue;
        }
        // Every model has a one-cell halo. Only pure water can have a link.
        cells[i] |= hidden_faces(cells, i, id as u32, x, xy) << 25;
    }
}

#[derive(Clone, Default)]
pub(in super::super::super) struct Shaders {
    pub(super) split: Option<super::surface::Split>,
    queue_bytes: u64,
    tiled: bool,
    span_groups: u32,
    project: Option<wgpu::ComputePipeline>,
    pub(super) ordered: Option<wgpu::ComputePipeline>,
    size: Option<wgpu::ComputePipeline>,
}

pub(super) fn compile(
    context: &super::backend::GpuContext,
    mode: super::Layers,
    cache: Option<&wgpu::PipelineCache>,
) -> Shaders {
    if mode == super::Layers::SplitSolids {
        return Shaders::default();
    }
    let device = &context.device;
    let [x, y] = super::group(mode);
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("navigation projection"),
        source: wgpu::ShaderSource::Wgsl(
            concat!(
                include_str!("../shaders/drag_strips.wgsl"),
                "\n",
                include_str!("../shaders/drag_projection.wgsl")
            )
            .into(),
        ),
    });
    let pipeline = |entry| {
        device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some(entry),
            layout: None,
            module: &module,
            entry_point: Some(entry),
            compilation_options: wgpu::PipelineCompilationOptions {
                constants: &[
                    ("REPLAY_LANES", f64::from(x * y)),
                    ("SHEET_KEYS", f64::from(mode.sheets())),
                    ("AFFINE_SHEETS", f64::from(mode.affine())),
                    ("SPAN_FIELD", f64::from(mode == super::Layers::SpanField)),
                ],
                ..Default::default()
            },
            cache,
        })
    };
    let indirect = context
        .adapter
        .get_downlevel_capabilities()
        .flags
        .contains(wgpu::DownlevelFlags::INDIRECT_EXECUTION);
    let tiled = mode.tiled();
    let project = if tiled {
        let bins = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("navigation cluster tiles"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/drag_bins.wgsl").into()),
        });
        Some(
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("bin cluster leaves"),
                layout: None,
                module: &bins,
                entry_point: Some("bin_leaves"),
                compilation_options: Default::default(),
                cache,
            }),
        )
    } else {
        mode.projected().then(|| pipeline("project_groups"))
    };
    Shaders {
        split: None,
        span_groups: if mode == super::Layers::SpanField {
            512 / 32
        } else {
            0
        },
        queue_bytes: if mode.clips() {
            CLIP_BYTES
        } else {
            QUEUE_BYTES
        },
        tiled,
        project,
        size: (indirect && mode.replays()).then(|| pipeline("size_replay")),
        ordered: None,
    }
}

struct Indirect {
    pipeline: wgpu::ComputePipeline,
    inputs: wgpu::BindGroup,
    args: wgpu::Buffer,
}

pub(super) struct Pass {
    projection: Option<(wgpu::ComputePipeline, wgpu::BindGroup)>,
    tiled: Option<wgpu::Buffer>,
    pub(super) jobs: Option<wgpu::Buffer>,
    pub(super) surfaces: Option<wgpu::Buffer>,
    indirect: Option<Indirect>,
    groups: u32,
    strips: bool,
}

impl Pass {
    pub(super) fn new(
        device: &wgpu::Device,
        pipeline: &super::NavigationPipeline,
        cells: &wgpu::Buffer,
        camera: &wgpu::Buffer,
        groups: u32,
    ) -> Option<Self> {
        let super::NavigationPipeline::Compute(_, Some(shaders)) = pipeline else {
            return None;
        };
        let projection = shaders.project.as_ref().map(|pipeline| {
            let inputs = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("navigation projection"),
                layout: &pipeline.get_bind_group_layout(0),
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: cells.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: camera.as_entire_binding(),
                    },
                ],
            });
            (pipeline.clone(), inputs)
        });
        let jobs = shaders.ordered.as_ref().map(|_| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("navigation replay pixels"),
                size: shaders.queue_bytes,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        });
        let indirect = shaders
            .size
            .as_ref()
            .zip(jobs.as_ref())
            .map(|(pipeline, jobs)| {
                let args = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("navigation replay dispatch"),
                    size: DISPATCH_BYTES,
                    usage: wgpu::BufferUsages::STORAGE
                        | wgpu::BufferUsages::INDIRECT
                        | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                let inputs = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("navigation replay count"),
                    layout: &pipeline.get_bind_group_layout(0),
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: jobs.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 3,
                            resource: args.as_entire_binding(),
                        },
                    ],
                });
                Indirect {
                    pipeline: pipeline.clone(),
                    inputs,
                    args,
                }
            });
        Some(Self {
            surfaces: shaders.split.as_ref().map(|_| {
                device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("navigation surface band"),
                    size: super::surface::BYTES,
                    usage: wgpu::BufferUsages::STORAGE,
                    mapped_at_creation: false,
                })
            }),
            projection,
            tiled: shaders.tiled.then(|| cells.clone()),
            jobs,
            indirect,
            groups: groups + shaders.span_groups,
            strips: shaders.span_groups != 0,
        })
    }

    pub(super) fn bytes(&self) -> u64 {
        self.jobs.as_ref().map_or(0, wgpu::Buffer::size)
            + self.indirect.as_ref().map_or(0, |i| i.args.size())
            + self.surfaces.as_ref().map_or(0, wgpu::Buffer::size)
    }

    pub(super) fn size_replay(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        queue: &wgpu::Queue,
        full: [u32; 3],
    ) -> Option<&wgpu::Buffer> {
        let indirect = self.indirect.as_ref()?;
        // Seed the exact clipped dispatch for overflow. The GPU shrinks it
        // only if all exceptions fit. No readback or CPU wait between passes.
        queue.write_buffer(&indirect.args, 0, bytemuck::bytes_of(&full));
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(&indirect.pipeline);
        pass.set_bind_group(0, &indirect.inputs, &[]);
        pass.dispatch_workgroups(1, 1, 1);
        Some(&indirect.args)
    }

    pub(super) fn encode(&self, encoder: &mut wgpu::CommandEncoder, width: u32) {
        if let Some(jobs) = &self.jobs {
            encoder.clear_buffer(jobs, 0, Some(4));
        }
        if let Some(grid) = &self.tiled {
            encoder.clear_buffer(grid, grid.size() - TILE_BYTES, Some(TILE_COUNTERS));
        }
        if let Some((pipeline, inputs)) = &self.projection {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, inputs, &[]);
            if self.strips {
                // Row zero projects the palette. Each other row projects a
                // screen column; four banks of >=16 groups cover 510 ranks.
                pass.dispatch_workgroups(self.groups, width + 1, 4);
            } else {
                pass.dispatch_workgroups(self.groups, 1, 1);
            }
        }
    }
}
