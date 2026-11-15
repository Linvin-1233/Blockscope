use super::super::RenderStatistics;
use super::super::bin::worker_count;
use super::{GpuFailure, atlas, backend, instance, resolve, targets};
use crate::{Camera, RenderError, RenderOptions, RenderOutput};
use blockscope_material::TextureSet;
use blockscope_mesh::{MeshPage, PageMesher};
use blockscope_scene::{Bounds, Scene};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Instant;
use wgpu::util::DeviceExt;

const PAGE_MARGIN: i32 = 3;

struct CachedPage {
    buffer: Option<wgpu::Buffer>,
    ranges: [(u32, u32); instance::FACE_GROUP_COUNT],
    bytes: u64,
}

/// A bounded page-cache session. It builds and uploads only the 16x16x16 pages
/// requested by the current camera, instead of retaining the whole scene mesh.
pub struct PageResidencySession<'a> {
    context: Arc<backend::GpuContext>,
    atlas: atlas::CachedAtlas,
    mesher: PageMesher<'a>,
    bounds: Bounds,
    base_options: RenderOptions,
    width: u32,
    height: u32,
    row_stride: u32,
    readback_buffer: wgpu::Buffer,
    frame_origin: [i32; 3],
    camera_buffer: wgpu::Buffer,
    camera_bind_group: wgpu::BindGroup,
    targets: targets::RenderTargets,
    pages: BTreeMap<[i32; 3], CachedPage>,
    all_pages: Vec<[i32; 3]>,
    max_pages: usize,
    max_bytes: u64,
    pages_per_frame: usize,
    bytes: u64,
    loaded_pages: u64,
    evicted_pages: u64,
}

