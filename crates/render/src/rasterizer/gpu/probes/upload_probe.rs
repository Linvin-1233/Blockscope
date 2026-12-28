//! Measurement-only transfer costs. Nothing here is reachable from a draw path.
//!
//! Run one route at a time; the tests share the process-wide GPU context and
//! must not overlap:
//!
//! ```text
//! cargo test --release -p blockscope-render --features gpu --lib upload_probe -- \
//!     --ignored --nocapture --test-threads=1
//! ```
//!
//! Three routes, never mixed inside one measurement:
//!
//! * `transfer_costs` — the reference: single-threaded `write_buffer_with`
//!   staging, with and without the production backlog wait, plus one 720p
//!   depth readback.
//! * `host_visible_copy_costs` — route A: geometry already in `MAP_WRITE`
//!   buffers, uploaded with `copy_buffer_to_buffer` and no CPU copy per frame.
//!   A mapped buffer cannot be used by the GPU, so each chunk is filled and
//!   unmapped before any copy is submitted; the fill and unmap costs are
//!   reported separately from the per-frame copy.
//! * `parallel_staging_costs` — route B: `N` threads staging into disjoint
//!   destination regions. `Queue` is `Send + Sync`, but whether concurrent
//!   `write_buffer_with` calls scale is exactly what this measures.
//!
//! Every route uses the same 1 GiB volume, the same 8 MiB window and the same
//! device, and reports repeated runs rather than a best case. Throughput here
//! is not a frame time; a route only matters if it moves a complete frame.

use super::backend;
use std::sync::Barrier;
use std::time::Instant;

const WINDOW: u64 = 8 << 20;
const TOTAL: u64 = 1 << 30;
/// Integrity passes read every byte back, so they use a smaller volume.
const VERIFY_TOTAL: u64 = 256 << 20;
const REPEATS: usize = 5;
const WIDTH: u32 = 1280;
const HEIGHT: u32 = 720;
const PROBES: usize = 13;
const PATTERNS: usize = 4;

pub(super) fn wait(device: &wgpu::Device) {
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("GPU wait failed");
}

pub(super) fn median(values: &[u64]) -> u64 {
    let mut sorted = values.to_vec();
    sorted.sort_unstable();
    sorted[sorted.len() / 2]
}

pub(super) fn spread(values: &[u64]) -> String {
    format!(
        "min={} p50={} max={}",
        values.iter().copied().min().unwrap_or(0),
        median(values),
        values.iter().copied().max().unwrap_or(0)
    )
}

/// `PATTERNS` distinct window-sized blocks. A verification compares whole
/// windows, so a misplaced or cross-thread copy is visible.
fn patterns() -> Vec<Vec<u8>> {
    (0..PATTERNS)
        .map(|index| {
            let block: Vec<u8> = (0..4096u32)
                .map(|i| (index as u32).wrapping_mul(31).wrapping_add(i) as u8)
                .collect();
            let mut window = Vec::with_capacity(WINDOW as usize);
            while window.len() < WINDOW as usize {
                window.extend_from_slice(&block);
            }
            window.truncate(WINDOW as usize);
            window
        })
        .collect()
}

/// Copy a GPU buffer back to the host, blocking until it is mapped.
fn read_back(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    source: &wgpu::Buffer,
    bytes: u64,
) -> Vec<u8> {
    let target = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("upload probe verification"),
        size: bytes,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("upload probe verification"),
    });
    encoder.copy_buffer_to_buffer(source, 0, &target, 0, bytes);
    queue.submit(Some(encoder.finish()));
    let slice = target.slice(..);
    let (sender, receiver) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |result| {
        let _ = sender.send(result);
    });
    wait(device);
    receiver.recv().expect("callback").expect("map");
    let data = {
        let view = slice.get_mapped_range().expect("view");
        view.to_vec()
    };
    target.unmap();
    data
}

/// Every window in `bytes` must equal `patterns[pattern_of(window)]`.
fn verify_windows(bytes: &[u8], pattern_of: impl Fn(usize) -> usize, patterns: &[Vec<u8>]) -> bool {
    let window = WINDOW as usize;
    (0..bytes.len() / window).all(|index| {
        let start = index * window;
        bytes[start..start + window] == patterns[pattern_of(index)][..]
    })
}

