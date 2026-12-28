use super::*;

#[test]
fn a_missing_corner_or_a_cutout_cannot_seal_a_hole() {
    let mut page = Cells::new();
    let face = [[1., 2., 3.], [1., 3., 3.], [1., 3., 4.], [1., 2., 4.]];
    let mut broken = face;
    broken[2] = broken[0];
    page.indexed(broken, 0, 0b010100 << 2);
    page.indexed(face, 0, (0b010100 << 2) | 1);
    page.indexed(face, 0, 0b010110 << 2);
    assert!(page.faces.iter().flatten().all(|&code| code == 0));
    page.indexed(face, 0, 0b010100 << 2);
    assert_ne!(page.faces[1 + 16 * (2 + 16 * 3)][0], 0);
}

#[test]
fn a_grid_boundary_belongs_to_the_inside_cell_and_never_extends_a_rectangle() {
    let mut page = Cells::new();
    page.add(3, [0, 256, 0], [16, 256, 8], false);
    page.add(3, [0, 256, 0], [2, 256, 2], true);
    let code = page.faces[15 * 16][3];
    assert_eq!(code & 31, 16);
    assert_eq!((code >> 15) & 31, 8);
    assert_eq!((code >> 20) & 31, 16);
    assert_eq!(page.faces.iter().flatten().filter(|&&v| v != 0).count(), 1);
}
