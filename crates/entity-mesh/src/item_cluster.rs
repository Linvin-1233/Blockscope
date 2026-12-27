pub(crate) fn copy_count(count: u32) -> usize {
    match count {
        0..=1 => 1,
        2..=16 => 2,
        17..=32 => 3,
        33..=48 => 4,
        _ => 5,
    }
}

// The depth-based renderers measure the model after its ground transform.
pub(crate) fn depth_stack_step(depth: f32) -> Option<f32> {
    (depth <= 1.0 / 16.0).then_some(depth * 1.5)
}

pub(crate) fn first_z(copies: usize, flat_step: Option<f32>) -> f32 {
    -flat_step.unwrap_or(0.0) * (copies - 1) as f32 / 2.0
}

pub(crate) fn seeded_stack_offsets(
    items: &ItemSnapshot,
    stack: &ItemStack,
    context: &ItemRenderContext,
    version: i32,
    depth: f32,
) -> Option<impl Iterator<Item = [f64; 3]> + use<>> {
    let seed = items.stack_cluster_seed(stack, version)?;
    let flat_step = if uses_baked_stack_clusters(version) {
        items.baked_stack_step(stack, version, context)?
    } else {
        depth_stack_step(depth)
    };
    Some(seeded_offsets(seed, copy_count(stack.count), flat_step))
}

fn seeded_offsets(
    seed: i32,
    copies: usize,
    flat_step: Option<f32>,
) -> impl Iterator<Item = [f64; 3]> {
    // All verified renderers use the legacy Java RandomSource (48-bit LCG).
    const MULTIPLIER: u64 = 0x5DEECE66D;
    const MASK: u64 = (1 << 48) - 1;
    let mut state = (seed as i64 as u64 ^ MULTIPLIER) & MASK;
    let mut jitter = move || {
        state = state.wrapping_mul(MULTIPLIER).wrapping_add(11) & MASK;
        let random = (state >> 24) as f32 / (1 << 24) as f32;
        (random * 2.0 - 1.0) * 0.15
    };
    let mut z = first_z(copies, flat_step);
    (0..copies).map(move |copy| {
        let offset = match (copy, flat_step) {
            (0, _) => [0.0, 0.0, z],
            (_, Some(_)) => [jitter() * 0.5, jitter() * 0.5, z],
            (_, None) => [jitter(), jitter(), jitter()],
        };
        z += flat_step.unwrap_or(0.0);
        offset.map(f64::from)
    })
}
use blockscope_item::{ItemRenderContext, ItemSnapshot, ItemStack, uses_baked_stack_clusters};
