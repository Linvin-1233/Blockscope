#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Layers {
    Dense,
    Stacked,
    Standard,
    Oversized,
    OpaqueDetails,
    Mixed,
    Rows,
    OpaqueRows,
    Cubes,
    Models,
    Projected,
    Sheets,
    CachedSheets,
    AffineSheets,
    SpanField,
    SolidClusters,
    MixedClusters,
    TiledClusters,
    SplitSolids,
    SplitTiles,
    TiledSolids,
}

pub(super) const APPLE_SILICON: bool = cfg!(all(target_vendor = "apple", target_arch = "aarch64"));

// Shared replay windows have one column per lane. Keep host dispatch,
// indirect replay and the WGSL workgroup size in sync.
pub(super) fn group(mode: Layers) -> [u32; 2] {
    if matches!(mode, Layers::Mixed | Layers::OpaqueDetails) && APPLE_SILICON {
        [8, 16]
    } else if matches!(mode, Layers::Mixed | Layers::Stacked) && !APPLE_SILICON {
        [8, 4]
    } else if mode == Layers::SpanField {
        [2, 32]
    } else if mode.sheets() || APPLE_SILICON {
        [4, 16]
    } else {
        [8, 8]
    }
}

impl Layers {
    pub(super) fn predict(scene: &blockscope_scene::Scene, details: bool) -> Option<Self> {
        if !details {
            // Dimensions alone cannot distinguish cubes, masked models and
            // general geometry. Don't compile a second shader on that guess.
            (stacked(scene) && scene.bounds.size().iter().sum::<u64>() + 6 <= 1024)
                .then_some(Self::SpanField)
        } else if super::super::clusters::Clusters::candidate(scene) {
            let glass =
                scene.statistics.blocks.keys().any(|state| {
                    state.name.ends_with("glass") || state.name.ends_with("glass_pane")
                });
            Some(if glass && scene.statistics.entities != 0 {
                Self::TiledClusters
            } else if glass {
                Self::MixedClusters
            } else {
                Self::TiledSolids
            })
        } else {
            None
        }
    }

    pub(super) fn affine(self) -> bool {
        matches!(self, Self::AffineSheets | Self::SpanField)
    }

    pub(super) fn cached_sheets(self) -> bool {
        self == Self::CachedSheets || self.affine()
    }

