import unittest

import entity_gallery as gallery


class GalleryTests(unittest.TestCase):
    def test_saved_uuid_uses_int_array_not_a_list_of_integer_tags(self):
        import struct
        values = [305419896, -1698898192, 0, 1]
        tag, payload = gallery.nbt({"$nbt": "int-array", "value": values})
        self.assertEqual(tag, 11)
        self.assertEqual(payload, struct.pack(">iiiii", 4, *values))
        tag, payload = gallery.nbt({"$nbt": "float", "value": 20.0})
        self.assertEqual((tag, payload), (5, struct.pack(">f", 20.0)))
        with self.assertRaises(ValueError):
            gallery.nbt({"$nbt": "byte", "value": 256})

    def test_state_cases_cannot_grant_themselves_user_approval(self):
        manifest = {"schemaVersion": 1, "samples": [
            {"id": "minecraft:pig", "sample": "adult-saddled", "dataVersion": 4671,
             "data": {"Age": 0, "Saddle": True}, "humanReview": {"status": "approved"}},
            {"id": "minecraft:pig", "sample": "baby-saddled", "dataVersion": 4671,
             "data": {"Age": -1, "Saddle": True}},
        ]}
        cases = list(gallery.review_samples([], {}, manifest, 4671))
        self.assertEqual(cases[0]["data"]["Age"], 0)
        self.assertEqual(cases[1]["data"]["Age"], -1)
        self.assertTrue(all(case["humanReview"]["status"] == "pending-user-review"
                            for case in cases))
        self.assertEqual(manifest["samples"][0]["humanReview"]["status"], "approved")

    def test_wrong_version_duplicate_cases_and_network_references_are_rejected(self):
        first = {"id": "minecraft:pig", "sample": "saddle", "dataVersion": 4671}
        for samples in [
            [first, dict(first)],
            [{**first, "dataVersion": 4903}],
            [{**first, "references": ["https://example.invalid/reference.png"]}],
            [{**first, "references": ["javascript:alert(1)"]}],
        ]:
            with self.assertRaises(ValueError):
                list(gallery.review_samples([], {}, {"schemaVersion": 1, "samples": samples}, 4671))

    def test_block_entity_cases_require_the_actual_base_state(self):
        case = {"id": "minecraft:banner", "sample": "striped", "kind": "block-entity"}
        with self.assertRaisesRegex(ValueError, "blockState"):
            list(gallery.review_samples([], {}, {"schemaVersion": 1, "samples": [case]}, 4903))
        case["blockState"] = {"Name": "minecraft:red_banner", "Properties": {"rotation": "4"}}
        case["data"] = {"patterns": [{"pattern": "minecraft:stripe_center", "color": "white"}]}
        planned = list(gallery.review_samples([], {}, {"schemaVersion": 1, "samples": [case]}, 4903))
        self.assertEqual(planned[0]["blockState"]["Properties"], {"rotation": "4"})
        self.assertEqual(planned[0]["humanReview"]["status"], "pending-user-review")

    def test_nested_predicate_witness_matches_packed_and_saved_values(self):
        predicate = {"all": [{"path": "Age", "lt": 0},
                              {"path": "Variant", "mask": 255, "eq": 1},
                              {"path": "equipment.mainhand.id", "eq": "minecraft:crossbow"}]}
        witness = gallery.witness(predicate)
        self.assertLess(witness["Age"], 0)
        self.assertEqual(witness["Variant"] & 255, 1)
        self.assertEqual(witness["equipment"]["mainhand"]["id"], "minecraft:crossbow")

    def test_fixture_has_deterministic_raw_nbt_and_saved_entity(self):
        first = gallery.fixture("minecraft:painting", {"variant": "minecraft:pointer"}, 4903)
        self.assertEqual(first[:3], bytes([10, 0, 0]))
        self.assertIn(b"minecraft:painting", first)
        self.assertIn(b"minecraft:pointer", first)
        self.assertEqual(first, gallery.fixture("minecraft:painting", {"variant": "minecraft:pointer"}, 4903))

    def test_explicit_arrow_rotation_survives_fixture_generation(self):
        rotation = [{"$nbt": "float", "value": angle} for angle in (45.0, -30.0)]
        raw = gallery.fixture("minecraft:arrow", {"Rotation": rotation}, 4556)
        self.assertIn(b"\x09\x00\x08Rotation" + gallery.nbt(rotation)[1], raw)

    def test_default_samples_include_visible_block_and_item_payloads(self):
        for name, model, field, key in [
            ("falling_block", {"kind": "block", "state": "BlockState"}, "BlockState", "Name"),
            ("ominous_item_spawner", {"kind": "item", "stack": "item"}, "item", "id"),
        ]:
            with self.subTest(name=name):
                entry = {"id": "minecraft:" + name, "variants": [{"id": "default", "model": model}]}
                data = next(gallery.samples(entry))[2]
                self.assertIn(field, data)
                self.assertNotEqual(data[field][key], "minecraft:air")
                if field == "item":
                    self.assertGreater(data[field]["count"], 0)
                custom = {field: {key: "minecraft:gold_block"}}
                explicit = next(gallery.samples(entry, {entry["id"] + "/default": custom}))[2]
                self.assertEqual(explicit, custom)

    def test_unknown_predicate_cannot_silently_render_default_variant(self):
        with self.assertRaises(ValueError):
            gallery.witness({"not": {"path": "value", "eq": 1}})

    def test_explicit_witness_replaces_predicate_synthesis(self):
        entry = {
            "id": "minecraft:bee",
            "variants": [
                {"id": "angry", "model": {"kind": "parts", "family": "bee", "textures": []},
                 "when": {"not": {"path": "AngerTime", "lt": 1}}},
            ],
        }
        without = list(gallery.samples(entry))
        self.assertEqual(without[0][3], "negative predicate needs an explicit witness")
        with_witness = list(gallery.samples(entry, {"minecraft:bee/angry": {"AngerTime": 20}}))
        self.assertIsNone(with_witness[0][3])
        self.assertEqual(with_witness[0][2], {"AngerTime": 20})


if __name__ == "__main__":
    unittest.main()
