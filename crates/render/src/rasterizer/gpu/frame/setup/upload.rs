//! Encode resident geometry and upload the admitted regions.
use super::*;

/// Region key for a page origin. Pages are 16^3 blocks and regions are
/// `REGION_BLOCKS`, so the key is the page origin in region units.
pub(super) fn region_key(page_origin: [i32; 3]) -> [i32; 3] {
    [
        page_origin[0].div_euclid(REGION_BLOCKS[0]),
        page_origin[1].div_euclid(REGION_BLOCKS[1]),
        page_origin[2].div_euclid(REGION_BLOCKS[2]),
    ]
}

/// Block origin of a region.
pub(super) fn region_origin(key: [i32; 3]) -> [i32; 3] {
    [
        key[0] * REGION_BLOCKS[0],
        key[1] * REGION_BLOCKS[1],
        key[2] * REGION_BLOCKS[2],
    ]
}

/// Encode the mesh into compact region arenas and one fallback arena.
///
/// Pages are grouped by region key. Within a region every qualifying quad is
/// encoded as a 32-byte `CompactQuad` laid out as six contiguous face-group
/// ranges; non-qualifying quads go to the fallback arena as full `GpuQuad`
/// records.
pub(super) fn encode_arena(
    mesh: &Mesh,
    options: &RenderOptions,
    frame_origin: [i32; 3],
) -> EncodedArena {
    let mut pages_by_region: BTreeMap<[i32; 3], Vec<&blockscope_mesh::MeshPage>> = BTreeMap::new();
    for page in &mesh.pages {
        pages_by_region
            .entry(region_key(page.origin))
            .or_default()
            .push(page);
    }

    let mut regions = Vec::with_capacity(pages_by_region.len());
    let mut totals = RegionTotals::default();
    let mut fallback_groups: [Vec<instance::GpuQuad>; instance::FACE_GROUP_COUNT] =
        std::array::from_fn(|_| Vec::new());

    for (key, pages) in pages_by_region {
        let region_origin = region_origin(key);
        let mut groups: [Vec<compact::CompactQuad>; compact::COMPACT_FACE_GROUPS] =
            std::array::from_fn(|_| Vec::new());
        let mut min = [f64::INFINITY; 3];
        let mut max = [f64::NEG_INFINITY; 3];

        for page in pages {
            for quad in &page.quads {
                if quad.layer == RenderLayer::Translucent {
                    continue;
                }
                match quad.layer {
                    RenderLayer::Opaque => totals.opaque += 1,
                    RenderLayer::Cutout => totals.cutout += 1,
                    RenderLayer::Translucent => {}
                }
                if quad.texture != NO_TEXTURE {
                    totals.textured += 1;
                }
                totals.quads += 1;
                for position in page.quad_positions(quad) {
                    for axis in 0..3 {
                        let world = f64::from(page.origin[axis]) + f64::from(position[axis]);
                        min[axis] = min[axis].min(world);
                        max[axis] = max[axis].max(world);
                    }
                }
                match compact::qualify(page, quad, region_origin, options) {
                    Some(record) => {
                        groups[compact::face_group(record)].push(record);
                        totals.compact += 1;
                    }
                    None => {
                        let normal = page.quad_normal(quad);
                        fallback_groups[instance::face_group_from_normal(normal)].push(
                            instance::encode_quad(
                                quad,
                                page,
                                normal,
                                instance::page_offset(page.origin, frame_origin),
                                options,
                            ),
                        );
                        totals.fallback += 1;
                    }
                }
            }
        }

        let total: usize = groups.iter().map(Vec::len).sum();
        if total == 0 {
            continue;
        }

        let min_i = std::array::from_fn(|axis| min[axis].floor() as i64);
        let mut max_i = std::array::from_fn(|axis| max[axis].ceil() as i64);
        for axis in 0..3 {
            max_i[axis] = max_i[axis].max(min_i[axis].saturating_add(1));
        }

        let mut records = Vec::with_capacity(total);
        let mut compact_ranges = [(0u32, 0u32); compact::COMPACT_FACE_GROUPS];
        for (group, mut group_records) in groups.into_iter().enumerate() {
            let start = records.len() as u32;
            records.append(&mut group_records);
            compact_ranges[group] = (start, records.len() as u32 - start);
        }
        regions.push(EncodedRegion {
            origin: region_origin,
            bounds: Bounds {
                min: min_i,
                max_exclusive: max_i,
            },
            records,
            compact_ranges,
        });
    }

    totals.compact_bytes = regions
        .iter()
        .map(|region| region.records.len() * std::mem::size_of::<compact::CompactQuad>())
        .sum::<usize>() as u64;

    let mut fallback = Vec::new();
    let mut fallback_ranges = [(0u32, 0u32); instance::FACE_GROUP_COUNT];
    for (group, mut group_records) in fallback_groups.into_iter().enumerate() {
        let start = fallback.len() as u32;
        fallback.append(&mut group_records);
        fallback_ranges[group] = (start, fallback.len() as u32 - start);
    }
    totals.fallback_bytes = (fallback.len() * std::mem::size_of::<instance::GpuQuad>()) as u64;

    EncodedArena {
        regions,
        fallback,
        fallback_ranges,
        totals,
    }
}

