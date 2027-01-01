#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Layers {
    Entities,
    Bounded,
    Short,
    Stacked,
    Standard,
    Deep,
    Rows,
    OpaqueRows,
}

impl Layers {
    pub(super) fn predict(scene: &blockscope_scene::Scene, details: bool) -> Self {
        if details && scene.statistics.non_air == 0 {
            Self::Entities
        } else if !details && stacked(scene) {
            Self::Stacked
        } else {
            Self::Short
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
            Self::Rows => 11,
            Self::OpaqueRows => 12,
            _ => usize::from(sparse) * 2 + usize::from(details),
        }
    }

    pub(super) fn deep(self) -> bool {
        self == Self::Deep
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