impl<'a> PageResidencySession<'a> {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        mesher: PageMesher<'a>,
        scene: &'a Scene,
        options: &RenderOptions,
        textures: Option<&TextureSet>,
        max_pages: usize,
        max_bytes: u64,
        pages_per_frame: usize,
    ) -> Result<Self, RenderError> {
        options.validate()?;
        if max_pages == 0 || max_bytes == 0 || pages_per_frame == 0 {
            return Err(RenderError::invalid("page cache limits must be positive"));
        }

        let camera = Camera::new(&scene.bounds, options)?;
        let context = backend::shared_context().map_err(GpuFailure::into_error)?;
        let device = &context.device;
        let queue = &context.queue;
        let _ = backend::take_error(&context.errors);

        let width = options.internal_width();
        let height = options.internal_height();
        let limits = device.limits();
        if width > limits.max_texture_dimension_2d || height > limits.max_texture_dimension_2d {
            return Err(RenderError::unavailable(format!(
                "output {width}x{height} exceeds the GPU texture limit {}",
                limits.max_texture_dimension_2d
            )));
        }
        let row_stride = backend::align_to(
            width as usize * 4,
            wgpu::COPY_BYTES_PER_ROW_ALIGNMENT as usize,
        );
        let readback_bytes = row_stride as u64 * u64::from(height);
        if readback_bytes > limits.max_buffer_size {
            return Err(RenderError::unavailable(format!(
                "readback needs {readback_bytes} bytes, GPU buffer limit is {}",
                limits.max_buffer_size
            )));
        }
        let readback_buffer = backend::create_readback_buffer(device, readback_bytes);

        let (gpu_camera, frame_origin) = super::camera_uniform(scene, &camera)?;
        let camera_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("blockscope page camera"),
            contents: bytemuck::bytes_of(&gpu_camera),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let camera_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("blockscope page camera bind group"),
            layout: &context.camera_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: camera_buffer.as_entire_binding(),
            }],
        });

        let atlas_budget = super::budget::atlas_cache_budget(context.working_set_bytes);
        let atlas = atlas::get_or_build(
            device,
            queue,
            &context.bind_group_layout,
            textures,
            limits.max_texture_dimension_2d,
            atlas_budget,
        )?;
        let targets = targets::create(&context, width, height, options.background)
            .map_err(GpuFailure::into_error)?;
        let all_pages = mesher.page_origins().collect();

        Ok(Self {
            context,
            atlas,
            mesher,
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
            pages: BTreeMap::new(),
            all_pages,
            max_pages,
            max_bytes,
            pages_per_frame,
            bytes: 0,
            loaded_pages: 0,
            evicted_pages: 0,
        })
    }

    pub const fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    pub fn frame_texture(&self) -> &wgpu::Texture {
        &self.targets.color
    }

    pub fn frame_view(&self) -> &wgpu::TextureView {
        &self.targets.color_view
    }

    pub fn resident_pages(&self) -> usize {
        self.pages.len()
    }

    pub const fn resident_bytes(&self) -> u64 {
        self.bytes
    }

    /// Draw one frame without reading it back.
    pub fn render_frame_no_readback(
        &mut self,
        options: &RenderOptions,
    ) -> Result<RenderStatistics, RenderError> {
        self.draw_frame(options)
    }

    /// Read back the most recent frame using the session's base options.
    pub fn readback_frame(&self) -> Result<RenderOutput, RenderError> {
        let (rgba, _, _) = self.readback_inner(&self.base_options)?;
        Ok(RenderOutput {
            width: self.base_options.width,
            height: self.base_options.height,
            rgba,
            statistics: RenderStatistics {
                width: self.base_options.width,
                height: self.base_options.height,
                supersample: self.base_options.supersample,
                internal_width: self.width,
                internal_height: self.height,
                resident_pages: self.pages.len() as u64,
                ..Default::default()
            },
        })
    }

    pub fn render_frame(&mut self, options: &RenderOptions) -> Result<RenderOutput, RenderError> {
        let statistics = self.draw_frame(options)?;
        let (rgba, readback_us, resolve_us) = self.readback_inner(options)?;
        let mut statistics = statistics;
        statistics.gpu.readback_us = readback_us;
        statistics.gpu.resolve_us = resolve_us;
        Ok(RenderOutput {
            width: options.width,
            height: options.height,
            rgba,
            statistics,
        })
    }

    pub fn wait_for_gpu(&self) -> Result<(), RenderError> {
        self.context
            .device
            .poll(wgpu::PollType::wait_indefinitely())
            .map(|_| ())
            .map_err(|error| RenderError::gpu(format!("GPU wait failed: {error}")))
    }

    fn draw_frame(&mut self, options: &RenderOptions) -> Result<RenderStatistics, RenderError> {
        options.validate()?;
        if options.internal_width() != self.width || options.internal_height() != self.height {
            return Err(RenderError::invalid(
                "frame size must match the page session",
            ));
        }
        if options.supersample != self.base_options.supersample {
            return Err(RenderError::invalid(
                "frame supersample must match the page session",
            ));
        }

        let camera = Camera::new(&self.bounds, options)?;
        let (desired_pages, missing_pages) = self.prepare_pages(&camera, options)?;
        let gpu_camera =
            super::camera_uniform_for_bounds_with_origin(&self.bounds, &camera, self.frame_origin)?;
        self.context
            .queue
            .write_buffer(&self.camera_buffer, 0, bytemuck::bytes_of(&gpu_camera));

        let device = &self.context.device;
        let queue = &self.context.queue;
        backend::clear_targets(
            device,
            queue,
            &self.targets.color_view,
            &self.targets.depth_view,
            options.background,
        );

        let forward = camera.forward();
        let mut visible_quads = 0u64;
        type PageDraw<'b> = (
            &'b wgpu::Buffer,
            [(u32, u32); instance::FACE_GROUP_COUNT],
            usize,
        );
        let mut page_draws: Vec<PageDraw<'_>> = Vec::new();
        let mut drawn_pages = 0u64;

        for (origin, page) in &self.pages {
            let Some(buffer) = &page.buffer else {
                continue;
            };
            if !page_visible(*origin, &camera, self.width, self.height) {
                continue;
            }
            let mut ranges = [(0u32, 0u32); instance::FACE_GROUP_COUNT];
            let mut count = 0;
            for (group, &(first, range_count)) in page.ranges.iter().enumerate() {
                if range_count == 0 || !instance::face_visible(group, forward) {
                    continue;
                }
                ranges[count] = (first, range_count);
                count += 1;
                visible_quads = visible_quads.saturating_add(u64::from(range_count));
            }
            if count == 0 {
                continue;
            }
            page_draws.push((buffer, ranges, count));
            drawn_pages += 1;
        }

        if !page_draws.is_empty() {
            let batches: Vec<backend::InstanceBatch<'_>> = page_draws
                .iter()
                .map(|(buffer, ranges, count)| backend::InstanceBatch {
                    buffer,
                    ranges: &ranges[..*count],
                })
                .collect();
            backend::draw_instance_batches(
                device,
                queue,
                &self.targets.color_view,
                &self.targets.depth_view,
                &self.context.instance_pipeline,
                self.atlas.bind_group(options.texture_filter),
                &self.camera_bind_group,
                &batches,
            );
        }
        if let Some(message) = backend::take_error(&self.context.errors) {
            atlas::clear_cache();
            return Err(RenderError::gpu(format!("GPU page draw failed: {message}")));
        }

        Ok(RenderStatistics {
            width: options.width,
            height: options.height,
            supersample: options.supersample,
            internal_width: self.width,
            internal_height: self.height,
            triangles: visible_quads.saturating_mul(2),
            opaque_triangles: visible_quads.saturating_mul(2),
            visible_quads,
            drawn_regions: drawn_pages,
            total_regions: desired_pages as u64,
            resident_pages: self.pages.len() as u64,
            loaded_pages: self.loaded_pages,
            evicted_pages: self.evicted_pages,
            missing_pages,
            backend_used: crate::RenderBackend::Gpu,
            ..Default::default()
        })
    }

    fn prepare_pages(
        &mut self,
        camera: &Camera,
        options: &RenderOptions,
    ) -> Result<(usize, u64), RenderError> {
        let desired = self.desired_pages(camera, options);
        let desired_set: std::collections::BTreeSet<[i32; 3]> = desired.iter().copied().collect();
        let stale: Vec<[i32; 3]> = self
            .pages
            .keys()
            .filter(|origin| !desired_set.contains(*origin))
            .copied()
            .collect();
        for origin in stale {
            self.evict_page(origin);
        }

        let mut loaded_this_frame = 0;
        for origin in &desired {
            if self.pages.contains_key(origin) {
                continue;
            }
            if loaded_this_frame >= self.pages_per_frame || self.pages.len() >= self.max_pages {
                break;
            }
            let page = self
                .mesher
                .build_page(*origin)
                .map_err(|error| RenderError::invalid(format!("page mesh failed: {error}")))?;
            let (quads, ranges) = encode_page(&page, options, self.frame_origin);
            let bytes = quads.len() as u64 * std::mem::size_of::<instance::GpuQuad>() as u64;
            if self.bytes.saturating_add(bytes) > self.max_bytes {
                continue;
            }
            let buffer =
                if quads.is_empty() {
                    None
                } else {
                    Some(self.context.device.create_buffer_init(
                        &wgpu::util::BufferInitDescriptor {
                            label: Some("blockscope page instances"),
                            contents: bytemuck::cast_slice(&quads),
                            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                        },
                    ))
                };
            self.pages.insert(
                *origin,
                CachedPage {
                    buffer,
                    ranges,
                    bytes,
                },
            );
            self.bytes = self.bytes.saturating_add(bytes);
            self.loaded_pages += 1;
            loaded_this_frame += 1;
        }

        let missing = desired.len().saturating_sub(self.pages.len()) as u64;
        Ok((desired.len(), missing))
    }

    fn desired_pages(&self, camera: &Camera, options: &RenderOptions) -> Vec<[i32; 3]> {
        let target = options.camera_target.unwrap_or([
            (self.bounds.min[0] as f64 + self.bounds.max_exclusive[0] as f64) * 0.5,
            (self.bounds.min[1] as f64 + self.bounds.max_exclusive[1] as f64) * 0.5,
            (self.bounds.min[2] as f64 + self.bounds.max_exclusive[2] as f64) * 0.5,
        ]);
        let mut candidates: Vec<([i32; 3], f64)> = self
            .all_pages
            .iter()
            .filter(|origin| page_visible(**origin, camera, self.width, self.height))
            .map(|origin| {
                let center = [
                    origin[0] as f64 + 8.0,
                    origin[1] as f64 + 8.0,
                    origin[2] as f64 + 8.0,
                ];
                let dx = center[0] - target[0];
                let dy = center[1] - target[1];
                let dz = center[2] - target[2];
                (*origin, dx * dx + dy * dy + dz * dz)
            })
            .collect();
        candidates.sort_by(|left, right| {
            left.1
                .total_cmp(&right.1)
                .then_with(|| left.0.cmp(&right.0))
        });
        candidates.into_iter().map(|(origin, _)| origin).collect()
    }

    fn evict_page(&mut self, origin: [i32; 3]) {
        if let Some(page) = self.pages.remove(&origin) {
            self.bytes = self.bytes.saturating_sub(page.bytes);
            self.evicted_pages += 1;
        }
    }

    fn readback_inner(&self, options: &RenderOptions) -> Result<(Vec<u8>, u64, u64), RenderError> {
        let device = &self.context.device;
        let queue = &self.context.queue;
        let readback_started = Instant::now();
        let mut resolve_us = 0;
        let rgba = backend::read_back(
            device,
            queue,
            &self.targets.color,
            &self.readback_buffer,
            self.width,
            self.height,
            self.row_stride,
            |readback| {
                let resolve_started = Instant::now();
                let rgba = resolve::resolve(
                    readback,
                    self.row_stride as usize,
                    self.width,
                    options.width,
                    options.height,
                    options.supersample,
                    worker_count(options.threads, options.height as usize),
                );
                resolve_us = elapsed_us(resolve_started);
                rgba
            },
        )
        .map_err(GpuFailure::into_error)?;
        let readback_us = elapsed_us(readback_started).saturating_sub(resolve_us);
        Ok((rgba, readback_us, resolve_us))
    }
}