/// Upload the encoded arenas. Region origins go into one uniform buffer so
/// the draw loop can address them with dynamic offsets. Each slot is padded
/// to the device's `min_uniform_buffer_offset_alignment`, which is 64 on
/// D3D12 and 256 on Vulkan; a 16-byte stride fails validation on the second
/// region.
pub(super) fn upload_arena(
    device: &wgpu::Device,
    context: &backend::GpuContext,
    arena: EncodedArena,
    frame_origin: [i32; 3],
) -> (Vec<ResidentRegion>, Option<FallbackBatch>, RegionUniforms) {
    let region_count = arena.regions.len();
    let mut origins: Vec<[f32; 4]> = Vec::with_capacity(region_count.max(1));
    let regions = arena
        .regions
        .into_iter()
        .map(|encoded| {
            origins.push([
                (encoded.origin[0] - frame_origin[0]) as f32,
                (encoded.origin[1] - frame_origin[1]) as f32,
                (encoded.origin[2] - frame_origin[2]) as f32,
                0.0,
            ]);
            let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("blockscope gpu region compact instances"),
                contents: bytemuck::cast_slice(&encoded.records),
                usage: wgpu::BufferUsages::VERTEX,
            });
            ResidentRegion {
                bounds: encoded.bounds,
                compact: buffer,
                compact_ranges: encoded.compact_ranges,
            }
        })
        .collect();

    let fallback = (!arena.fallback.is_empty()).then(|| {
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("blockscope gpu fallback instances"),
            contents: bytemuck::cast_slice(&arena.fallback),
            usage: wgpu::BufferUsages::VERTEX,
        });
        FallbackBatch {
            buffer,
            ranges: arena.fallback_ranges,
        }
    });

    // Bind at least one slot even when no region qualified, so the bind
    let region_uniforms =
        build_region_uniforms(device, context, &origins, "blockscope gpu region origins");
    (regions, fallback, region_uniforms)
}

/// Upload the block-state layout: one instance buffer per region with its
/// state runs, the shared state table, region origin uniforms, and the
/// fallback arena for quads no instance claimed.
pub(super) fn upload_state(
    device: &wgpu::Device,
    context: &backend::GpuContext,
    table: &state_table::StateTable,
    mut instances: Vec<state_table::EncodedInstances>,
    mesh: &Mesh,
    options: &RenderOptions,
    frame_origin: [i32; 3],
) -> Result<
    (
        Vec<StateRegion>,
        Option<FallbackBatch>,
        RegionUniforms,
        state_table::StateTableBuffers,
    ),
    GpuFailure,