    pub(super) fn material_shader(self) -> &'static str {
        match self {
            Self::Models => include_str!("../shaders/drag_models.wgsl"),
            _ if self.clips() => include_str!("../shaders/drag_clips.wgsl"),
            _ if self.sheets() => concat!(
                include_str!("../shaders/drag_sheets.wgsl"),
                "\n",
                include_str!("../shaders/drag_strips.wgsl"),
                "\n",
                include_str!("../shaders/drag_spans.wgsl")
            ),
            _ => "",
        }
    }

    pub(super) fn sheets(self) -> bool {
        self == Self::Sheets || self.cached_sheets()
    }

    pub(super) fn projected(self) -> bool {
        self.sheets() || matches!(self, Self::Projected | Self::Models)
    }

    pub(super) fn replays(self) -> bool {
        self.sheets() || self.clips() || self == Self::Projected
    }

    pub(super) fn split(self) -> bool {
        matches!(
            self,
            Self::SplitSolids | Self::SplitTiles | Self::TiledSolids
        )
    }

    pub(super) fn tiled(self) -> bool {
        matches!(
            self,
            Self::TiledClusters | Self::SplitTiles | Self::TiledSolids
        )
    }

    pub(super) fn solids(self) -> bool {
        matches!(
            self,
            Self::SolidClusters | Self::SplitSolids | Self::TiledSolids
        )
    }

    pub(super) fn clips(self) -> bool {
        matches!(
            self,
            Self::MixedClusters | Self::TiledClusters | Self::SplitTiles
        )
    }

    pub(super) fn clustered(self) -> bool {
        self.clips() || self.solids()
    }

    pub(super) fn blocks(sparse: bool, stacked: bool) -> Self {
        if sparse {
            Self::Standard
        } else if stacked {
            Self::Stacked
        } else {
            Self::Dense
        }
    }

    pub(super) fn select(data: &[u32], header: usize, sparse: bool, details: bool) -> Self {
        let overview = data[7] == 0;
        if !overview && !details && data[header + 63] == super::super::rows::ROWS {
            if data[header + 64] == 0 {
                Self::OpaqueRows
            } else {
                Self::Rows
            }
        } else if overview {
            Self::Standard
        } else if details {
            if data[header + 46] == data[header + 47] {
                Self::OpaqueDetails
            } else {
                Self::Mixed
            }
        } else if data[header + 64] & 2 != 0 && data[header + 64] & 4 == 0 {
            Self::Oversized
        } else {
            Self::blocks(sparse, data[header + 64] & 4 != 0)
        }
    }

    pub(super) fn slot(self, sparse: bool) -> usize {
        match self {
            Self::Dense => 0,
            Self::Standard => 1,
            Self::Mixed => 2 + usize::from(sparse),
            Self::Rows => 4,
            Self::OpaqueRows => 5,
            Self::Stacked => 6,
            Self::OpaqueDetails => 7 + usize::from(sparse),
            Self::Oversized => 9 + usize::from(sparse),
            Self::Cubes => 11 + usize::from(sparse),
            Self::Models => 13,
            Self::Projected => 14,
            Self::Sheets => 15,
            Self::CachedSheets => 16,
            Self::SolidClusters => 17,
            Self::MixedClusters => 18,
            Self::TiledClusters => 19,
            Self::SplitSolids => 20,
            Self::SplitTiles => 21,
            Self::TiledSolids => 22,
            Self::AffineSheets => 23,
            Self::SpanField => 24,
        }
    }
}

// Retain the block-only rolling window heuristic independently of the
// replay and oversized-face flags used for visibility and ordering.
pub(in super::super) fn stacked(scene: &blockscope_scene::Scene) -> bool {
    scene
        .statistics
        .blocks
        .iter()
        .filter(|(state, _)| {
            state.name.ends_with("glass")
                || state.name.ends_with("glass_pane")
                || state.name == "minecraft:water"
        })
        .map(|(_, count)| count)
        .sum::<u64>()
        > scene.statistics.volume / 8
}

#[test]
fn dense_pipeline_is_independent_of_glass_and_occupied_cell_counts() {
    let mut data = [0; 81];
    data[4..8].copy_from_slice(&[2, 2, 2, 7]);
    for details in [false, true] {
        let initial = Layers::select(&data, 16, false, details);
        data[8] = 1;
        data[80] = 1;
        assert_eq!(Layers::select(&data, 16, false, details), initial);
        data[77] = 1;
        assert_eq!(Layers::select(&data, 16, false, details), initial);
        data[8] = 0;
        data[77] = 0;
        data[80] = 0;
    }
}

#[test]
fn cached_block_and_display_pipelines_keep_their_sort_capabilities() {
    let mut slots = std::collections::HashSet::new();
    for sparse in [false, true] {
        let mut data = [0; 81];
        data[7] = 7;
        // A second scene can reuse the device after the first has warmed
        // an ordinary block shader. Only the second has a spanning face.
        for flags in [1, 3] {
            data[80] = flags;
            let mode = Layers::select(&data, 16, sparse, false);
            assert!(
                slots.insert(mode.slot(sparse)),
                "aliased block shader: {mode:?}"
            );
        }
        // Equal BVH offsets mean no translucent displays.
        for end in [10, 20] {
            data[62] = 10;
            data[63] = end;
            let mode = Layers::select(&data, 16, sparse, true);
            assert!(
                slots.insert(mode.slot(sparse)),
                "aliased display shader: {mode:?}"
            );
        }
    }
}
