//! Frame session construction and admission of resident geometry.
mod upload;

use super::*;
use upload::*;

impl<'a> GpuFrameSession<'a> {
    /// Upload the opaque/cutout mesh once. `options` supplies the output size,
    /// lighting profile, background, and initial camera framing.
    pub fn new(
        scene: &Scene,
        mesh: &'a Mesh,
        options: &RenderOptions,
        textures: Option<&TextureSet>,
    ) -> Result<Self, RenderError> {
        Self::new_inner(scene, mesh, options, textures, SessionMode::Offline)
            .map_err(GpuFailure::into_error)
    }

    /// Create a session with region grouping, face-direction groups, and
    /// per-frame frustum culling. The offline `new` constructor keeps the
    /// original flat batch path. Translucent geometry still uses the CPU sorted
    /// path.
    ///
    /// Scenes containing billboard quads are rejected with
    /// `BILLBOARD_UNSUPPORTED`; the compact shader cannot orient them.
    pub fn new_interactive(
        scene: &Scene,
        mesh: &'a Mesh,
        options: &RenderOptions,
        textures: Option<&TextureSet>,
    ) -> Result<Self, RenderError> {
        Self::new_inner(scene, mesh, options, textures, SessionMode::Arena)
            .map_err(GpuFailure::into_error)
    }

    /// Interactive session with compact WBOIT translucency: translucent quads
    /// are resident as 32-byte records in per-region arenas and drawn through
    /// the WBOIT pipelines after the opaque pass. This is an opt-in
    /// approximation; compare it with the sorted path before using it for
    /// final output.
    pub fn new_interactive_wboit(
        scene: &Scene,
        mesh: &'a Mesh,
        options: &RenderOptions,
        textures: Option<&TextureSet>,
    ) -> Result<Self, RenderError> {
        Self::new_inner(scene, mesh, options, textures, SessionMode::ArenaWboit)
            .map_err(GpuFailure::into_error)
    }

    /// Interactive session forced onto the block-state layout. Admission
    /// normally picks the smaller layout; this constructor is for parity
    /// tests and benchmarks that need both layouts on one mesh.
    pub fn new_interactive_state(
        scene: &Scene,
        mesh: &'a Mesh,
        options: &RenderOptions,
        textures: Option<&TextureSet>,
    ) -> Result<Self, RenderError> {
        Self::new_inner(scene, mesh, options, textures, SessionMode::State)
            .map_err(GpuFailure::into_error)
    }

    /// Interactive session forced onto the compact arena even when the state
    /// layout is the smaller candidate. For benchmarks that need the arena's
    /// cost on a scene admission would otherwise draw through the state path.
    pub fn new_interactive_arena(
        scene: &Scene,
        mesh: &'a Mesh,
        options: &RenderOptions,
        textures: Option<&TextureSet>,
    ) -> Result<Self, RenderError> {
        Self::new_inner(scene, mesh, options, textures, SessionMode::ArenaForced)
            .map_err(GpuFailure::into_error)
    }

