use super::*;
use blockscope_material::MaterialSnapshot;
use blockscope_mesh::BlockCatalog;

impl<'a> PageResidencySession<'a> {
    pub(in crate::rasterizer::gpu) fn focused(
        limits: &blockscope_mesh::MeshLimits,
        scene: &'a Scene,
        snapshot: &MaterialSnapshot,
        options: &RenderOptions,
        focus: &super::super::navigation::Focus,
    ) -> Result<Option<(FocusedGrid<'a>, bool)>, RenderError> {
        options.validate()?;
        let camera = Camera::new(&scene.bounds, options)?;
        let (_, origin) = super::super::camera_uniform(scene, &camera)?;
        // Leave room for the overview and staging. No frame-sized resources
        // are needed until the window binds the index to its current target.
        let context = backend::shared_context().map_err(GpuFailure::into_error)?;
        let available = Self::geometry_budget(
            &context,
            u64::MAX,
            options.internal_width(),
            options.internal_height(),
            false,
            0,
        )?;
        let budget = index_limit(options, available / 2, false);
        let prepared = |grid| {
            let grid = drag::GridUpload::new(grid, false, options.threads, budget);
            let grid = drag::UploadedGrid::upload(&context, available / 2, grid, origin, None)?;
            context.queue.submit([])?;
            context
                .device
                .poll(wgpu::PollType::wait_indefinitely())
                .ok()?;
            Some(FocusedGrid {
                scene,
                lighting: options.lighting,
                grid,
            })
        };
        // Shared palette runs cover every angle without a global page list.
        let disjoint = !scene
            .diagnostics
            .iter()
            .any(|d| d.code == blockscope_scene::DiagnosticCode::RegionOverlap);
        if disjoint
            && let Some(grid) = grid::encode(
                grid::Source::Rows(rows::Rows { scene, snapshot }),
                scene,
                origin,
                options,
                budget,
                None,
            )
        {
            return Ok(prepared(grid).map(|grid| (grid, true)));
        }
        if scene.statistics.volume > 1 << 32 {
            return Ok(None);
        }
        let mesher = PageMesher::new(scene, snapshot, limits, Default::default())
            .map_err(|e| RenderError::invalid(e.to_string()))?;
        if mesher
            .page_origins()
            .filter(|&p| focus.includes(p))
            .take((budget / 16384 + 1) as usize)
            .count() as u64
            > budget / 16384
        {
            return Ok(None);
        }
        let complete = scene.statistics.volume <= budget / 4;
        let grid = grid::encode(
            if complete {
                grid::Source::Shared(&mesher)
            } else {
                grid::Source::Focus(&mesher, focus)
            },
            scene,
            origin,
            options,
            budget,
            None,
        );
        Ok(grid.and_then(prepared).map(|grid| (grid, complete)))
    }

    pub(in crate::rasterizer::gpu) fn overview(
        scene: &'a Scene,
        snapshot: &MaterialSnapshot,
        options: &RenderOptions,
    ) -> Result<Self, RenderError> {
        let textures = Some(snapshot.textures());
        let mut session = Self::allocate(None, scene, options, textures, 1, u64::MAX, 1, false)?;
        let Some(data) = build(&session, textures, Some(snapshot)) else {
            return Err(RenderError::unavailable(
                "cannot fit occupancy overview within GPU budget",
            ));
        };
        if !session.install_overview(data) {
            return Err(RenderError::unavailable("cannot upload occupancy overview"));
        }
        session.set_drag_preview(true);
        Ok(session)
    }
}

// Don't wait for a cold adapter, but use a warmed one to avoid building an
// index known to exceed the budget. Ignoring the atlas gives an upper bound.
pub(super) fn index_limit(options: &RenderOptions, requested: u64, draw_pages: bool) -> u64 {
    if !backend::context_initialized() {
        return requested;
    }
    let Ok(context) = backend::shared_context() else {
        return requested;
    };
    let fixed = super::super::budget::estimate_session_bytes(
        options.internal_width(),
        options.internal_height(),
        1,
        draw_pages && context.wboit_supported,
        0,
        0,
        0,
    );
    let cap = requested.min(page_geometry_cap(context.working_set_bytes, fixed));
    let limits = context.device.limits();
    (cap - cap / 4)
        .min(limits.max_buffer_size)
        .min(limits.max_storage_buffer_binding_size)
}

