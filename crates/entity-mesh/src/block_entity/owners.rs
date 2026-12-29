use super::{dispatch_state, supported, version};
use crate::EntityMeshError;
use blockscope_mesh::region_palette_id;
use blockscope_scene::Scene;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub(crate) struct BlockDetailOwners(Option<BTreeMap<[i64; 3], usize>>);

impl BlockDetailOwners {
    pub(crate) fn owns(&self, region: usize, position: [i64; 3]) -> bool {
        self.0
            .as_ref()
            .is_none_or(|owners| owners.get(&position) == Some(&region))
    }
}

pub(super) fn prepare(
    scene: &Scene,
    remaining_records: usize,
) -> Result<BlockDetailOwners, EntityMeshError> {
    let positions = scene.regions.iter().flat_map(|region| {
        let v = version(scene, region);
        region.block_entities.iter().filter_map(move |block| {
            match dispatch_state(region, block, v) {
                Ok(Some(state)) if supported(state, &block.data) => {
                    Some(Some(block.world_pos(region.origin)))
                }
                Err(_) => Some(None),
                _ => None,
            }
        })
    });
    block_detail_owners(scene, remaining_records, positions)
}

pub(crate) fn block_detail_owners(
    scene: &Scene,
    mut remaining_records: usize,
    positions: impl Iterator<Item = Option<[i64; 3]>>,
) -> Result<BlockDetailOwners, EntityMeshError> {
    if scene.regions.len() <= 1 {
        return Ok(BlockDetailOwners::default());
    }
    // Index only exact record positions. Removing resolved cells also keeps
    // overlapping earlier regions from revisiting positions they cannot own.
    let mut pending = BTreeMap::<_, BTreeMap<_, BTreeSet<_>>>::new();
    for position in positions {
        remaining_records = remaining_records
            .checked_sub(1)
            .ok_or_else(|| EntityMeshError::limit("block detail record limit exceeded"))?;
        if let Some([x, y, z]) = position {
            pending
                .entry(x)
                .or_default()
                .entry(y)
                .or_default()
                .insert(z);
        }
    }

    let mut owners = BTreeMap::new();
    for (index, region) in scene.regions.iter().enumerate().rev() {
        if pending.is_empty() {
            break;
        }
        let [min_x, min_y, min_z] = region.origin;
        let [max_x, max_y, max_z] =
            std::array::from_fn(|a| region.origin[a] + i64::from(region.size[a]));
        for _ in pending.extract_if(min_x..max_x, |&x, ys| {
            for _ in ys.extract_if(min_y..max_y, |&y, zs| {
                for z in zs.extract_if(min_z..max_z, |&z| {
                    region_palette_id(region, [x, y, z]).is_some()
                }) {
                    owners.insert([x, y, z], index);
                }
                zs.is_empty()
            }) {}
            ys.is_empty()
        }) {}
    }
    Ok(BlockDetailOwners(Some(owners)))
}
