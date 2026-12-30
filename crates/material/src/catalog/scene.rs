use super::{BlockStateKey, MaterialDiagnostics, MaterialSet, MaterialSnapshot, Scene, TextureSet};

impl MaterialSet {
    /// Clear pack-derived state between preparations while keeping the opened
    /// sources and the static color fallback.
    pub fn clear_cached_assets(&mut self) {
        *self.textures.get_mut() = TextureSet::for_source(&self.source);
        self.blockstates.get_mut().clear();
        self.models.get_mut().clear();
        self.shared.get_mut().clear();
        self.resolved.get_mut().clear();
        *self.diagnostics.get_mut() = MaterialDiagnostics::default();
    }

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