    fn new_inner(
        scene: &Scene,
        mesh: &'a Mesh,
        options: &RenderOptions,
        textures: Option<&TextureSet>,
        mode: SessionMode,
    ) -> Result<Self, GpuFailure> {
        let interactive = mode != SessionMode::Offline;
        let gpu_translucent = mode == SessionMode::ArenaWboit;
        let setup_started = Instant::now();
        options.validate().map_err(GpuFailure::Unavailable)?;
        if crate::uses_entity_texture_passes(&mesh.pages, textures) {
            return Err(GpuFailure::Unavailable(RenderError::unavailable(
                "entity texture passes require the CPU renderer",
            )));
        }
        if interactive {
            // The compact shader has no per-quad camera-facing mode, so a
            // billboard would render with a fixed orientation. Refuse the
            // session with a count instead of drawing it wrong.
            let billboards = mesh
                .pages
                .iter()
                .flat_map(|page| page.quads.iter())
                .filter(|quad| quad.billboard != blockscope_mesh::BillboardMode::None)
                .count();
            if billboards > 0 {
                return Err(GpuFailure::Unavailable(RenderError::billboard_unsupported(
                    billboards,
                )));
            }
        }
        let camera = Camera::new(&scene.bounds, options).map_err(GpuFailure::Unavailable)?;
        let context = backend::shared_context()?;
        let device = &context.device;
        let queue = &context.queue;
        let _ = backend::take_error(&context.errors);

        let width = options.internal_width();
        let height = options.internal_height();
        let limits = device.limits();
        if width > limits.max_texture_dimension_2d || height > limits.max_texture_dimension_2d {
            return Err(GpuFailure::Unavailable(RenderError::unavailable(format!(
                "output {width}x{height} exceeds the GPU texture limit {}",
                limits.max_texture_dimension_2d
            ))));
        }
        let row_stride = backend::align_to(
            width as usize * 4,
            wgpu::COPY_BYTES_PER_ROW_ALIGNMENT as usize,
        );
        let readback_bytes = row_stride as u64 * u64::from(height);
        if readback_bytes > limits.max_buffer_size {
            return Err(GpuFailure::Unavailable(RenderError::unavailable(format!(
                "readback needs {readback_bytes} bytes, GPU buffer limit is {}",
                limits.max_buffer_size
            ))));
        }

        let readback_buffer = backend::create_readback_buffer(device, readback_bytes);
        let (gpu_camera, frame_origin) =
            super::super::camera_uniform(scene, &camera).map_err(GpuFailure::Unavailable)?;
        let camera_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("blockscope gpu frame camera"),
            contents: bytemuck::bytes_of(&gpu_camera),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let camera_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("blockscope gpu frame camera bind group"),
            layout: &context.camera_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: camera_buffer.as_entire_binding(),
            }],
        });

        let atlas_started = Instant::now();
        let atlas_budget = super::super::budget::atlas_cache_budget(context.working_set_bytes);
        let atlas = atlas::get_or_build(
            device,
            queue,
            &context.bind_group_layout,
            textures,
            limits.max_texture_dimension_2d,
            atlas_budget,
        )
        .map_err(GpuFailure::Unavailable)?;
        let atlas_us = elapsed_us(atlas_started);

        let encode_started = Instant::now();
        let mut statistics = RenderStatistics {
            width: options.width,
            height: options.height,
            supersample: options.supersample,
            internal_width: width,
            internal_height: height,
            backend_used: crate::RenderBackend::Gpu,
            ..Default::default()
        };

        // Encode on the CPU first so admission uses the real arena sizes
        // instead of an estimate. Nothing is uploaded until the budget check
        // passes. The instanced WBOIT baseline also keeps translucent quads
        // resident as full records, so those bytes count against admission
        // too instead of being allocated after the check.
        let arena = interactive.then(|| encode_arena(mesh, options, frame_origin));
        // Occlusion graph for the interactive layouts, built once from the
        // scene. The mesh pages are grouped per region key so each resident
        // region can be matched with the pages it draws.
        let page_graph =
            interactive.then(|| cull::PageGraph::new(scene, cull::opaque_full_cube_predicate()));
        let pages_by_key = page_graph.as_ref().map(|_| {
            // Mesh page origins are block coordinates; the graph is keyed by
            // page index, so convert once here.
            let mut by_key: BTreeMap<[i32; 3], Vec<[i32; 3]>> = BTreeMap::new();
            for page in &mesh.pages {
                by_key
                    .entry(region_key(page.origin))
                    .or_default()
                    .push(cull::page_of(page.origin.map(i64::from)));
            }
            by_key
        });
        let mesh_pages: BTreeSet<[i32; 3]> =
            pages_by_key.as_ref().map_or_else(BTreeSet::new, |by_key| {
                by_key.values().flatten().copied().collect()
            });
        let opaque_bytes = match &arena {
            Some(arena) => arena.totals.compact_bytes + arena.totals.fallback_bytes,
            None => mesh
                .statistics
                .opaque_quads
                .saturating_add(mesh.statistics.cutout_quads)
                .saturating_mul(std::mem::size_of::<instance::GpuQuad>() as u64),
        };
        // A structured mesh also has a state-instanced candidate: one shared
        // geometry table, one record per block, one side entry per block,
        // plus the arena for quads no instance claims. Both byte counts are
        // known now; the smaller is the chosen layout.
        let state_candidate = arena.as_ref().and_then(|_| {
            (!mesh.states.is_empty()).then(|| {
                let table = state_table::StateTable::build(&mesh.states, options);
                let mut by_region: BTreeMap<[i32; 3], Vec<(usize, &blockscope_mesh::MeshPage)>> =
                    BTreeMap::new();
                for (index, page) in mesh.pages.iter().enumerate() {
                    by_region
                        .entry(region_key(page.origin))
                        .or_default()
                        .push((index, page));
                }
                let mut instances = Vec::new();
                let mut instance_bytes = 0u64;
                for (key, pages) in by_region {
                    let origin = region_origin(key);
                    let encoded = state_table::encode_instances(&table, &pages, origin);
                    instance_bytes += state_table::instance_layout_bytes(&table, &encoded);
                    instances.push(encoded);
                }
                // The state table is shared by every region and uploads once.
                let bytes = table.bytes() + instance_bytes;
                (table, instances, bytes)
            })
        });
        let translucent_resident = gpu_translucent && context.wboit_supported;
        // Encode the translucent layer on the CPU first as well, so admission
        // counts the real compact bytes instead of a 92-byte estimate.
        let translucent_arena =
            translucent_resident.then(|| encode_translucent_arena(mesh, options, frame_origin));
        let translucent_bytes = translucent_arena.as_ref().map_or(0, |arena| arena.bytes());
        let targets_bytes = super::super::budget::estimate_session_bytes(
            width,
            height,
            1,
            context.wboit_supported,
            0,
            0,
            atlas.bytes,
        );
        // The arena wins whenever it fits; the state layout is the fallback
        // for scenes the arena cannot hold. See `choose_layout`.
        let arena_fits = targets_bytes
            .saturating_add(opaque_bytes)
            .saturating_add(translucent_bytes)
            <= context.working_set_bytes;
        let layout_choice = state_candidate.as_ref().map(|(_, _, state_bytes)| {
            state_table::choose_layout(opaque_bytes, *state_bytes, arena_fits)
        });
        if let Some(choice) = layout_choice {
            statistics.arena_candidate_bytes = choice.arena_bytes;
            statistics.state_candidate_bytes = choice.state_bytes;
        }
        // The budget check must validate what will actually be uploaded, not
        // what admission preferred: a forced constructor can override the
        // choice.
        let use_state = state_candidate.is_some()
            && (mode == SessionMode::State
                || (mode != SessionMode::ArenaForced
                    && layout_choice.is_some_and(|choice| choice.state)));
        let state_bytes = state_candidate.as_ref().map_or(0, |(_, _, bytes)| *bytes);
        let resident_bytes =
            if use_state { state_bytes } else { opaque_bytes }.saturating_add(translucent_bytes);
        let required = targets_bytes.saturating_add(resident_bytes);
        if required > context.working_set_bytes {
            let layout = if use_state {
                "state layout"
            } else {
                "compact arena"
            };
            return Err(GpuFailure::Unavailable(RenderError::unavailable(format!(
                "{layout} needs {required} bytes, 60% VRAM budget is {}",
                context.working_set_bytes
            ))));
        }

        let targets = targets::create(&context, width, height, options.background)?;
        let gpu_translucent = match translucent_arena {
            Some(arena) => {
                if arena.bytes() > MAX_GPU_TRANSLUCENT_BYTES {
                    return Err(GpuFailure::Unavailable(RenderError::unavailable(format!(
                        "translucent arenas need {} bytes, over the {} byte resident limit",
                        arena.bytes(),
                        MAX_GPU_TRANSLUCENT_BYTES
                    ))));
                }
                Some(upload_translucent_arena(
                    device,
                    &context,
                    arena,
                    frame_origin,
                ))
            }
            None => None,
        };
        let translucent = if gpu_translucent.is_some() {
            None
        } else {
            Some(ResidentTranslucent::build(mesh, options.lighting))
        };

        // Report what is actually resident, not what admission preferred:
        // the forced constructors override the choice. `use_state` was
        // decided above, before the budget check.
        if layout_choice.is_some() {
            statistics.resident_layout = if use_state { "state" } else { "arena" }.to_string();
        }
        // Filled by whichever layout uploads, in resident-region order.
        let mut region_pages: Vec<Vec<[i32; 3]>> = Vec::new();
        let (
            batches,
            regions,
            fallback,
            region_uniforms,
            face_shade_bind_group,
            compact_quads,
            fallback_quads,
            resident_quads,
            state_regions,
            state_buffers,
        ) = if let (Some((table, instances, _)), true) = (state_candidate, use_state) {
            let (state_regions, fallback, region_uniforms, state_buffers) = upload_state(
                device,
                &context,
                &table,
                instances,
                mesh,
                options,
                frame_origin,
            )?;
            // `upload_state` walks the region keys of `mesh.pages` in sorted
            // order, the same order as `pages_by_key`.
            if let Some(by_key) = &pages_by_key {
                region_pages = by_key.values().cloned().collect();
            }
            let instance_count: u64 = state_regions
                .iter()
                .map(|region| {
                    region
                        .runs
                        .iter()
                        .map(|run| u64::from(run.count))
                        .sum::<u64>()
                })
                .sum();
            let fallback_count = fallback.as_ref().map_or(0, |batch| {
                batch
                    .ranges
                    .iter()
                    .map(|(_, count)| u64::from(*count))
                    .sum()
            });
            statistics.triangles = arena
                .as_ref()
                .map_or(0, |arena| (arena.totals.opaque + arena.totals.cutout) * 2);
            statistics.opaque_triangles = arena.as_ref().map_or(0, |arena| arena.totals.opaque * 2);
            statistics.cutout_triangles = arena.as_ref().map_or(0, |arena| arena.totals.cutout * 2);
            statistics.textured_triangles =
                arena.as_ref().map_or(0, |arena| arena.totals.textured * 2);
            let face_shade_bind_group =
                build_face_shade_bind_group(device, &context, options.lighting);
            (
                Vec::new(),
                None,
                fallback,
                Some(region_uniforms),
                Some(face_shade_bind_group),
                instance_count,
                fallback_count,
                instance_count + fallback_count,
                Some(state_regions),
                Some(state_buffers),
            )
        } else if let Some(arena) = arena {
            let totals = arena.totals;
            // Encoded regions carry their block origin; the key is that
            // origin in region units. Regions with no compact quads were
            // dropped, so the index order differs from `pages_by_key`.
            if let Some(by_key) = &pages_by_key {
                region_pages = arena
                    .regions
                    .iter()
                    .map(|region| {
                        let key = std::array::from_fn(|axis| {
                            region.origin[axis].div_euclid(REGION_BLOCKS[axis])
                        });
                        by_key.get(&key).cloned().unwrap_or_default()
                    })
                    .collect();
            }
            statistics.triangles = totals
                .opaque
                .saturating_add(totals.cutout)
                .saturating_mul(2);
            statistics.opaque_triangles = totals.opaque.saturating_mul(2);
            statistics.cutout_triangles = totals.cutout.saturating_mul(2);
            statistics.textured_triangles = totals.textured.saturating_mul(2);
            let compact = totals.compact;
            let fallback_count = totals.fallback;
            let quads = totals.quads;
            let (regions, fallback, region_uniforms) =
                upload_arena(device, &context, arena, frame_origin);
            let face_shade_bind_group =
                build_face_shade_bind_group(device, &context, options.lighting);
            (
                Vec::new(),
                Some(regions),
                fallback,
                Some(region_uniforms),
                Some(face_shade_bind_group),
                compact,
                fallback_count,
                quads,
                None,
                None,
            )
        } else {
            let mut batches = Vec::new();
            let mut scratch: Vec<instance::GpuQuad> = Vec::new();
            let mut resident_quads = 0u64;
            for page in &mesh.pages {
                instance::encode_page(page, None, options, frame_origin, &mut scratch);
                if scratch.len() >= MAX_INSTANCE_BYTES {
                    upload_batch(device, queue, &mut scratch, &mut batches, &mut statistics)?;
                    resident_quads += batches.last().map_or(0, |batch| u64::from(batch.count));
                }
            }
            if !scratch.is_empty() {
                upload_batch(device, queue, &mut scratch, &mut batches, &mut statistics)?;
                resident_quads += batches.last().map_or(0, |batch| u64::from(batch.count));
            }
            (
                batches,
                None,
                None,
                None,
                None,
                0,
                0,
                resident_quads,
                None,
                None,
            )
        };
        let encode_us = elapsed_us(encode_started);

        let mut setup_timings = GpuStageTimings {
            atlas_us,
            atlas_cache_hit: atlas.cache_hit,
            wboit_used: targets.wboit.is_some(),
            encode_us,
            ..Default::default()
        };
        setup_timings.setup_us = elapsed_us(setup_started);

        let uploaded_translucent_bytes = gpu_translucent.as_ref().map_or(0, |gpu| gpu.bytes);
        let (translucent_quads, translucent_fallback_quads) = gpu_translucent
            .as_ref()
            .map_or((0, 0), |gpu| (gpu.quads, gpu.fallback_quads));
        let timer = if interactive && context.timestamp_supported {
            Some(backend::FrameTimer::new(
                device,
                context.timestamp_period_ns,
            ))
        } else {
            None
        };
        Ok(Self {
            context,
            atlas,
            _mesh: mesh,
            bounds: scene.bounds,
            base_options: options.clone(),
            width,
            height,
            row_stride: row_stride as u32,
            readback_buffer,
            frame_origin,
            camera_buffer,
            camera_bind_group,
            targets,
            translucent,
            gpu_translucent,
            batches,
            regions,
            state_regions,
            state_buffers,
            fallback,
            region_uniforms,
            face_shade_bind_group,
            resident_quads,
            compact_quads,
            fallback_quads,
            resident_bytes: if use_state {
                state_bytes.saturating_add(uploaded_translucent_bytes)
            } else {
                opaque_bytes.saturating_add(uploaded_translucent_bytes)
            },
            translucent_bytes: uploaded_translucent_bytes,
            translucent_quads,
            translucent_fallback_quads,
            timer,
            layout_choice,
            page_graph,
            region_pages,
            mesh_pages,
            base_statistics: statistics,
            setup_timings,
            frames_rendered: 0,
        })
    }
}
