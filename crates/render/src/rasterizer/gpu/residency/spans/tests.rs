use super::*;

fn surface(tiles: &[u32], translucent: bool) -> Vec<u32> {
    let mut model = vec![0; 104 + tiles.len() * FACE_WORDS];
    model[19..31].fill((1 << tiles.len()) - 1);
    for (i, &id) in tiles.iter().enumerate() {
        let face = &mut model[104 + i * FACE_WORDS..];
        face[16] = id | (u32::from(translucent) << 17) | ((i as u32 % 6 + 1) << 18);
        face[17] = 0.75f32.to_bits();
    }
    model
}

#[test]
fn shared_faces_keep_both_tiles_visibility_and_layer() {
    let mut code = vec![0; WORDS];
    let mut field = Field::default();
    let a = field
        .add(&mut code, 1, &surface(&[2, 2, 2], false))
        .unwrap();
    let b = field.add(&mut code, 1, &surface(&[5, 6, 5], true)).unwrap();
    field.finish(&mut code);
    let tile_shift = |i: usize| code[i * SURFACE_WORDS + 12] & 7;
    let tiles = |word: u32| [0, 1, 2].map(|i| (word >> tile_shift(i)) & 127);
    assert_eq!(tiles(a), [2, 2, 2]);
    assert_eq!(tiles(b), [5, 6, 5]);
    assert_eq!(a >> 17, 0);
    assert_eq!(b >> 17, 1);
    assert_eq!(code[MASKS + 64 + 2], 0b101);
}

#[test]
fn partial_entry_and_hidden_faces_are_intersected_in_the_owning_layout() {
    let mut code = vec![0; WORDS];
    let mut field = Field::default();
    field.add(&mut code, 2, &surface(&[7], false)).unwrap();
    let mut pane = surface(&[3, 5, 3], true);
    pane[27..30].copy_from_slice(&[0b011, 0b110, 0b100]);
    field.add(&mut code, 1, &pane).unwrap();
    field.finish(&mut code);
    // The second face is hidden. Tied entries must retain both other
    // faces without leaking the previous layout's bit zero.
    let masks = [0, 1, 2, 3].map(|entry| code[MASKS + entry * ENTRY_WORDS + 64 + 2]);
    assert_eq!(masks, [0b0010, 0b1000, 0b1000, 0b1010]);
    let first = code[MASKS + 8] as usize + 4 - SURFACE_WORDS;
    assert_eq!(code[first + SURFACE_WORDS + 12] >> 3, 1);
}

#[test]
fn conflicting_materials_and_overfull_field_decline_without_losing_geometry() {
    let mut code = vec![0; WORDS];
    let mut field = Field::default();
    let first = surface(&[3, 5, 3], true);
    field.add(&mut code, 1, &first).unwrap();
    for tiles in [[3, 5, 5], [3, 5, 8], [3, 128, 3]] {
        assert!(field.add(&mut code, 1, &surface(&tiles, true)).is_none());
    }
    for index in [16, 17] {
        let mut mismatched = first.clone();
        mismatched[104 + index] ^= 1 << 18;
        assert!(field.add(&mut code, 1, &mismatched).is_none());
    }
    field.add(&mut code, 2, &surface(&[5; 29], true)).unwrap();
    assert!(field.add(&mut code, 3, &surface(&[6], true)).is_none());
    assert_eq!(code[MASKS + 128], !7);
}

#[test]
fn folded_columns_union_water_faces_and_keep_unpaired_top_rows() {
    // The outer halo is not a liquid surface. In the first column, two
    // disjoint water faces share a height bin; the second has a high solid.
    let mut cells = vec![u32::MAX; 4 * 20 * 3];
    for y in 0..18 {
        let i = 80 + (y + 1) * 4 + 1;
        cells[i..i + 2].fill(super::super::AIR);
    }
    cells[85] = super::super::WATER | (1 << 18);
    cells[85 + 16 * 4] = super::super::WATER | (1 << 23);
    cells[86 + 17 * 4] = 0x20000;
    let mut columns = [0; 6];
    silhouettes(&cells, [2, 18, 1], &mut columns);
    assert_eq!(columns, [1, 0, 1 << 16, 0x20002, 0x20002, 0x20002]);
}

#[test]
fn compilation_is_atomic_and_keeps_liquid_heights_and_source_models() {
    let mut scene = surface(&[4, 17], true);
    let offset = scene.len();
    scene.extend(surface(&[8, 8], false));
    let start = scene.len();
    let owner = 0x0354_4000;
    let water = 0xff03_c001;
    scene.extend([super::super::AIR | 5, owner, water, u32::MAX]);
    let cells = start..scene.len();
    let mut models = vec![None; offset + 1];
    let model = Model {
        group: 1,
        stencil: None,
        material: 0,
    };
    models[0] = Some(model);
    models[offset] = Some(model);
    let original = scene.clone();
    let budget = scene.len() + WORDS;
    assert!(!compile(
        &mut scene,
        cells.clone(),
        0,
        &mut models,
        budget - 1
    ));
    assert_eq!(scene, original);
    assert!(compile(&mut scene, cells, 0, &mut models, budget));
    assert_eq!(scene[..start], original[..start]);
    assert_eq!(
        scene[start..start + 4],
        [
            super::super::AIR | 5,
            owner | 0x20000 | (17 << 7) | 4,
            water,
            u32::MAX
        ]
    );
}
