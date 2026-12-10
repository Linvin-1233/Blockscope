import unittest

import entity_gallery as gallery


class GalleryTests(unittest.TestCase):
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
