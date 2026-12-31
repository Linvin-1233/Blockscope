#[derive(Clone, Copy, PartialEq)]
pub(super) enum Layers {
    Entities,
    Bounded,
    Short,
    Stacked,
    Standard,
    Deep,
    Instanced,
    Rows,
    OpaqueRows,
}

impl Layers {
    pub(super) fn predict(scene: &blockscope_scene::Scene, details: bool) -> Option<Self> {
        if !details {
            Some(if stacked(scene) {
                Self::Stacked
            } else {
                Self::Short
            })
        } else if scene.statistics.entities >= 1_000_000 {
            Some(Self::Instanced)
        } else if scene.statistics.entities + scene.statistics.block_entities >= 8192 {
            Some(Self::Deep)
        } else {
            None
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
        } else if !overview && !counted(&data[4..7], data[header + 64] != 0, details) {
            Layers::Bounded
        } else if !details || data[header + 61] == 0 {
            if details && !sparse && data[8..header - 1].iter().all(|&cell| cell == 0) {
                Layers::Entities
            } else if !overview && !sparse && data[4..7].iter().sum::<u32>() <= 1024 {
                if !details && data[header + 64] == 2 {
                    Layers::Stacked
                } else {
                    Layers::Short
                }
            } else {
                Layers::Standard
            }
        } else if data[header + 63] != 0 {
            Layers::Instanced
        } else {
            Layers::Deep
        }
    }

    pub(super) fn slot(self, sparse: bool, details: bool) -> usize {
        match self {
            Self::Bounded => 4,
            Self::Short => 5 + usize::from(details),
            Self::Entities => 7,
            Self::Stacked => 8,
            Self::Deep => 9,
            Self::Instanced => 10,
            Self::Rows => 11,
            Self::OpaqueRows => 12,
            _ => usize::from(sparse) * 2 + usize::from(details),
        }
    }

    pub(super) fn deep(self) -> bool {
        matches!(self, Self::Deep | Self::Instanced)
    }
}

// A cost hint only: reserve a rolling sort window when glass and water
// occupy at least one eighth of the volume. Texture alpha is still sampled.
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

// Without a translucent hit the dense DDA crosses each plane at most once.
// Even with the four-unit endpoint allowance this fits the first (free)
// quantum of every pixel, independently of resolution and texture samples.
fn counted(size: &[u32], replay: bool, details: bool) -> bool {
    details || replay || size.iter().sum::<u32>() + 4 >= 128
}

#[test]
fn navigation_counts_only_when_the_static_bound_is_insufficient() {
    assert!(!counted(&[40, 40, 40], false, false));
    assert!(counted(&[40, 40, 40], true, false));
    assert!(counted(&[40, 40, 40], false, true));
    assert!(counted(&[3, 3, 1538], true, false));
    let mut data = [0; 81];
    data[4..8].copy_from_slice(&[2, 2, 2, 7]);
    data[8] = 1;
    assert!(Layers::select(&data, 16, false, false) == Layers::Bounded);
    data[80] = 1;
    assert!(Layers::select(&data, 16, false, false) == Layers::Short);
    // A dense stack can retire sorted layers while walking the grid. A
    // supplemental face or a long grid still requires the general replay.
    data[80] = 2;
    assert!(Layers::select(&data, 16, false, false) != Layers::Short);
    assert!(Layers::select(&data, 16, false, true) == Layers::Short);
    data[6] = 1538;
    assert!(Layers::select(&data, 16, false, false) == Layers::Standard);
}