/// Stage `TOTAL` bytes in `WINDOW` slices, submitting after each one. With
/// `throttle` the run also waits every fourth window, as the stream buffer's
/// backlog rule does.
fn host_to_device(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    buffer: &wgpu::Buffer,
    source: &[u8],
    throttle: bool,
) -> (u64, u64, u64) {
    let windows = TOTAL / WINDOW;
    let started = Instant::now();
    let mut copy_us = 0;
    let mut wait_us = 0;
    for index in 0..windows {
        let copy_started = Instant::now();
        {
            let mut view = queue
                .write_buffer_with(
                    buffer,
                    0,
                    wgpu::BufferSize::new(WINDOW).expect("nonempty window"),
                )
                .expect("staging allocation failed");
            view.copy_from_slice(source);
        }
        copy_us += copy_started.elapsed().as_micros() as u64;
        queue.submit([]);
        if throttle && (index + 1) % 4 == 0 {
            let wait_started = Instant::now();
            wait(device);
            wait_us += wait_started.elapsed().as_micros() as u64;
        }
    }
    wait(device);
    (started.elapsed().as_micros() as u64, copy_us, wait_us)
}

#[test]
#[ignore = "measurement only"]
fn transfer_costs() {
    let Ok(context) = backend::shared_context() else {
        eprintln!("no hardware adapter; nothing measured");
        return;
    };
    let device = &context.device;
    let queue = &context.queue;
    let patterns = patterns();

    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("upload probe window"),
        size: WINDOW,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });

    // One untimed pass so the first measurement does not pay buffer creation.
    host_to_device(device, queue, &buffer, &patterns[0], false);

    for throttle in [false, true] {
        let mut totals = Vec::with_capacity(REPEATS);
        let mut copies = Vec::with_capacity(REPEATS);
        let mut waits = Vec::with_capacity(REPEATS);
        for _ in 0..REPEATS {
            let (total_us, copy_us, wait_us) =
                host_to_device(device, queue, &buffer, &patterns[0], throttle);
            totals.push(total_us);
            copies.push(copy_us);
            waits.push(wait_us);
        }
        let gib = TOTAL as f64 / (1u64 << 30) as f64;
        eprintln!(
            "reference write_buffer_with throttle={throttle} repeats={REPEATS} total_us[{}] staging_copy_us[{}] backlog_wait_us[{}] gib_per_s_p50={:.3}",
            spread(&totals),
            spread(&copies),
            spread(&waits),
            gib / (median(&totals) as f64 / 1e6)
        );
    }

    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("upload probe depth"),
        size: wgpu::Extent3d {
            width: WIDTH,
            height: HEIGHT,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: backend::DEPTH_FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let row_stride = WIDTH * 4;
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("upload probe readback"),
        size: u64::from(row_stride) * u64::from(HEIGHT),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut samples = Vec::with_capacity(PROBES);
    for _ in 0..PROBES {
        let started = Instant::now();
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("upload probe readback"),
        });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row_stride),
                    rows_per_image: Some(HEIGHT),
                },
            },
            wgpu::Extent3d {
                width: WIDTH,
                height: HEIGHT,
                depth_or_array_layers: 1,
            },
        );
        queue.submit(Some(encoder.finish()));
        let slice = readback.slice(..);
        let (sender, receiver) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = sender.send(result);
        });
        wait(device);
        receiver.recv().expect("readback callback").expect("map");
        drop(slice.get_mapped_range().expect("mapped view"));
        readback.unmap();
        samples.push(started.elapsed().as_micros() as u64);
    }
    samples.sort_unstable();
    eprintln!(
        "depth_readback bytes={} probes={PROBES} p50_us={} max_us={}",
        u64::from(row_stride) * u64::from(HEIGHT),
        samples[PROBES / 2],
        samples[PROBES - 1]
    );
}