fn elapsed_us(started: Instant) -> u64 {
    u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX)
}

fn page_visible(origin: [i32; 3], camera: &Camera, width: u32, height: u32) -> bool {
    let min = [
        origin[0] - PAGE_MARGIN,
        origin[1] - PAGE_MARGIN,
        origin[2] - PAGE_MARGIN,
    ];
    let max = [
        origin[0] + 16 + PAGE_MARGIN,
        origin[1] + 16 + PAGE_MARGIN,
        origin[2] + 16 + PAGE_MARGIN,
    ];
    let mut min_x = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for x in [min[0] as f64, max[0] as f64] {
        for y in [min[1] as f64, max[1] as f64] {
            for z in [min[2] as f64, max[2] as f64] {
                let point = camera.project([x, y, z]);
                min_x = min_x.min(point[0]);
                max_x = max_x.max(point[0]);
                min_y = min_y.min(point[1]);
                max_y = max_y.max(point[1]);
            }
        }
    }
    max_x >= 0.0 && min_x <= f64::from(width) && max_y >= 0.0 && min_y <= f64::from(height)
}

fn encode_page(
    page: &MeshPage,
    options: &RenderOptions,
    frame_origin: [i32; 3],
) -> (
    Vec<instance::GpuQuad>,
    [(u32, u32); instance::FACE_GROUP_COUNT],
) {
    let mut scratch = Vec::new();
    instance::encode_page(page, None, options, frame_origin, &mut scratch);
    let mut groups: [Vec<instance::GpuQuad>; instance::FACE_GROUP_COUNT] =
        std::array::from_fn(|_| Vec::new());
    for quad in scratch {
        groups[instance::face_group(quad)].push(quad);
    }
    let mut quads = Vec::new();
    let mut ranges = [(0u32, 0u32); instance::FACE_GROUP_COUNT];
    for (group, mut group_quads) in groups.into_iter().enumerate() {
        let start = quads.len() as u32;
        quads.append(&mut group_quads);
        ranges[group] = (start, quads.len() as u32 - start);
    }
    (quads, ranges)
}