> {
    // Region keys in the same order encode_instances grouped them: sorted
    // by key, as a BTreeMap would iterate.
    let mut keys: BTreeMap<[i32; 3], Vec<&blockscope_mesh::MeshPage>> = BTreeMap::new();
    for page in &mesh.pages {
        keys.entry(region_key(page.origin)).or_default().push(page);
    }
    if keys.len() != instances.len() {
        return Err(GpuFailure::Failed(RenderError::gpu(format!(
            "state layout: {} regions but {} instance groups",
            keys.len(),
            instances.len()
        ))));
    }

    // Region metadata is collected first and the vertex buffers are created
    // after `state_table::upload`, because that call rebases every record's
    // region-local side offset into the concatenated side buffer. Creating the
    // buffers inside the loop would upload the region-local offsets and make
    // every region after the first read the first region's mask and AO bytes.
    let mut pending: Vec<(Bounds, Vec<backend::StateRun>)> = Vec::with_capacity(instances.len());
    let mut origins: Vec<[f32; 4]> = Vec::with_capacity(instances.len().max(1));
    let mut fallback_records: Vec<instance::GpuQuad> = Vec::new();
    let mut fallback_ranges = [(0u32, 0u32); instance::FACE_GROUP_COUNT];
    let mut fallback_groups: [Vec<instance::GpuQuad>; instance::FACE_GROUP_COUNT] =
        std::array::from_fn(|_| Vec::new());

    for ((key, pages), encoded) in keys.into_iter().zip(instances.iter_mut()) {
        let origin = region_origin(key);
        origins.push([
            (origin[0] - frame_origin[0]) as f32,
            (origin[1] - frame_origin[1]) as f32,
            (origin[2] - frame_origin[2]) as f32,
            0.0,
        ]);
        // Bounds from the instance positions: every instance is a unit cube
        // at its block position, possibly with model quads extending past
        // the cell, so pad by one block on each side.
        let mut min = [f64::INFINITY; 3];
        let mut max = [f64::NEG_INFINITY; 3];
        for page in &pages {
            for instance in &page.instances {
                for axis in 0..3 {
                    let block = f64::from(page.origin[axis] + instance.position[axis]);
                    min[axis] = min[axis].min(block - 1.0);
                    max[axis] = max[axis].max(block + 2.0);
                }
            }
        }
        let min_i = std::array::from_fn(|axis| min[axis].floor() as i64);
        let max_i = std::array::from_fn(|axis| max[axis].ceil() as i64);

        // Runs of consecutive records with the same state become one draw of
        // `sum(visible quads)` invocations. WebGPU has no per-instance divisor,
        // so the vertex buffer holds one 16-byte record per (block, visible
        // quad) pair, with the visible quad's model index stored in the
        // record's unused `position.w`. Culled faces get no record, which is
        // what keeps a solid cube from paying for its interior faces.
        let mut expanded: Vec<state_table::InstanceRecord> = Vec::new();
        let mut runs: Vec<backend::StateRun> = Vec::new();
        let mut index = 0u32;
        while (index as usize) < encoded.records.len() {
            let state_id = encoded.records[index as usize].state_id;
            let state_count = table
                .range(state_id)
                .map_or(1, |range| u32::from(range.count).max(1));
            let first = expanded.len() as u32;
            while (index as usize) < encoded.records.len()
                && encoded.records[index as usize].state_id == state_id
            {
                let mut record = encoded.records[index as usize];
                for quad in 0..state_count {
                    if !encoded.side.visible(record.side_offset, quad as u8) {
                        continue;
                    }
                    record.position[3] = quad as i16;
                    expanded.push(record);
                }
                index += 1;
            }
            if !expanded[first as usize..].is_empty() {
                runs.push(backend::StateRun {
                    first,
                    count: (expanded.len() as u32) - first,
                    quads: 1,
                });
            }
        }
        encoded.records = expanded;

        pending.push((
            Bounds {
                min: min_i,
                max_exclusive: max_i,
            },
            runs,
        ));

        // Quads no instance claimed go to the fallback arena.
        for &(page_index, quad_index) in &encoded.arena_quads {
            let page = &mesh.pages[page_index];
            let Some(quad) = page.quads.get(quad_index as usize) else {
                continue;
            };
            if quad.layer == RenderLayer::Translucent {
                continue;
            }
            let normal = page.quad_normal(quad);
            fallback_groups[instance::face_group_from_normal(normal)].push(instance::encode_quad(
                quad,
                page,
                normal,
                instance::page_offset(page.origin, frame_origin),
                options,
            ));
        }
    }
    for (group, mut records) in fallback_groups.into_iter().enumerate() {
        let start = fallback_records.len() as u32;
        fallback_records.append(&mut records);
        fallback_ranges[group] = (start, fallback_records.len() as u32 - start);
    }
    // A large arena_only population (textured models with float-position
    // quads) can push the fallback past the device's buffer limit. Refuse
    // with a diagnostic instead of panicking inside mapped_at_creation.
    let fallback = if fallback_records.is_empty() {
        None
    } else {
        let bytes: &[u8] = bytemuck::cast_slice(&fallback_records);
        if bytes.len() as u64 > device.limits().max_buffer_size {
            return Err(GpuFailure::Unavailable(RenderError::unavailable(format!(
                "state layout fallback needs {} bytes, GPU buffer limit is {}",
                bytes.len(),
                device.limits().max_buffer_size
            ))));
        }
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("blockscope gpu fallback instances"),
            contents: bytes,
            usage: wgpu::BufferUsages::VERTEX,
        });
        Some(FallbackBatch {
            buffer,
            ranges: fallback_ranges,
        })
    };

    let state_buffers = state_table::upload(device, context, table, &mut instances);
    // The records now carry rebased side offsets, so the vertex buffers can be
    // created in the same region order the loop walked.
    let mut regions = Vec::with_capacity(pending.len());
    for ((bounds, runs), encoded) in pending.into_iter().zip(instances.iter()) {
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("blockscope gpu region instances"),
            contents: bytemuck::cast_slice(&encoded.records),
            usage: wgpu::BufferUsages::VERTEX,
        });
        regions.push(StateRegion {
            bounds,
            instances: buffer,
            runs,
        });
    }
    let region_uniforms =
        build_region_uniforms(device, context, &origins, "blockscope gpu region origins");
    Ok((regions, fallback, region_uniforms, state_buffers))
}

