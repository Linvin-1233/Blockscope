// Numeric geometry from user-supplied 26.2 baked layers; not visually reviewed.
use super::super::primitive::{Cube, Part};

pub(in crate::block_entity) const BELL: &[Part] = &[Part {
    name: "bell_body",
    pivot: [8.0, 12.0, 8.0],
    rotation: [-0.0, 0.0, -0.0],
    scale: [1.0, 1.0, 1.0],
    cubes: &[Cube {
        from: [5.0, 11.0, 5.0],
        to: [11.0, 18.0, 11.0],
        uv: [0.0, 0.0],
        inflate: 0.0,
        mirror: false,
    }],
    children: &[Part {
        name: "bell_base",
        pivot: [0.0, 24.0, 0.0],
        rotation: [-0.0, 0.0, -0.0],
        scale: [1.0, 1.0, 1.0],
        cubes: &[Cube {
            from: [4.0, 18.0, 4.0],
            to: [12.0, 20.0, 12.0],
            uv: [0.0, 13.0],
            inflate: 0.0,
            mirror: false,
        }],
        children: &[],
    }],
}];

pub(in crate::block_entity) const BANNER: &[Part] = &[
    Part {
        name: "bar",
        pivot: [0.0, 24.0, 0.0],
        rotation: [-0.0, 0.0, -0.0],
        scale: [1.0, 1.0, 1.0],
        cubes: &[Cube {
            from: [-10.0, 66.0, -1.0],
            to: [10.0, 68.0, 1.0],
            uv: [0.0, 42.0],
            inflate: 0.0,
            mirror: false,
        }],
        children: &[],
    },
    Part {
        name: "pole",
        pivot: [0.0, 24.0, 0.0],
        rotation: [-0.0, 0.0, -0.0],
        scale: [1.0, 1.0, 1.0],
        cubes: &[Cube {
            from: [-1.0, 24.0, -1.0],
            to: [1.0, 66.0, 1.0],
            uv: [44.0, 0.0],
            inflate: 0.0,
            mirror: false,
        }],
        children: &[],
    },
];

pub(in crate::block_entity) const BANNER_FLAG: &[Part] = &[Part {
    name: "flag",
    pivot: [0.0, 68.0, 0.0],
    rotation: [-0.0, 0.0, -0.0],
    scale: [1.0, 1.0, 1.0],
    cubes: &[Cube {
        from: [-10.0, 28.0, -2.0],
        to: [10.0, 68.0, -1.0],
        uv: [0.0, 0.0],
        inflate: 0.0,
        mirror: false,
    }],
    children: &[],
}];

pub(in crate::block_entity) const WALL_BANNER: &[Part] = &[Part {
    name: "bar",
    pivot: [0.0, 24.0, 0.0],
    rotation: [-0.0, 0.0, -0.0],
    scale: [1.0, 1.0, 1.0],
    cubes: &[Cube {
        from: [-10.0, 42.5, 9.5],
        to: [10.0, 44.5, 11.5],
        uv: [0.0, 42.0],
        inflate: 0.0,
        mirror: false,
    }],
    children: &[],
}];

pub(in crate::block_entity) const WALL_BANNER_FLAG: &[Part] = &[Part {
    name: "flag",
    pivot: [0.0, 44.5, 10.5],
    rotation: [-0.0, 0.0, -0.0],
    scale: [1.0, 1.0, 1.0],
    cubes: &[Cube {
        from: [-10.0, 4.5, 8.5],
        to: [10.0, 44.5, 9.5],
        uv: [0.0, 0.0],
        inflate: 0.0,
        mirror: false,
    }],
    children: &[],
}];

pub(in crate::block_entity) const BOOK: &[Part] = &[
    Part {
        name: "flip_page1",
        pivot: [0.0, 24.0, 0.0],
        rotation: [-0.0, 0.0, -0.0],
        scale: [1.0, 1.0, 1.0],
        cubes: &[Cube {
            from: [0.0, 20.0, 0.0],
            to: [5.0, 28.0, 0.005],
            uv: [24.0, 10.0],
            inflate: 0.0,
            mirror: false,
        }],
        children: &[],
    },
    Part {
        name: "flip_page2",
        pivot: [0.0, 24.0, 0.0],
        rotation: [-0.0, 0.0, -0.0],
        scale: [1.0, 1.0, 1.0],
        cubes: &[Cube {
            from: [0.0, 20.0, 0.0],
            to: [5.0, 28.0, 0.005],
            uv: [24.0, 10.0],
            inflate: 0.0,
            mirror: false,
        }],
        children: &[],
    },
    Part {
        name: "left_lid",
        pivot: [0.0, 24.0, -1.0],
        rotation: [-0.0, 0.0, -0.0],
        scale: [1.0, 1.0, 1.0],
        cubes: &[Cube {
            from: [-6.0, 19.0, -1.005],
            to: [0.0, 29.0, -1.0],
            uv: [0.0, 0.0],
            inflate: 0.0,
            mirror: false,
        }],
        children: &[],
    },
    Part {
        name: "left_pages",
        pivot: [0.0, 24.0, 0.0],
        rotation: [-0.0, 0.0, -0.0],
        scale: [1.0, 1.0, 1.0],
        cubes: &[Cube {
            from: [0.0, 20.0, -0.99],
            to: [5.0, 28.0, 0.01],
            uv: [0.0, 10.0],
            inflate: 0.0,
            mirror: false,
        }],
        children: &[],
    },
    Part {
        name: "right_lid",
        pivot: [0.0, 24.0, 1.0],
        rotation: [-0.0, 0.0, -0.0],
        scale: [1.0, 1.0, 1.0],
        cubes: &[Cube {
            from: [0.0, 19.0, 0.995],
            to: [6.0, 29.0, 1.0],
            uv: [16.0, 0.0],
            inflate: 0.0,
            mirror: false,
        }],
        children: &[],
    },
    Part {
        name: "right_pages",
        pivot: [0.0, 24.0, 0.0],
        rotation: [-0.0, 0.0, -0.0],
        scale: [1.0, 1.0, 1.0],
        cubes: &[Cube {
            from: [0.0, 20.0, -0.01],
            to: [5.0, 28.0, 0.99],
            uv: [12.0, 10.0],
            inflate: 0.0,
            mirror: false,
        }],
        children: &[],
    },
    Part {
        name: "seam",
        pivot: [0.0, 24.0, 0.0],
        rotation: [-0.0, 90.000_01, -0.0],
        scale: [1.0, 1.0, 1.0],
        cubes: &[Cube {
            from: [-1.0, 19.0, 0.0],
            to: [1.0, 29.0, 0.005],
            uv: [12.0, 0.0],
            inflate: 0.0,
            mirror: false,
        }],
        children: &[],
    },
];
