// Numeric geometry from user-supplied 26.2 baked layers; not visually reviewed.
use super::super::primitive::{Cube, Part};

pub(in crate::block_entity) const SHULKER: &[Part] = &[
    Part {
        name: "base",
        pivot: [0.0, 0.0, 0.0],
        rotation: [-0.0, 0.0, -0.0],
        scale: [1.0, 1.0, 1.0],
        cubes: &[Cube {
            from: [-8.0, 0.0, -8.0],
            to: [8.0, 8.0, 8.0],
            uv: [0.0, 28.0],
            inflate: 0.0,
            mirror: false,
        }],
        children: &[],
    },
    Part {
        name: "lid",
        pivot: [0.0, 0.0, 0.0],
        rotation: [-0.0, 0.0, -0.0],
        scale: [1.0, 1.0, 1.0],
        cubes: &[Cube {
            from: [-8.0, 4.0, -8.0],
            to: [8.0, 16.0, 8.0],
            uv: [0.0, 0.0],
            inflate: 0.0,
            mirror: false,
        }],
        children: &[],
    },
];

pub(in crate::block_entity) const POT_BASE: &[Part] = &[
    Part {
        name: "bottom",
        pivot: [1.0, 24.0, 1.0],
        rotation: [-0.0, 0.0, -0.0],
        scale: [1.0, 1.0, 1.0],
        cubes: &[Cube {
            from: [1.0, 24.0, 1.0],
            to: [15.0, 24.0, 15.0],
            uv: [-14.0, 13.0],
            inflate: 0.0,
            mirror: false,
        }],
        children: &[],
    },
    Part {
        name: "neck",
        pivot: [0.0, -13.0, 16.0],
        rotation: [-180.000003, 0.0, -0.0],
        scale: [1.0, 1.0, 1.0],
        cubes: &[
            Cube {
                from: [4.0, -33.0, 20.0],
                to: [12.0, -30.0, 28.0],
                uv: [0.0, 0.0],
                inflate: -0.1,
                mirror: false,
            },
            Cube {
                from: [5.0, -34.0, 21.0],
                to: [11.0, -33.0, 27.0],
                uv: [0.0, 5.0],
                inflate: 0.2,
                mirror: false,
            },
        ],
        children: &[],
    },
    Part {
        name: "top",
        pivot: [1.0, 8.0, 1.0],
        rotation: [-0.0, 0.0, -0.0],
        scale: [1.0, 1.0, 1.0],
        cubes: &[Cube {
            from: [1.0, 8.0, 1.0],
            to: [15.0, 8.0, 15.0],
            uv: [-14.0, 13.0],
            inflate: 0.0,
            mirror: false,
        }],
        children: &[],
    },
];

pub(in crate::block_entity) const POT_SIDES: &[Part] = &[
    Part {
        name: "back",
        pivot: [15.0, 8.0, 1.0],
        rotation: [-0.0, 0.0, -180.000003],
        scale: [1.0, 1.0, 1.0],
        cubes: &[Cube {
            from: [15.0, -8.0, 1.0],
            to: [29.0, 8.0, 1.0],
            uv: [1.0, 0.0],
            inflate: 0.0,
            mirror: false,
        }],
        children: &[],
    },
    Part {
        name: "front",
        pivot: [1.0, 8.0, 15.0],
        rotation: [-180.000003, 0.0, -0.0],
        scale: [1.0, 1.0, 1.0],
        cubes: &[Cube {
            from: [1.0, -8.0, 15.0],
            to: [15.0, 8.0, 15.0],
            uv: [1.0, 0.0],
            inflate: 0.0,
            mirror: false,
        }],
        children: &[],
    },
    Part {
        name: "left",
        pivot: [1.0, 8.0, 1.0],
        rotation: [-0.0, -90.000_01, -180.000003],
        scale: [1.0, 1.0, 1.0],
        cubes: &[Cube {
            from: [1.0, -8.0, 1.0],
            to: [15.0, 8.0, 1.0],
            uv: [1.0, 0.0],
            inflate: 0.0,
            mirror: false,
        }],
        children: &[],
    },
    Part {
        name: "right",
        pivot: [15.0, 8.0, 15.0],
        rotation: [-0.0, 90.000_01, -180.000003],
        scale: [1.0, 1.0, 1.0],
        cubes: &[Cube {
            from: [15.0, -8.0, 15.0],
            to: [29.0, 8.0, 15.0],
            uv: [1.0, 0.0],
            inflate: 0.0,
            mirror: false,
        }],
        children: &[],
    },
];
