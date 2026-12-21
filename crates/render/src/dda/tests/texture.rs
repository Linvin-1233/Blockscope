use super::*;
use crate::dda::{DdaRenderer, hit::Order, render::Worker};
use blockscope_material::{TextureFilter, TextureSet};
use blockscope_mesh::{BlockCatalog, Mesh, RenderLayer};
use std::collections::BTreeMap;
use std::sync::Mutex;

pub(super) fn identities(
    r: &DdaRenderer<'_>,
    mesh: &Mesh,
) -> BTreeMap<Order, (usize, usize, usize)> {
    let mut scratch = r.models.scratch().unwrap();
    let mut out = BTreeMap::new();
    for (pi, p) in mesh.pages.iter().enumerate() {
        let mut flat = BTreeMap::new();
        for slot in 0..4096u16 {
            let off = [slot % 16, slot / 256, slot / 16 % 16];
            let world = std::array::from_fn(|i| p.origin[i] + i32::from(off[i]));
            let Some([region, _]) = r.grid.cell(world) else {
                continue;
            };
            for (face, (q, pos, n)) in scratch
                .faces(&r.models, world, |point| r.grid.cell(point))
                .enumerate()
            {
                flat.insert((region, slot, face), (q.clone(), pos, n));
            }
        }
        assert_eq!(flat.len(), p.quads.len());
        for (qi, ((region, slot, face), (q, pos, n))) in flat.into_iter().enumerate() {
            let oracle = &p.quads[qi];
            assert_eq!(pos, oracle.positions(p));
            assert_eq!(n, oracle.normal(p));
            assert_eq!(
                (q.color, q.uvs, q.ao, q.layer, q.texture),
                (
                    oracle.color,
                    oracle.uvs,
                    oracle.ao,
                    oracle.layer,
                    oracle.texture
                )
            );
            for tri in 0..2 {
                out.insert(
                    (p.origin.map(|v| v.div_euclid(16)), region, slot, face, tri),
                    (pi, qi, tri as usize),
                );
            }
        }
    }
    out
}

struct Pattern;
impl BlockCatalog for Pattern {
    fn resolve(&self, s: &BlockStateKey) -> blockscope_mesh::ResolvedBlock {
        let mut model = ColorBlockCatalog::default().resolve(s);
        model.layer = RenderLayer::Cutout;
        for quad in &mut std::sync::Arc::make_mut(&mut model.model).quads {
            quad.texture = 0;
            quad.tint = blockscope_mesh::Rgba::WHITE;
        }
        model
    }
}

#[test]
fn two_by_two_alpha_texture_matches_every_supersample() {
    let mut textures = TextureSet::new();
    textures
        .insert_rgba(
            2,
            2,
            vec![
                250, 64, 28, 255, 0, 0, 0, 0, 32, 72, 250, 191, 12, 140, 0, 75,
            ],
        )
        .unwrap();
    let s = scene(vec![region(
        "a",
        [-1, 0, 0],
        [1; 3],
        &["minecraft:stone"],
        &[0],
    )]);
    let m = build_mesh(&s, &Pattern, &Default::default()).unwrap();
    for filter in [TextureFilter::Nearest, TextureFilter::Linear] {
        let o = RenderOptions {
            width: 48,
            height: 42,
            supersample: 2,
            yaw: 31.,
            elevation: 27.,
            texture_filter: filter,
            ..options()
        };
        let r = DdaRenderer::new(&s, &Pattern, Some(&textures), &o, Default::default()).unwrap();
        let map = identities(&r, &m);
        let memory = Mutex::new(r.budget.clone());
        let mut worker = Worker::new(&r, &memory).unwrap();
        let mut data = vec![];
        let mut hit_count = 0;
        for y in 0..o.internal_height() {
            for x in 0..o.internal_width() {
                let reference = reference::trace(&m, &r.camera, &o, Some(&textures), x, y);
                let expect = reference::compose(&reference, [0.; 4]);
                let actual = worker.sample(&r, x, y, &memory).unwrap();
                assert_eq!(worker.hits.len(), reference.len());
                hit_count += reference.len();
                for (h, s) in worker.hits.iter().zip(&reference) {
                    assert_eq!(map[&h.order], s.order);
                }
                assert!(actual.iter().zip(expect).all(|(x, y)| x.abs_diff(y) <= 1));
                data.extend(actual);
            }
        }
        assert!(hit_count > 0 && hit_count < data.len() / 4);
        let image = crate::rasterizer::downsample(
            &data,
            o.internal_width(),
            o.internal_height(),
            o.width,
            o.height,
            2,
            1,
        );
        let cpu = crate::render_mesh_with_textures(&s, &m, &o, &textures).unwrap();
        for (a, b) in image
            .as_chunks::<4>()
            .0
            .iter()
            .zip(cpu.rgba.as_chunks::<4>().0)
        {
            assert_eq!(a[3] > 0, b[3] > 0);
            assert!(a.iter().zip(b).all(|(x, y)| x.abs_diff(*y) <= 1));
        }
    }
}