/// Route A. Geometry lives in `MAP_WRITE | COPY_SRC` buffers, so a frame's
/// upload is a buffer-to-buffer copy with no CPU work.
#[test]
#[ignore = "measurement only"]
fn host_visible_copy_costs() {
    let Ok(context) = backend::shared_context() else {
        eprintln!("no hardware adapter; nothing measured");
        return;
    };
    let device = &context.device;
    let queue = &context.queue;
    let patterns = patterns();
    let max_buffer = device.limits().max_buffer_size;
    eprintln!("route_a limits max_buffer_size={max_buffer}");

    let destination = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("route a window"),
        size: WINDOW,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });

    for chunk in [32u64 << 20, 128u64 << 20] {
        if chunk > max_buffer || chunk % WINDOW != 0 {
            eprintln!("route_a chunk_bytes={chunk} skipped: outside device limits");
            continue;
        }
        let windows_per_chunk = chunk / WINDOW;
        let chunks: Vec<_> = (0..TOTAL / chunk)
            .map(|_| {
                device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("route a host geometry"),
                    size: chunk,
                    usage: wgpu::BufferUsages::MAP_WRITE | wgpu::BufferUsages::COPY_SRC,
                    mapped_at_creation: true,
                })
            })
            .collect();

        // A mapped buffer cannot be used by the GPU, so every chunk is filled
        // and unmapped before any copy is submitted.
        let fill_started = Instant::now();
        for (index, buffer) in chunks.iter().enumerate() {
            let mut view = buffer.slice(..).get_mapped_range_mut().expect("mapped");
            for window in 0..windows_per_chunk {
                let global = index as u64 * windows_per_chunk + window;
                view.slice((window * WINDOW) as usize..((window + 1) * WINDOW) as usize)
                    .copy_from_slice(&patterns[(global % PATTERNS as u64) as usize]);
            }
            drop(view);
        }
        let fill_us = fill_started.elapsed().as_micros() as u64;
        let unmap_started = Instant::now();
        for buffer in &chunks {
            buffer.unmap();
        }
        let unmap_us = unmap_started.elapsed().as_micros() as u64;

        // Integrity: copy every window of the first chunks into distinct
        // regions and read them all back.
        let verify_chunks = (VERIFY_TOTAL / chunk).max(1) as usize;
        let verify_bytes = VERIFY_TOTAL.min(chunk * verify_chunks as u64);
        let verify_target = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("route a verification"),
            size: verify_bytes,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("route a verification"),
        });
        for window in 0..verify_bytes / WINDOW {
            let source = &chunks[(window / windows_per_chunk) as usize];
            encoder.copy_buffer_to_buffer(
                source,
                (window % windows_per_chunk) * WINDOW,
                &verify_target,
                window * WINDOW,
                WINDOW,
            );
        }
        queue.submit(Some(encoder.finish()));
        let read = read_back(device, queue, &verify_target, verify_bytes);
        let intact = verify_windows(
            &read,
            |window| ((window as u64) % PATTERNS as u64) as usize,
            &patterns,
        );

        for throttle in [false, true] {
            let mut totals = Vec::with_capacity(REPEATS);
            let mut encodes = Vec::with_capacity(REPEATS);
            let mut waits = Vec::with_capacity(REPEATS);
            for _ in 0..REPEATS {
                let started = Instant::now();
                let mut encode_us = 0;
                let mut wait_us = 0;
                for window in 0..TOTAL / WINDOW {
                    let encode_started = Instant::now();
                    let mut encoder =
                        device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                            label: Some("route a window copy"),
                        });
                    encoder.copy_buffer_to_buffer(
                        &chunks[(window / windows_per_chunk) as usize],
                        (window % windows_per_chunk) * WINDOW,
                        &destination,
                        0,
                        WINDOW,
                    );
                    queue.submit(Some(encoder.finish()));
                    encode_us += encode_started.elapsed().as_micros() as u64;
                    if throttle && (window + 1) % 4 == 0 {
                        let wait_started = Instant::now();
                        wait(device);
                        wait_us += wait_started.elapsed().as_micros() as u64;
                    }
                }
                let drain_started = Instant::now();
                wait(device);
                wait_us += drain_started.elapsed().as_micros() as u64;
                totals.push(started.elapsed().as_micros() as u64);
                encodes.push(encode_us);
                waits.push(wait_us);
            }
            let gib = TOTAL as f64 / (1u64 << 30) as f64;
            eprintln!(
                "route_a chunk_bytes={chunk} throttle={throttle} repeats={REPEATS} intact={intact} prep_fill_us={fill_us} prep_unmap_us={unmap_us} total_us[{}] cpu_encode_us[{}] gpu_wait_us[{}] gib_per_s_p50={:.3}",
                spread(&totals),
                spread(&encodes),
                spread(&waits),
                gib / (median(&totals) as f64 / 1e6)
            );
        }
    }
}