/// Bind the six-entry face shade table for the session's lighting profile.
pub(super) fn build_face_shade_bind_group(
    device: &wgpu::Device,
    context: &backend::GpuContext,
    lighting: LightingProfile,
) -> wgpu::BindGroup {
    let shades = compact::FaceShades::new(lighting);
    let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("blockscope gpu face shades"),
        contents: bytemuck::bytes_of(&shades),
        usage: wgpu::BufferUsages::UNIFORM,
    });
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("blockscope gpu face shade bind group"),
        layout: &context.face_shade_layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: buffer.as_entire_binding(),
        }],
    })
}

/// Encode the translucent layer into compact region arenas and one fallback
/// arena, with the same grouping as [`encode_arena`].
///
/// Region keys and origins are shared with the opaque arena so both passes
/// address the same spatial grouping. Only translucent quads are visited;
/// the region bounds therefore describe the translucent geometry alone.
pub(super) fn encode_translucent_arena(
    mesh: &Mesh,
    options: &RenderOptions,
    frame_origin: [i32; 3],
) -> EncodedTranslucentArena {
    let mut pages_by_region: BTreeMap<[i32; 3], Vec<&blockscope_mesh::MeshPage>> = BTreeMap::new();
    for page in &mesh.pages {
        pages_by_region
            .entry(region_key(page.origin))
            .or_default()
            .push(page);
    }

    let mut regions = Vec::new();
    let mut quads = 0u64;
    let mut fallback_groups: [Vec<instance::GpuQuad>; instance::FACE_GROUP_COUNT] =
        std::array::from_fn(|_| Vec::new());

    for (key, pages) in pages_by_region {
        let region_origin = region_origin(key);
        let mut groups: [Vec<compact::CompactQuad>; compact::COMPACT_FACE_GROUPS] =
            std::array::from_fn(|_| Vec::new());
        let mut min = [f64::INFINITY; 3];
        let mut max = [f64::NEG_INFINITY; 3];

        for page in pages {
            for quad in &page.quads {
                if quad.layer != RenderLayer::Translucent {
                    continue;
                }
                for position in page.quad_positions(quad) {
                    for axis in 0..3 {
                        let world = f64::from(page.origin[axis]) + f64::from(position[axis]);
                        min[axis] = min[axis].min(world);
                        max[axis] = max[axis].max(world);
                    }
                }
                match compact::qualify(page, quad, region_origin, options) {
                    Some(record) => {
                        groups[compact::face_group(record)].push(record);
                    }
                    None => {
                        let normal = page.quad_normal(quad);
                        fallback_groups[instance::face_group_from_normal(normal)].push(
                            instance::encode_quad(
                                quad,
                                page,
                                normal,
                                instance::page_offset(page.origin, frame_origin),
                                options,
                            ),
                        );
                    }
                }
            }
        }

        let total: usize = groups.iter().map(Vec::len).sum();
        if total == 0 {
            continue;
        }

        let min_i = std::array::from_fn(|axis| min[axis].floor() as i64);
        let mut max_i = std::array::from_fn(|axis| max[axis].ceil() as i64);
        for axis in 0..3 {
            max_i[axis] = max_i[axis].max(min_i[axis].saturating_add(1));
        }

        let mut records = Vec::with_capacity(total);
        let mut compact_ranges = [(0u32, 0u32); compact::COMPACT_FACE_GROUPS];
        for (group, mut group_records) in groups.into_iter().enumerate() {
            let start = records.len() as u32;
            records.append(&mut group_records);
            compact_ranges[group] = (start, records.len() as u32 - start);
        }
        quads += total as u64;
        regions.push(EncodedRegion {
            origin: region_origin,
            bounds: Bounds {
                min: min_i,
                max_exclusive: max_i,
            },
            records,
            compact_ranges,
        });
    }

    let mut fallback = Vec::new();
    let mut fallback_ranges = [(0u32, 0u32); instance::FACE_GROUP_COUNT];
    for (group, mut group_records) in fallback_groups.into_iter().enumerate() {
        let start = fallback.len() as u32;
        fallback.append(&mut group_records);
        fallback_ranges[group] = (start, fallback.len() as u32 - start);
    }

    EncodedTranslucentArena {
        regions,
        fallback_quads: fallback.len() as u64,
        fallback,
        fallback_ranges,
        quads,
    }
}