// Oversized scenes still get a complete occupancy overview. Keep a
// representative block per occupied macrocell instead of dropping pages.
pub(super) fn build(
    session: &PageResidencySession<'_>,
    textures: Option<&TextureSet>,
    direct: Option<&MaterialSnapshot>,
) -> Option<Vec<u32>> {
    let limits = session.context.device.limits();
    let budget = (64u64 << 20)
        .min(session.max_bytes - session.max_bytes / 4)
        .min(limits.max_storage_buffer_binding_size)
        .min(limits.max_buffer_size);
    let extent = session.bounds.size();
    let mut scale = 2_u32;
    let (size, words) = loop {
        let dims = extent.map(|n| n.div_ceil(u64::from(scale)));
        if dims.iter().all(|&n| n <= 2048) {
            // WGSL Grid has two vec4 headers and a runtime array. The
            // minimum binding includes one word rounded to 16-byte alignment.
            let words = (dims.iter().product::<u64>() + 8).max(12);
            if words * 4 <= budget {
                break (dims.map(|n| n as u32), words as usize);
            }
        }
        scale = scale.checked_mul(2)?;
    };
    let mut data = Vec::new();
    data.try_reserve_exact(words).ok()?;
    data.resize(words, 0u32);
    let min = session.bounds.min;
    for i in 0..3 {
        data[i] = ((min[i] - i64::from(session.frame_origin[i])) as f32).to_bits();
    }
    data[3] = (scale as f32).to_bits();
    data[4..7].copy_from_slice(&size);
    let index = |[x, y, z]: [u32; 3]| (8 + x + size[0] * (y + size[1] * z)) as usize;
    if let Some(snapshot) = direct {
        // Match PageMesher: world pages in XYZ order, then YZX within
        // each page. A macrocell can straddle both pages and regions.
        let order = |p: [u32; 3]| {
            let [x, y, z] = std::array::from_fn(|a| min[a] + i64::from(p[a]));
            [x >> 4, y >> 4, z >> 4, y, z, x]
        };
        let mut winners = Vec::new();
        for r in &session.scene.regions {
            let colors: Vec<_> = r
                .palette
                .iter()
                .map(|state| {
                    if state.is_air() {
                        0
                    } else {
                        representative(&snapshot.resolve(state), textures)
                    }
                })
                .collect();
            let [w, h, d] = r.size;
            let layer = u64::from(w) * u64::from(d);
            let [ox, oy, oz] = std::array::from_fn(|a| (r.origin[a] - min[a]) as u32);
            let solid = (session.scene.statistics.air == 0
                || r.used_palette().all(|(_, s)| !s.is_air()))
                && colors
                    .iter()
                    .enumerate()
                    .all(|(id, c)| *c != 0 || r.palette[id].is_air());
            // An aligned solid box owns all the cells it touches.
            let partial = (0..3).any(|i| {
                let lo = (r.origin[i] - min[i]) as u32;
                let hi = lo + r.size[i];
                !lo.is_multiple_of(scale)
                    || (!hi.is_multiple_of(scale) && u64::from(hi) != extent[i])
            });
            if session.scene.statistics.blocks.len() > 1
                && (partial || !solid)
                && winners.is_empty()
            {
                winners.try_reserve_exact(words).ok()?;
                winners.resize(words, [0; 3]);
            }
            let mut sample = |cell, pos, color| {
                let i = index(cell);
                if let Some(winner) = winners.get_mut(i) {
                    if data[i] != 0 && order(*winner) <= order(pos) {
                        return;
                    }
                    *winner = pos;
                }
                data[i] = color;
            };
            // Solid regions only need a single sample per intersecting macrocell.
            if solid {
                for y in oy / scale..(oy + h).div_ceil(scale) {
                    for z in oz / scale..(oz + d).div_ceil(scale) {
                        let start = u64::from((y * scale).saturating_sub(oy)) * layer
                            + u64::from((z * scale).saturating_sub(oz)) * u64::from(w);
                        for x in ox / scale..(ox + w).div_ceil(scale) {
                            let id = r
                                .states
                                .get(start + u64::from((x * scale).saturating_sub(ox)));
                            sample(
                                [x, y, z],
                                [
                                    (x * scale).max(ox),
                                    (y * scale).max(oy),
                                    (z * scale).max(oz),
                                ],
                                colors[id as usize],
                            );
                        }
                    }
                }
                continue;
            }
            // Repeated layers need only one XZ scan. Fill a column once per
            // occupied macrocell, including partial cells at region edges.
            let repeated = rows::repeated(r);
            for y in 0..if repeated { 1 } else { h } {
                let bottom = (oy + y) / scale;
                let top = if repeated {
                    (oy + h - 1) / scale
                } else {
                    bottom
                };
                for z in 0..d {
                    let start = u64::from(y) * layer + u64::from(z) * u64::from(w);
                    let mut x = 0;
                    while x < w {
                        let col = (ox + x) / scale;
                        let end = ((col + 1) * scale - ox).min(w);
                        let row = (oz + z) / scale;
                        if let Some((i, color)) = (x..end)
                            .map(|i| (i, colors[r.states.get(start + u64::from(i)) as usize]))
                            .find(|&(_, c)| c != 0)
                        {
                            for j in bottom..=top {
                                sample(
                                    [col, j, row],
                                    [ox + i, (oy + y).max(j * scale), oz + z],
                                    color,
                                );
                            }
                        }
                        x = end;
                    }
                }
            }
        }
        return Some(data);
    }
    let mesher = session.mesher.0.as_ref()?;
    let hidden = mesher.suppressed_models();
    let uniform = hidden.is_empty()
        && session.scene.statistics.air == 0
        && session.scene.statistics.blocks.len() == 1;
    let mut solid = 0;
    let mut palette = vec![0; 65536];
    mesher
        .visit_voxels(
            session.base_options.threads,
            if uniform { 1 } else { usize::MAX },
            |p, state, block, fluid, _| {
                let cell = std::array::from_fn(|a| (i64::from(p[a]) - min[a]) as u32 / scale);
                let dest = &mut data[index(cell)];
                if *dest != 0 {
                    return;
                }
                if !hidden.is_empty() && hidden.binary_search(&p.map(i64::from)).is_ok() {
                    if let Some((style, _, mask, _)) = fluid
                        && mask != 0
                    {
                        *dest = representative(style, textures);
                    }
                    return;
                }
                let style = fluid
                    .filter(|(_, pure, ..)| *pure)
                    .map_or(block, |(style, ..)| style);
                let color = if let Some(c) = palette.get_mut(state as usize) {
                    if *c == 0 {
                        *c = representative(style, textures);
                    }
                    *c
                } else {
                    representative(style, textures)
                };
                *dest = color;
                solid = color;
            },
        )
        .ok()?;
    if uniform {
        for r in &session.scene.regions {
            let lo: [u32; 3] = std::array::from_fn(|a| (r.origin[a] - min[a]) as u32);
            let hi: [u32; 3] = std::array::from_fn(|a| (lo[a] + r.size[a]).div_ceil(scale));
            for z in lo[2] / scale..hi[2] {
                for y in lo[1] / scale..hi[1] {
                    data[index([lo[0] / scale, y, z])..index([hi[0], y, z])].fill(solid);
                }
            }
        }
    }
    Some(data)
}

fn representative(block: &blockscope_mesh::ResolvedBlock, textures: Option<&TextureSet>) -> u32 {
    for face in &block.model.quads {
        let Some(texture) = textures.and_then(|t| t.get(face.texture)) else {
            continue;
        };
        let mut sum = [0u64; 3];
        let mut alpha = 0;
        for pixel in texture.rgba.as_chunks::<4>().0 {
            let weight = u64::from(pixel[3]);
            alpha += weight;
            for c in 0..3 {
                sum[c] += weight * u64::from(pixel[c]);
            }
        }
        if alpha != 0 {
            let mut color = face.tint.to_array();
            for c in 0..3 {
                color[c] = (sum[c] * u64::from(color[c]) / (alpha * 255)) as u8;
            }
            color[3] = 255;
            return u32::from_le_bytes(color);
        }
    }
    let c = block.color;
    if c.a == 0 {
        0
    } else {
        u32::from_le_bytes([c.r, c.g, c.b, 255])
    }
}
