use super::budget::Budget;
use super::index::{Grid, Pos};
use blockscope_mesh::{BlockCatalog, BlockModel, MeshError};
use blockscope_scene::Scene;

#[derive(Clone, Copy)]
enum Footprint {
    Extends(Pos, Pos),
    OutOfRange,
}

impl Footprint {
    // The caller has already validated every vertex. Starting with the owner
    // cell keeps exact boundary vertices (0 and 16) in that cell.
    fn outside_cell(model: &BlockModel) -> Option<Self> {
        let mut min = [0.0_f32; 3];
        let mut max = [16.0_f32; 3];
        for p in model.quads.iter().flat_map(|q| &q.vertices) {
            for a in 0..3 {
                min[a] = min[a].min(p[a]);
                max[a] = max[a].max(p[a]);
            }
        }
        if min == [0.0; 3] && max == [16.0; 3] {
            return None;
        }
        let lo = min.map(|v| f64::from(v) / 16.0);
        let hi = max.map(|v| f64::from(v) / 16.0);
        if lo.iter().chain(&hi).any(|v| v.abs() >= f64::from(i32::MAX)) {
            // An unused palette member must not fail the render.
            return Some(Self::OutOfRange);
        }
        Some(Self::Extends(
            lo.map(|v| v.floor() as i32),
            hi.map(|v| v.ceil() as i32 - 1),
        ))
    }
}

pub(super) fn index_overhangs(
    grid: &mut Grid,
    scene: &Scene,
    catalog: &dyn BlockCatalog,
    max_pages: usize,
    budget: &mut Budget,
) -> Result<(), MeshError> {
    // Region/palette iteration is already sorted by the grid's state key.
    // Store only exceptions, and discard them as soon as the index is built.
    let mut entries = Vec::new();
    for (r, region) in scene.regions.iter().enumerate() {
        for (s, state) in region.palette.iter().enumerate() {
            if let Some(span) = Footprint::outside_cell(&catalog.resolve(state).model) {
                budget.push(&mut entries, ([r, s], span))?;
            }
        }
    }
    if !entries.is_empty() {
        grid.add_overhangs(max_pages, budget, |state| {
            let key = state.map(|v| v as usize);
            match entries.binary_search_by_key(&key, |(key, _)| *key) {
                Err(_) => Ok(([0; 3], [0; 3])),
                Ok(i) => match entries[i].1 {
                    Footprint::Extends(lo, hi) => Ok((lo, hi)),
                    Footprint::OutOfRange => {
                        Err(MeshError::coordinate("DDA model footprint overflow"))
                    }
                },
            }
        })?;
    }
    budget.release(entries.capacity() * size_of::<([usize; 2], Footprint)>());
    Ok(())
}