/// Upload the encoded translucent arenas. The region origins get their own
/// uniform buffer because the dynamic offset is indexed by translucent
/// region, not by opaque region.
pub(super) fn upload_translucent_arena(
    device: &wgpu::Device,
    context: &backend::GpuContext,
    arena: EncodedTranslucentArena,
    frame_origin: [i32; 3],
) -> GpuTranslucentResident {
    // Read the totals before the regions are moved into buffers.
    let bytes = arena.bytes();
    let mut origins: Vec<[f32; 4]> = Vec::with_capacity(arena.regions.len().max(1));
    let regions = arena
        .regions
        .into_iter()
        .map(|encoded| {
            origins.push([
                (encoded.origin[0] - frame_origin[0]) as f32,
                (encoded.origin[1] - frame_origin[1]) as f32,
                (encoded.origin[2] - frame_origin[2]) as f32,
                0.0,
            ]);
            let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("blockscope gpu translucent compact instances"),
                contents: bytemuck::cast_slice(&encoded.records),
                usage: wgpu::BufferUsages::VERTEX,
            });
            TranslucentRegion {
                bounds: encoded.bounds,
                buffer,
                ranges: encoded.compact_ranges,
            }
        })
        .collect();

    let fallback = (!arena.fallback.is_empty()).then(|| {
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("blockscope gpu translucent fallback instances"),
            contents: bytemuck::cast_slice(&arena.fallback),
            usage: wgpu::BufferUsages::VERTEX,
        });
        FallbackBatch {
            buffer,
            ranges: arena.fallback_ranges,
        }
    });

    let region_uniforms = build_region_uniforms(
        device,
        context,
        &origins,
        "blockscope gpu translucent region origins",
    );
    GpuTranslucentResident {
        region_uniforms,
        regions,
        fallback,
        quads: arena.quads,
        fallback_quads: arena.fallback_quads,
        bytes,
    }
}
