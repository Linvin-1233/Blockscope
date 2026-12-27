use blockscope_entity::{EntityCatalog, ResolvedModel, VariantModel};
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::Entity;

#[test]
fn historical_pig_body_fur_is_specific_to_the_cold_coat() {
    let catalog = EntityCatalog::builtin().unwrap();
    for version in [4325, 4435, 4438, 4440, 4554, 4556, 4671] {
        for (age, scale, pivot, from, to) in [
            (
                0,
                1.0,
                [0.0, 13.0, 2.0],
                [-5.0, 7.0, -5.0],
                [5.0, 23.0, 3.0],
            ),
            (
                -1,
                0.5,
                [0.0, 6.5, 1.0],
                [-5.0, 0.5, -6.0],
                [5.0, 16.5, 2.0],
            ),
        ] {
            for coat in ["temperate", "warm", "cold"] {
                let mut data = NbtCompound::default();
                data.insert("Age".into(), NbtValue::Int(age));
                data.insert(
                    "variant".into(),
                    NbtValue::String(format!("minecraft:{coat}")),
                );
                data.insert("Saddle".into(), NbtValue::Byte(1));
                let pig = catalog.resolve(
                    &Entity {
                        id: "minecraft:pig".into(),
                        local_pos: [0.0; 3],
                        rotation: [0.0; 2],
                        motion: None,
                        data,
                    },
                    version,
                );
                let ResolvedModel::Parts { family } = &pig.model else {
                    panic!("expected pig parts");
                };
                let VariantModel::Parts(model) = &pig.variant.model else {
                    panic!("expected pig textures");
                };
                assert_eq!(
                    model.textures,
                    [
                        format!("entity/pig/{coat}_pig"),
                        "entity/equipment/pig_saddle/saddle".into(),
                    ],
                );
                assert_eq!(pig.pose.scale, 1.0);

                let body = family
                    .parts
                    .iter()
                    .find(|part| part.name == "body")
                    .unwrap();
                assert_eq!(body.pivot, pivot);
                assert_eq!(body.scale, [scale; 3]);
                let expected: &[_] = if coat == "cold" {
                    &[([28.0, 8.0], 0.0), ([28.0, 32.0], 0.5)]
                } else {
                    &[([28.0, 8.0], 0.0)]
                };
                let layers: Vec<_> = body
                    .boxes
                    .iter()
                    .map(|cube| (cube.uv, cube.inflate))
                    .collect();
                assert_eq!(
                    layers, expected,
                    "wrong body layers for {coat}/{age}/{version}"
                );
                for cube in &body.boxes {
                    assert_eq!((cube.from, cube.to), (from, to));
                    assert_eq!(cube.texture, 0);
                }

                let saddle = family
                    .parts
                    .iter()
                    .find(|part| part.name == "animal_saddle_body")
                    .unwrap();
                assert_eq!(saddle.scale, body.scale);
                assert_eq!(saddle.boxes[0].texture, 1);
                for name in ["left_front_leg", "animal_saddle_left_front_leg"] {
                    let leg = family.parts.iter().find(|part| part.name == name).unwrap();
                    assert_eq!(leg.boxes[0].mirror, version != 4325, "{name}/{version}");
                }
                if coat == "cold" {
                    assert!(
                        saddle.boxes[0].inflate > body.boxes[1].inflate,
                        "the saddle must clear the fur surface for {age}/{version}"
                    );
                } else {
                    assert_eq!(saddle.boxes[0].inflate, 0.5);
                }
            }
        }
    }
}
