#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Layers {
    Dense,
    Standard,
    Mixed,
    Rows,
    OpaqueRows,
}

impl Layers {
    pub(super) fn layout(sparse: bool, details: bool) -> Self {
        if details {
            Self::Mixed
        } else if sparse {
            Self::Standard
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
        } else {
            Self::layout(sparse, details)
        }
    }

    pub(super) fn slot(self, sparse: bool) -> usize {
        match self {
            Self::Dense => 0,
            Self::Standard => 1,
            Self::Mixed => 2 + usize::from(sparse),
            Self::Rows => 4,
            Self::OpaqueRows => 5,
        }
    }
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
