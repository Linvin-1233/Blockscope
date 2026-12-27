// Numeric geometry from user-supplied 26.2 baked layers; not visually reviewed.
use super::super::primitive::{Cube, Part};

pub(in crate::block_entity) const SKELETON: &[Part] = &[Part {
    name: "head",
    pivot: [0.0, 24.0, 0.0],
    rotation: [-0.0, 0.0, -0.0],
    scale: [1.0, 1.0, 1.0],
    cubes: &[Cube {
        from: [-4.0, 24.0, -4.0],
        to: [4.0, 32.0, 4.0],
        uv: [0.0, 0.0],
        inflate: 0.0,
        mirror: false,
    }],
    children: &[],
}];

pub(in crate::block_entity) const ZOMBIE: &[Part] = &[Part {
    name: "head",
    pivot: [0.0, 24.0, 0.0],
    rotation: [-0.0, 0.0, -0.0],
    scale: [1.0, 1.0, 1.0],
    cubes: &[Cube {
        from: [-4.0, 24.0, -4.0],
        to: [4.0, 32.0, 4.0],
        uv: [0.0, 0.0],
        inflate: 0.0,
        mirror: false,
    }],
    children: &[Part {
        name: "hat",
        pivot: [0.0, 24.0, 0.0],
        rotation: [-0.0, 0.0, -0.0],
        scale: [1.0, 1.0, 1.0],
        cubes: &[Cube {
            from: [-4.0, 24.0, -4.0],
            to: [4.0, 32.0, 4.0],
            uv: [32.0, 0.0],
            inflate: 0.25,
            mirror: false,
        }],
        children: &[],
    }],
}];

pub(in crate::block_entity) const CREEPER: &[Part] = &[Part {
    name: "head",
    pivot: [0.0, 24.0, 0.0],
    rotation: [-0.0, 0.0, -0.0],
    scale: [1.0, 1.0, 1.0],
    cubes: &[Cube {
        from: [-4.0, 24.0, -4.0],
        to: [4.0, 32.0, 4.0],
        uv: [0.0, 0.0],
        inflate: 0.0,
        mirror: false,
    }],
    children: &[],
}];

pub(in crate::block_entity) const PLAYER: &[Part] = &[Part {
    name: "head",
    pivot: [0.0, 24.0, 0.0],
    rotation: [-0.0, 0.0, -0.0],
    scale: [1.0, 1.0, 1.0],
    cubes: &[Cube {
        from: [-4.0, 24.0, -4.0],
        to: [4.0, 32.0, 4.0],
        uv: [0.0, 0.0],
        inflate: 0.0,
        mirror: false,
    }],
    children: &[Part {
        name: "hat",
        pivot: [0.0, 24.0, 0.0],
        rotation: [-0.0, 0.0, -0.0],
        scale: [1.0, 1.0, 1.0],
        cubes: &[Cube {
            from: [-4.0, 24.0, -4.0],
            to: [4.0, 32.0, 4.0],
            uv: [32.0, 0.0],
            inflate: 0.25,
            mirror: false,
        }],
        children: &[],
    }],
}];

pub(in crate::block_entity) const PIGLIN: &[Part] = &[Part {
    name: "head",
    pivot: [0.0, 24.0, 0.0],
    rotation: [-0.0, 0.0, -0.0],
    scale: [1.0, 1.0, 1.0],
    cubes: &[
        Cube {
            from: [-5.0, 24.0, -4.0],
            to: [5.0, 32.0, 4.0],
            uv: [0.0, 0.0],
            inflate: 0.0,
            mirror: false,
        },
        Cube {
            from: [-2.0, 24.0, -5.0],
            to: [2.0, 28.0, -4.0],
            uv: [31.0, 1.0],
            inflate: 0.0,
            mirror: false,
        },
        Cube {
            from: [2.0, 24.0, -5.0],
            to: [3.0, 26.0, -4.0],
            uv: [2.0, 4.0],
            inflate: 0.0,
            mirror: false,
        },
        Cube {
            from: [-3.0, 24.0, -5.0],
            to: [-2.0, 26.0, -4.0],
            uv: [2.0, 0.0],
            inflate: 0.0,
            mirror: false,
        },
    ],
    children: &[
        Part {
            name: "left_ear",
            pivot: [4.5, 30.0, 0.0],
            rotation: [-0.0, 0.0, 30.000001],
            scale: [1.0, 1.0, 1.0],
            cubes: &[Cube {
                from: [4.5, 25.0, -2.0],
                to: [5.5, 30.0, 2.0],
                uv: [51.0, 6.0],
                inflate: 0.0,
                mirror: false,
            }],
            children: &[],
        },
        Part {
            name: "right_ear",
            pivot: [-4.5, 30.0, 0.0],
            rotation: [-0.0, 0.0, -30.000001],
            scale: [1.0, 1.0, 1.0],
            cubes: &[Cube {
                from: [-5.5, 25.0, -2.0],
                to: [-4.5, 30.0, 2.0],
                uv: [39.0, 6.0],
                inflate: 0.0,
                mirror: false,
            }],
            children: &[],
        },
    ],
}];

pub(in crate::block_entity) const DRAGON: &[Part] = &[Part {
    name: "head",
    pivot: [0.0, 29.99, 0.0],
    rotation: [-0.0, 0.0, -0.0],
    scale: [0.75, 0.75, 0.75],
    cubes: &[
        Cube {
            from: [-6.0, 25.99, -24.0],
            to: [6.0, 30.99, -8.0],
            uv: [176.0, 44.0],
            inflate: 0.0,
            mirror: false,
        },
        Cube {
            from: [-8.0, 21.99, -10.0],
            to: [8.0, 37.99, 6.0],
            uv: [112.0, 30.0],
            inflate: 0.0,
            mirror: false,
        },
        Cube {
            from: [-5.0, 37.99, -4.0],
            to: [-3.0, 41.99, 2.0],
            uv: [0.0, 0.0],
            inflate: 0.0,
            mirror: true,
        },
        Cube {
            from: [-5.0, 30.99, -22.0],
            to: [-3.0, 32.99, -18.0],
            uv: [112.0, 0.0],
            inflate: 0.0,
            mirror: true,
        },
        Cube {
            from: [3.0, 37.99, -4.0],
            to: [5.0, 41.99, 2.0],
            uv: [0.0, 0.0],
            inflate: 0.0,
            mirror: false,
        },
        Cube {
            from: [3.0, 30.99, -22.0],
            to: [5.0, 32.99, -18.0],
            uv: [112.0, 0.0],
            inflate: 0.0,
            mirror: false,
        },
    ],
    children: &[Part {
        name: "jaw",
        pivot: [0.0, 25.99, -8.0],
        rotation: [-0.0, 0.0, -0.0],
        scale: [1.0, 1.0, 1.0],
        cubes: &[Cube {
            from: [-6.0, 21.99, -24.0],
            to: [6.0, 25.99, -8.0],
            uv: [176.0, 65.0],
            inflate: 0.0,
            mirror: false,
        }],
        children: &[],
    }],
}];
