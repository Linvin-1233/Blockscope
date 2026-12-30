use crate::BlockStateKey;
use crate::Region;
use crate::error::{SceneError, SceneErrorCode};
use std::collections::BTreeMap;

fn palette_counts(region: &Region) -> Result<Vec<u64>, SceneError> {
    let states = &region.states;
    let len = region.palette.len();
    fn count(len: usize, values: impl Iterator<Item = u32>) -> Result<Vec<u64>, SceneError> {
        let mut counts = vec![0u64; len];
        for value in values {
            let index = usize::try_from(value).map_err(|_| {
                SceneError::new(
                    SceneErrorCode::StatisticsOverflow,
                    "palette index does not fit in usize",
                )
            })?;
            let slot = counts.get_mut(index).ok_or_else(|| {
                SceneError::new(
                    SceneErrorCode::StatisticsOverflow,
                    "palette index outside region palette",
                )
            })?;
            *slot = slot.checked_add(1).ok_or_else(|| {
                SceneError::new(SceneErrorCode::StatisticsOverflow, "block count overflow")
            })?;
        }
        Ok(counts)
    }
    if states.bits() == 2 && len <= 4 {
        let mut bins = [0u64; 4];
        let words = (states.volume() / 32) as usize;
        let (pattern, repeats) = states.word_pattern();
        for &word in &pattern[..words.min(pattern.len())] {
            // The even bits are 32 independent low bits. Move the high
            // bits alongside them to count each two-bit value in parallel.
            const LOW: u64 = 0x5555_5555_5555_5555;
            let lo = word as u64 & LOW;
            let hi = (word as u64 >> 1) & LOW;
            bins[1] += u64::from((lo & !hi).count_ones());
            bins[2] += u64::from((hi & !lo).count_ones());
            bins[3] += u64::from((hi & lo).count_ones());
        }
        if repeats > 1 {
            for bin in &mut bins {
                *bin *= repeats as u64;
            }
        }
        for i in words as u64 * 32..states.volume() {
            bins[states.get(i) as usize] += 1;
        }
        bins[0] = states.volume() - bins[1..].iter().sum::<u64>();
        if bins[len..].iter().any(|&n| n != 0) {
            return Err(SceneError::new(
                SceneErrorCode::StatisticsOverflow,
                "palette index outside region palette",
            ));
        }
        return Ok(bins[..len].to_vec());
    }
    // Up to eight private histograms (4 MiB total), merged in input order.
    if !cfg!(target_arch = "wasm32") && states.volume() >= 1 << 24 && len <= 65536 {
        let workers = crate::worker_count(0, 8);
        let chunk = states.volume().div_ceil(workers as u64);
        return std::thread::scope(|scope| {
            let mut tasks = Vec::new();
            for i in 0..workers as u64 {
                let range = i * chunk..((i + 1) * chunk).min(states.volume());
                tasks.push(scope.spawn(move || count(len, range.map(|i| states.get(i)))));
            }
            let mut totals = vec![0u64; len];
            for task in tasks {
                for (total, n) in totals.iter_mut().zip(task.join().unwrap()?) {
                    *total += n;
                }
            }
            Ok(totals)
        });
    }
    count(len, states.iter())
}

/// Material statistics computed directly from canonical block states.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BlockStatistics {
    pub volume: u64,
    pub air: u64,
    pub non_air: u64,
    pub blocks: BTreeMap<BlockStateKey, u64>,
    pub block_entities: u64,
    pub entities: u64,
    pub pending_block_ticks: u64,
    pub pending_fluid_ticks: u64,
}

impl BlockStatistics {
    pub fn from_regions(regions: &[Region]) -> Result<Self, SceneError> {
        let mut statistics = Self::default();

        for region in regions {
            let counts = palette_counts(region)?;

            statistics.volume = statistics
                .volume
                .checked_add(region.states.volume())
                .ok_or_else(|| {
                    SceneError::new(SceneErrorCode::StatisticsOverflow, "total volume overflow")
                })?;

            region.states.cache_used_ids(&counts);
            for (id, state) in region.used_palette() {
                let count = counts[id];
                if state.is_air() {
                    statistics.air = statistics.air.checked_add(count).ok_or_else(|| {
                        SceneError::new(SceneErrorCode::StatisticsOverflow, "air count overflow")
                    })?;
                }

                let entry = statistics.blocks.entry(state.clone()).or_insert(0);
                *entry = entry.checked_add(count).ok_or_else(|| {
                    SceneError::new(
                        SceneErrorCode::StatisticsOverflow,
                        "block state count overflow",
                    )
                })?;
            }

            statistics.block_entities = statistics
                .block_entities
                .checked_add(region.block_entities.len() as u64)
                .ok_or_else(|| {
                    SceneError::new(
                        SceneErrorCode::StatisticsOverflow,
                        "block entity count overflow",
                    )
                })?;
            statistics.entities = statistics
                .entities
                .checked_add(region.entities.len() as u64)
                .ok_or_else(|| {
                    SceneError::new(SceneErrorCode::StatisticsOverflow, "entity count overflow")
                })?;
            statistics.pending_block_ticks = statistics
                .pending_block_ticks
                .checked_add(region.pending_block_tick_count as u64)
                .ok_or_else(|| {
                    SceneError::new(
                        SceneErrorCode::StatisticsOverflow,
                        "block tick count overflow",
                    )
                })?;
            statistics.pending_fluid_ticks = statistics
                .pending_fluid_ticks
                .checked_add(region.pending_fluid_tick_count as u64)
                .ok_or_else(|| {
                    SceneError::new(
                        SceneErrorCode::StatisticsOverflow,
                        "fluid tick count overflow",
                    )
                })?;
        }

        statistics.non_air = statistics
            .volume
            .checked_sub(statistics.air)
            .ok_or_else(|| {
                SceneError::new(
                    SceneErrorCode::StatisticsOverflow,
                    "air count exceeds total volume",
                )
            })?;

        Ok(statistics)
    }
}
