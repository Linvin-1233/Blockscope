use super::{BlockStateKey, MaterialSet, MaterialSnapshot, Scene};

impl MaterialSet {
    /// Resolve palette slots referenced by packed blocks and states independently
    /// referenced by entity payloads.
    pub fn snapshot_for_scene(
        &self,
        scene: &Scene,
        entity_states: impl IntoIterator<Item = BlockStateKey>,
    ) -> MaterialSnapshot {
        let states = scene
            .regions
            .iter()
            .flat_map(|region| region.used_palette().map(|(_, state)| state));
        self.snapshot(states.cloned().chain(entity_states))
    }
}
