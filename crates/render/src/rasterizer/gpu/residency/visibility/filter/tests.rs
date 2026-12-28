use super::*;
use crate::rasterizer::gpu::{GpuFailure, backend};
use wgpu::util::DeviceExt;

// Distinct page offsets, repeated styles with different AO, signed grid
// coordinates and a second texture bank must survive lossless expansion.
#[test]
fn shared_records_decode_exactly_with_and_without_coverage() {
    use super::super::store::Palette;
    let context = match backend::shared_context() {
        Ok(c) => c,
        Err(GpuFailure::Unavailable(_)) => return,
        Err(e) => panic!("{}", e.into_error()),
    };
    let device = &context.device;
    let limits = device.limits();
    if limits.max_compute_invocations_per_workgroup < 256
        || limits.max_compute_workgroup_size_x < 256
        || limits.max_compute_workgroup_storage_size < MASK_BYTES
        || limits.max_storage_buffers_per_shader_stage < 5
        || !context
            .adapter
            .get_downlevel_capabilities()
            .flags
            .contains(wgpu::DownlevelFlags::COMPUTE_SHADERS)
    {
        return;
    }
    let init = |bytes: &[u8], usage| {
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: bytes,
            usage,
        })
    };
    let pipeline = super::super::compute(
        device,
        include_str!("../../../shaders/residency_filter.wgsl"),
        "filter_records",
    );
    let storage = wgpu::BufferUsages::STORAGE;
    let camera = init(
        bytemuck::cast_slice(&[
            [1.0f32, 0., 0., 1.],
            [0., 1., 0., 0.],
            [0., 0., 1., 0.],
            [0.; 4],
            [9., 7., -4., 40.],
        ]),
        wgpu::BufferUsages::UNIFORM,
    );
    let blocks = init(bytemuck::cast_slice(&[[0.15f32, 0.]; 20]), storage);
    let mut rows = vec![[0u32; 4]; 65536 + 4];
    rows[65537] = [10.0f32.to_bits(); 4];
    let mut palette = Palette::new(&rows, 32);
    let a = [
        0xfffe, 0, 0x80ff1122, 0x7fff8888, 0x100010, 0xac551101, 0x01000302, 0x000cfff1,
    ];
    let b = [0xfffe0000, 0xfffc, a[2], a[3], a[4], a[5], 0x00030201, a[7]];
    let c = [
        0, 0x81230001, 0xffff0003, 0xff429137, 0x3f123456, 0x0000e454,
    ];
    let packed = [
        palette.compact(a).unwrap(),
        palette.compact(b).unwrap(),
        palette.indexed(c, 1).unwrap(),
    ];
    assert_eq!(palette.rows.len(), rows.len() + 4);
    let rows = init(bytemuck::cast_slice(&palette.rows), storage);
    let source = init(bytemuck::cast_slice(&packed), storage);
    let tasks = [
        Task {
            first: 0,
            count: 2,
            output: 2,
            bank: COMPACT,
            origin: [0.; 3],
            base: 16,
        },
        Task {
            first: 2,
            count: 1,
            output: 6,
            bank: 65536,
            origin: [0.; 3],
            base: 3,
        },
    ];
    let mut args = vec![0; 16];
    args[4] = 1;
    args.extend_from_slice(bytemuck::cast_slice(&tasks));
    let jobs = init(&args, storage | wgpu::BufferUsages::COPY_DST);
    let output = super::super::buffer(
        device,
        "expanded records",
        192,
        wgpu::BufferUsages::COPY_SRC,
    );
    let readback = backend::create_readback_buffer(device, 192);
    let inputs = bind(
        device,
        &pipeline.get_bind_group_layout(0),
        &[
            entry(0, &camera),
            entry(1, &blocks),
            entry(2, &source),
            entry(3, &rows),
            entry(4, &jobs),
            entry(5, &output),
        ],
    );
    for (limit, survivors) in [(-1.0f32, 1), (1.0, 0)] {
        context.queue.write_buffer(&jobs, 0, &limit.to_ne_bytes());
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &inputs, &[]);
            pass.dispatch_workgroups(2, 1, 1);
        }
        encoder.copy_buffer_to_buffer(&output, 0, &readback, 0, 192);
        context.queue.submit(Some(encoder.finish()));
        backend::map_readback(device, &readback, 192, |bytes| {
            let words: &[u32] = bytemuck::cast_slice(bytes);
            assert_eq!(&words[..10], &[6, 2, 0, 16, 2, 6, survivors, 0, 0, 6]);
            assert_eq!(&words[16..24], &a);
            assert_eq!(&words[24..32], &b);
            if survivors != 0 {
                assert_eq!(&words[36..42], &c);
            }
        })
        .map_err(GpuFailure::into_error)
        .unwrap();
    }
}

