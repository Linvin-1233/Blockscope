use super::{BlockStateKey, EndPortalSurface, MaterialSet, MaterialSnapshot, Scene};

impl MaterialSet {
    /// Resolve scene palettes and entity payloads without probing portal assets
    /// for palette entries unused by the packed blocks.
    pub fn snapshot_for_scene(
        &self,
        scene: &Scene,
        entity_states: impl IntoIterator<Item = BlockStateKey>,
    ) -> MaterialSnapshot {
        let palette = scene.regions.iter().flat_map(|region| &region.palette);
        let states = palette.filter(|state| {
            EndPortalSurface::from_state(state).is_none()
                || scene.statistics.blocks.contains_key(*state)
        });
        self.snapshot(states.cloned().chain(entity_states))
    }
}
