use blockscope_parallel::Workers;
use blockscope_scene::{BlockStateKey, Region, Scene};

/// One bit per 4³ brick, in 16³ chunks. Empty arrays represent whole-region
/// bounds, including repeated inputs that must never be expanded.
#[derive(Default)]
pub struct Occupancy {
    pub occupied: Vec<u64>,
    pub protruding: Vec<u64>,
}

impl Occupancy {
    pub fn build(
        scene: &Scene,
        workers: &Workers,
        protrudes: impl Fn(&BlockStateKey) -> bool + Sync,
    ) -> Vec<Self> {
        workers.map(scene.regions.iter().collect(), |_, r| {
            Self::build_region(r, workers, &protrudes)
        })
    }

    pub fn build_region(
        r: &Region,
        workers: &Workers,
        protrudes: impl Fn(&BlockStateKey) -> bool,
    ) -> Self {
        if r.states.word_pattern().1 > 1 || r.used_palette().len() <= 1 {
            return Self::default();
        }
        let sparse = r.used_palette().any(|(_, s)| s.is_air());
        let mut flags = vec![0u8; r.palette.len()];
        let mut needed = 0;
        for (slot, s) in r.used_palette() {
            flags[slot] = u8::from(sparse && !s.is_air()) | (u8::from(protrudes(s)) << 1);
            needed |= flags[slot];
        }
        if needed == 0 {
            return Self::default();
        }
        let [w, h, d] = r.size.map(|n| (n as usize).div_ceil(16));
        let len = w * d * h;
        let mut out = Self {
            occupied: vec![0; if needed & 1 != 0 { len } else { 0 }],
            protruding: vec![0; if needed & 2 != 0 { len } else { 0 }],
        };
        // Entire XZ layers own disjoint output words, even if a packed
        // input word crosses the layer boundary.
        let mut a = out.occupied.as_mut_slice();
        let mut b = out.protruding.as_mut_slice();
        let mut layers = Vec::with_capacity(h);
        for y in 0..h {
            let (air, rest) = a.split_at_mut(a.len().min(w * d));
            a = rest;
            let (pad, rest) = b.split_at_mut(b.len().min(w * d));
            b = rest;
            layers.push((y, air, pad));
        }
        workers.for_each_mut(&mut layers, |(y, air, pad)| {
            scan(r, &flags, *y, air, pad);
        });
        out
    }
}

fn scan(r: &Region, flags: &[u8], layer: usize, air: &mut [u64], pad: &mut [u64]) {
    let [w, _, d] = r.size.map(|n| n as usize);
    let bits = r.states.bits() as usize;
    let mut next = layer * 16 * w * d;
    let end = (next + 16 * w * d).min(r.volume() as usize);
    let words = r.states.word_pattern().0;
    let first = next * bits / 64;
    for (offset, &value) in words[first..(end * bits).div_ceil(64)].iter().enumerate() {
        if value == 0 && flags[0] == 0 {
            continue;
        }
        let word = first + offset;
        let mut i = next.max(word * 64 / bits);
        next = ((word + 1) * 64).div_ceil(bits).min(end);
        while i < next {
            let x = i % w;
            let z = i / w % d;
            let y = i / w / d;
            let idx = x / 16 + w.div_ceil(16) * (z / 16);
            let bit = 1 << ((x & 15) / 4 + (z & 12) + (y & 12) * 4);
            let last = next.min(i + (4 - x % 4).min(w - x));
            let mut need = u8::from(!air.is_empty() && air[idx] & bit == 0)
                | (u8::from(!pad.is_empty() && pad[idx] & bit == 0) << 1);
            while need != 0 && i < last {
                let hit = flags[r.states.get(i as u64) as usize] & need;
                if hit & 1 != 0 {
                    air[idx] |= bit;
                }
                if hit & 2 != 0 {
                    pad[idx] |= bit;
                }
                need ^= hit;
                i += 1;
            }
            i = last;
        }
    }
}