/// The windows one thread owns. The remainder is spread over the first
/// threads, so every window is written exactly once at any thread count.
fn windows_for(thread: usize, threads: usize, total: usize) -> std::ops::Range<usize> {
    let base = total / threads;
    let remainder = total % threads;
    let start = thread * base + thread.min(remainder);
    start..start + base + usize::from(thread < remainder)
}

/// One parallel staging pass. With `distinct_regions` every window lands in
/// its own destination region (integrity); otherwise each thread reuses its
/// own region, as a streaming window would. Returns per-thread copy time.
fn parallel_pass(
    queue: &wgpu::Queue,
    destination: &wgpu::Buffer,
    patterns: &[Vec<u8>],
    threads: usize,
    total_windows: usize,
    distinct_regions: bool,
) -> Vec<u64> {
    let barrier = Barrier::new(threads);
    std::thread::scope(|scope| {
        let handles: Vec<_> = (0..threads)
            .map(|thread| {
                let barrier = &barrier;
                scope.spawn(move || {
                    barrier.wait();
                    let mut copy_us = 0;
                    for window in windows_for(thread, threads, total_windows) {
                        let offset = if distinct_regions {
                            window as u64 * WINDOW
                        } else {
                            thread as u64 * WINDOW
                        };
                        let copy_started = Instant::now();
                        {
                            let mut view = queue
                                .write_buffer_with(
                                    destination,
                                    offset,
                                    wgpu::BufferSize::new(WINDOW).expect("nonempty window"),
                                )
                                .expect("staging allocation failed");
                            view.copy_from_slice(&patterns[window % PATTERNS]);
                        }
                        copy_us += copy_started.elapsed().as_micros() as u64;
                        queue.submit([]);
                    }
                    copy_us
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|handle| handle.join().expect("staging thread"))
            .collect()
    })
}

/// Route B. `threads` threads stage into disjoint regions of one destination.
#[test]
#[ignore = "measurement only"]
fn parallel_staging_costs() {
    let Ok(context) = backend::shared_context() else {
        eprintln!("no hardware adapter; nothing measured");
        return;
    };
    let device = &context.device;
    let queue = &context.queue;
    let patterns = patterns();
    let total_windows = (TOTAL / WINDOW) as usize;
    let verify_windows_count = (VERIFY_TOTAL / WINDOW) as usize;

    for threads in [1usize, 2, 4, 6] {
        let destination = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("route b window"),
            size: WINDOW * threads as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        // Integrity: every window lands in its own region, then all of it is
        // read back and compared.
        let verify_target = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("route b verification"),
            size: VERIFY_TOTAL,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        parallel_pass(
            queue,
            &verify_target,
            &patterns,
            threads,
            verify_windows_count,
            true,
        );
        wait(device);
        let read = read_back(device, queue, &verify_target, VERIFY_TOTAL);
        let intact = verify_windows(&read, |window| window % PATTERNS, &patterns);

        // One untimed pass so the first measurement does not pay warm-up costs.
        parallel_pass(
            queue,
            &destination,
            &patterns,
            threads,
            total_windows,
            false,
        );
        wait(device);

        let mut totals = Vec::with_capacity(REPEATS);
        let mut copies = Vec::with_capacity(REPEATS);
        let mut slowest = Vec::with_capacity(REPEATS);
        let mut drains = Vec::with_capacity(REPEATS);
        for _ in 0..REPEATS {
            let started = Instant::now();
            let per_thread = parallel_pass(
                queue,
                &destination,
                &patterns,
                threads,
                total_windows,
                false,
            );
            let drain_started = Instant::now();
            wait(device);
            drains.push(drain_started.elapsed().as_micros() as u64);
            totals.push(started.elapsed().as_micros() as u64);
            copies.push(per_thread.iter().sum());
            slowest.push(per_thread.iter().copied().max().unwrap_or(0));
        }
        let gib = TOTAL as f64 / (1u64 << 30) as f64;
        eprintln!(
            "route_b threads={threads} repeats={REPEATS} windows={total_windows} intact={intact} total_us[{}] cpu_copy_sum_us[{}] cpu_copy_slowest_thread_us[{}] gpu_wait_us[{}] gib_per_s_p50={:.3}",
            spread(&totals),
            spread(&copies),
            spread(&slowest),
            spread(&drains),
            gib / (median(&totals) as f64 / 1e6)
        );
    }
}