// Read back the indirect commands and records, not just the survivor count:
// transparent surfaces in particular must retain the original blend order.
#[test]
fn compaction_keeps_ties_holes_and_prefix_depth_across_workgroups() {
    let context = match backend::shared_context() {
        Ok(c) => c,
        Err(GpuFailure::Unavailable(_)) => return,
        Err(e) => panic!("{}", e.into_error()),
    };
    let device = &context.device;
    let limits = device.limits();
    if limits.max_compute_invocations_per_workgroup < 256
        || limits.max_compute_workgroup_size_x < 256
        || limits.max_compute_workgroup_storage_size < MASK_BYTES
        || limits.max_storage_buffers_per_shader_stage < 5
        || !context
            .adapter
            .get_downlevel_capabilities()
            .flags
            .contains(wgpu::DownlevelFlags::COMPUTE_SHADERS)
    {
        return;
    }
    let pipeline = super::super::compute(
        device,
        include_str!("../../../shaders/residency_filter.wgsl"),
        "filter_records",
    );
    let init = |bytes: &[u8], usage| {
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: bytes,
            usage,
        })
    };
    let storage = wgpu::BufferUsages::STORAGE;
    let camera = init(
        bytemuck::cast_slice(&[
            [1.0f32, 0., 0., 1.],
            [0., 1., 0., 0.],
            [0., 0., 1., 0.],
            [0.; 4],
            [9., 7., -4., 40.],
        ]),
        wgpu::BufferUsages::UNIFORM,
    );
    // Pixel (4,3) is covered, (6,3) is an opening. The blocker arrives
    // later, so a depth of 0.175 can still affect an intervening admission.
    let mut blocks = [[0.1f32, 0.2]; 20];
    blocks[8] = [1., 0.];
    let blocks = init(bytemuck::cast_slice(&blocks), storage);
    let rows = init(&[0; 16], storage);
    let count = RECORDS + 17;
    const LAST: u32 = RECORDS - 1;
    const END: u32 = RECORDS + 16;
    let records: Vec<[u32; 8]> = (0..count)
        .map(|id| {
            let (x, z) = match id {
                0 | 31 | 32 | 511 | 1023 | LAST => (0, 0),
                255 | 256 | 1024 | RECORDS => (0, 48),
                512 | END => (32, 160),
                _ => (0, 160),
            };
            [x, z, id, !id, 1 | (1 << 16), 0, 0, 4 << 16]
        })
        .collect();
    let source = init(bytemuck::cast_slice(&records), storage);
    let mut jobs = vec![0; 16];
    let tasks = [
        Task {
            first: 0,
            count: RECORDS,
            output: 2,
            bank: COMPACT,
            origin: [0.; 3],
            base: 0,
        },
        Task {
            first: RECORDS,
            count: 17,
            output: RECORDS + 2,
            bank: COMPACT,
            origin: [0.; 3],
            base: 0,
        },
    ];
    jobs.extend_from_slice(bytemuck::cast_slice(&tasks));
    let jobs = init(&jobs, storage | wgpu::BufferUsages::COPY_DST);
    let size = u64::from(count + 2) * 32;
    let output = super::super::buffer(
        device,
        "compacted records",
        size,
        wgpu::BufferUsages::COPY_SRC,
    );
    let readback = backend::create_readback_buffer(device, size);
    let inputs = bind(
        device,
        &pipeline.get_bind_group_layout(0),
        &[
            entry(0, &camera),
            entry(1, &blocks),
            entry(2, &source),
            entry(3, &rows),
            entry(4, &jobs),
            entry(5, &output),
        ],
    );
    for (limit, first, second) in [
        (
            0.0f32,
            &[0, 31, 32, 255, 256, 511, 512, 1023, 1024, LAST][..],
            &[RECORDS, END][..],
        ),
        (0.2, &[0, 31, 32, 511, 512, 1023, LAST][..], &[END][..]),
    ] {
        context.queue.write_buffer(&jobs, 0, &limit.to_ne_bytes());
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &inputs, &[]);
            pass.dispatch_workgroups(2, 1, 1);
        }
        encoder.copy_buffer_to_buffer(&output, 0, &readback, 0, size);
        context.queue.submit(Some(encoder.finish()));
        backend::map_readback(device, &readback, size, |bytes| {
            let words: &[u32] = bytemuck::cast_slice(bytes);
            for (i, ids) in [first, second].into_iter().enumerate() {
                let offset = tasks[i].output;
                assert_eq!(
                    &words[i * 5..i * 5 + 5],
                    &[6, ids.len() as u32, 0, 0, offset]
                );
                for (j, &id) in ids.iter().enumerate() {
                    let at = (offset as usize + j) * 8;
                    assert_eq!(&words[at..at + 8], &records[id as usize]);
                }
            }
        })
        .map_err(GpuFailure::into_error)
        .unwrap();
    }
}
