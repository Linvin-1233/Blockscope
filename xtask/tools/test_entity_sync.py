import copy
import hashlib
import json
import itertools
import math
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch
import zipfile

import entity_sync


def part(name="body", **kwargs):
    value = dict(name=name, x=0, y=0, z=0, xRot=0, yRot=0, zRot=0,
                 boxes=[], children=[])
    value.update(kwargs)
    return value


def layer():
    cube = dict(origin=[-1, -2, -3], dimensions=[2, 4, 6], grow=[0.1]*3,
                mirror=True, u=4, v=8, uScale=1, vScale=1)
    body = part(x=2, y=12, z=3, boxes=[cube],
                children=[part("head", x=1, y=-4, z=2)])
    return dict(textureWidth=32, textureHeight=64,
                parts=[part("root", children=[body])])


class NormalizeTests(unittest.TestCase):
    def test_nested_scaled_rotated_vertices_match_vanilla_coordinate_basis(self):
        raw = layer()
        root = raw["parts"][0]
        root.update(x=4, y=8, z=-2, xScale=0.6, yScale=0.8, zScale=1.3,
                    xRot=0.3, yRot=-0.4, zRot=0.2)
        body = root["children"][0]
        body.update(xScale=1.4, yScale=0.9, zScale=0.7,
                    xRot=0.4, yRot=0.6, zRot=-0.2)
        head = body["children"][0]
        head.update(xScale=1.1, yScale=0.8, zScale=1.2,
                    xRot=-0.2, yRot=0.1, zRot=0.5)
        head["boxes"] = copy.deepcopy(body["boxes"])
        head["boxes"][0]["grow"] = [0, 0, 0]
        model = entity_sync.normalize_layer(raw, "test", "26.2")
        converted = model["parts"][0]
        chain = [converted, converted["children"][0],
                 converted["children"][0]["children"][0]]

        def rotate(point, angles):
            x, y, z = point
            sin, cos = math.sin(angles[0]), math.cos(angles[0])
            y, z = cos*y - sin*z, sin*y + cos*z
            sin, cos = math.sin(angles[1]), math.cos(angles[1])
            x, z = cos*x + sin*z, -sin*x + cos*z
            sin, cos = math.sin(angles[2]), math.cos(angles[2])
            return [cos*x - sin*y, sin*x + cos*y, z]

        cube = head["boxes"][0]
        normalized = chain[-1]["boxes"][0]
        for corner in itertools.product([0, 1], repeat=3):
            point = [cube["origin"][i] + corner[i]*cube["dimensions"][i]
                     for i in range(3)]
            for part in [head, body, root]:
                point = [point[i]*part.get(k, 1) for i, k in
                         enumerate(["xScale", "yScale", "zScale"])]
                point = rotate(point, [part[k] for k in ["xRot", "yRot", "zRot"]])
                point = [point[i] + part[k] for i, k in enumerate(["x", "y", "z"])]
            expected = [point[0], 24-point[1], point[2]]
            choices = [corner[0], 1-corner[1], corner[2]]
            point = [normalized["to" if choices[i] else "from"][i]
                     - chain[-1]["pivot"][i] for i in range(3)]
            for index in reversed(range(len(chain))):
                part = chain[index]
                point = rotate([point[i]*part["scale"][i] for i in range(3)],
                               [math.radians(v) for v in part["rotation"]])
                parent = chain[index-1]["pivot"] if index else [0, 0, 0]
                point = [point[i] + part["pivot"][i] - parent[i] for i in range(3)]
            for actual, wanted in zip(point, expected):
                self.assertAlmostEqual(actual, wanted, places=6)

    def test_y_up_coordinates_preserve_absolute_child_pivots_and_box_uv(self):
        value = entity_sync.normalize_layer(layer(), "test", "26.2")
        body = value["parts"][0]
        self.assertEqual(body["pivot"], [2, 12, 3])
        self.assertEqual(body["children"][0]["pivot"], [3, 16, 5])
        self.assertEqual(body["boxes"][0], dict(
            **{"from": [1, 10, 0], "to": [3, 14, 6]},
            uv=[4, 8], inflate=0.1, mirror=True, uvScale=[1, 1], visibleFaces=[True]*6))
        self.assertFalse(value["reviewed"])

    def test_directional_cube_faces_are_preserved_with_y_up_conversion(self):
        raw = layer()
        cube = raw["parts"][0]["children"][0]["boxes"][0]
        cube["faces"] = ["up", "north"]
        model = entity_sync.normalize_layer(raw, "test", "26.2")
        self.assertEqual(model["parts"][0]["boxes"][0]["visibleFaces"],
                         [True, False, True, False, False, False])
        cube["faces"] = ["sideways"]
        with self.assertRaises(ValueError):
            entity_sync.normalize_layer(raw, "test", "26.2")

    def test_rotations_change_x_and_z_sign(self):
        raw = layer()
        raw["parts"][0]["children"][0]["xRot"] = 0.5
        raw["parts"][0]["children"][0]["zRot"] = -0.5
        value = entity_sync.normalize_layer(raw, "test", "26.2")
        self.assertAlmostEqual(value["parts"][0]["rotation"][0], -28.6478898)
        self.assertAlmostEqual(value["parts"][0]["rotation"][2], 28.6478898)

    def test_root_and_part_scales_preserve_box_dimensions_for_uv(self):
        raw = layer()
        raw["parts"][0].update(xScale=0.5, yScale=0.75, zScale=2, y=4, xRot=0.2)
        raw["parts"][0]["children"][0].update(xScale=2, yScale=3, zScale=4)
        value = entity_sync.normalize_layer(raw, "test", "26.2")
        root = value["parts"][0]
        self.assertEqual(root["scale"], [0.5, 0.75, 2])
        self.assertEqual(root["pivot"], [0, 20, 0])
        body = root["children"][0]
        self.assertEqual(body["scale"], [2, 3, 4])
        cube = body["boxes"][0]
        self.assertEqual([cube["to"][i]-cube["from"][i] for i in range(3)], [2, 4, 6])
        self.assertEqual(cube["uv"], [4, 8])

    def test_zero_part_scale_fails_closed_and_uv_multipliers_are_preserved(self):
        raw = layer()
        raw["parts"][0]["xScale"] = 0
        with self.assertRaises(ValueError):
            entity_sync.normalize_layer(raw, "test", "26.2")
        raw = layer()
        raw["parts"][0]["children"][0]["boxes"][0]["uScale"] = 2
        model = entity_sync.normalize_layer(raw, "test", "26.2")
        self.assertEqual(model["parts"][0]["boxes"][0]["uvScale"], [2, 1])
        for invalid in [0, -1, float("inf"), float("nan")]:
            raw["parts"][0]["children"][0]["boxes"][0]["vScale"] = invalid
            with self.assertRaises(ValueError):
                entity_sync.normalize_layer(raw, "test", "26.2")

    def test_non_uniform_deformation_uses_cube_scale_and_keeps_raw_uv_dimensions(self):
        raw = layer()
        raw["parts"][0]["children"][0]["boxes"][0]["grow"] = [0.1, 0.4, 0.9]
        body = entity_sync.normalize_layer(raw, "test", "26.2")["parts"][0]
        wrapper = next(p for p in body["children"] if p["name"].startswith("__jar_cube_"))
        self.assertEqual(body["boxes"], [])
        for actual, expected in zip(wrapper["scale"], [1.1, 1.2, 1.3]):
            self.assertAlmostEqual(actual, expected)
        cube = wrapper["boxes"][0]
        self.assertEqual(cube["inflate"], 0)
        self.assertEqual([cube["to"][i]-cube["from"][i] for i in range(3)], [2, 4, 6])
        self.assertEqual(cube["uv"], [4, 8])

    def test_non_uniform_deformation_wrapper_matches_the_grown_vanilla_box(self):
        raw = layer()
        cube = raw["parts"][0]["children"][0]["boxes"][0]
        cube["grow"] = [0.1, 0.4, 0.9]
        body = entity_sync.normalize_layer(raw, "test", "26.2")["parts"][0]
        wrapper = next(p for p in body["children"] if p["name"].startswith("__jar_cube_"))
        box = wrapper["boxes"][0]
        # The body part sits at [2, 12, 3] inside an untransformed root, so the
        # vanilla box grows around that offset before the Y-up conversion.
        pivot = [2, 12, 3]
        grown_from = [pivot[0] + cube["origin"][0] - cube["grow"][0],
                      24 - (pivot[1] + cube["origin"][1] + cube["dimensions"][1]
                            + cube["grow"][1]),
                      pivot[2] + cube["origin"][2] - cube["grow"][2]]
        grown_to = [pivot[0] + cube["origin"][0] + cube["dimensions"][0] + cube["grow"][0],
                    24 - (pivot[1] + cube["origin"][1] - cube["grow"][1]),
                    pivot[2] + cube["origin"][2] + cube["dimensions"][2] + cube["grow"][2]]
        for corner in itertools.product([0, 1], repeat=3):
            undeformed = [box["to"][i] if corner[i] else box["from"][i] for i in range(3)]
            actual = [wrapper["pivot"][i] + (undeformed[i] - wrapper["pivot"][i])
                      * wrapper["scale"][i] for i in range(3)]
            expected = [grown_to[i] if corner[i] else grown_from[i] for i in range(3)]
            for value, wanted in zip(actual, expected):
                self.assertAlmostEqual(value, wanted, places=9)

    def test_deformation_that_inverts_or_cannot_scale_a_box_fails_closed(self):
        raw = layer()
        raw["parts"][0]["children"][0]["boxes"][0]["grow"] = [-1.0, 0.0, 0.0]
        with self.assertRaises(ValueError):
            entity_sync.normalize_layer(raw, "test", "26.2")
        raw = layer()
        cube = raw["parts"][0]["children"][0]["boxes"][0]
        cube["dimensions"] = [0, 4, 6]
        cube["grow"] = [0.5, 0.5, 0.0]
        with self.assertRaises(ValueError):
            entity_sync.normalize_layer(raw, "test", "26.2")

    def test_wrapper_names_cannot_collide_with_a_real_part_name(self):
        raw = layer()
        raw["parts"][0]["children"][0]["boxes"][0]["grow"] = [0.1, 0.4, 0.9]
        raw["parts"][0]["children"].append(part("__jar_cube_body_0"))
        with self.assertRaises(ValueError):
            entity_sync.normalize_layer(raw, "test", "26.2")

    def test_nonfinite_deformation_fails_closed(self):
        raw = layer()
        raw["parts"][0]["children"][0]["boxes"][0]["grow"] = [float("nan")]*3
        with self.assertRaises(ValueError):
            entity_sync.normalize_layer(raw, "test", "26.2")


class CandidateTests(unittest.TestCase):
    def test_new_ids_are_discovered_against_registry_not_texture_names(self):
        inventory = dict(entities=[dict(id="minecraft:new_mob", width=1, height=2,
                                        category="creature")], layers=[])
        report, entities, models = entity_sync.generate(inventory, {}, [], "26.2", 4903)
        self.assertEqual(report["newEntityIds"], ["minecraft:new_mob"])
        self.assertEqual(report["unresolved"][0]["entityId"], "minecraft:new_mob")
        self.assertEqual(entities, [])
        self.assertEqual(models, {})

    def test_layer_candidates_generate_valid_unreviewed_catalog_records(self):
        inventory = dict(entities=[dict(id="minecraft:bee", width=1, height=2,
                                        category="creature")], layers=[
            dict(location="minecraft:bee#main", field="BEE", model=layer())])
        report, entities, models = entity_sync.generate(
            inventory, {}, ["entity/bee/bee"], "26.2", 4903)
        self.assertEqual(len(models), 1)
        self.assertEqual(entities[0]["id"], "minecraft:bee")
        self.assertEqual(entities[0]["versions"], dict(min=4903, max=4903))
        self.assertFalse(entities[0]["variants"][0]["reviewed"])
        self.assertEqual(report["rendererReviewRequired"], ["minecraft:bee"])

    def test_ambiguous_texture_does_not_silently_pick_first(self):
        inventory = dict(entities=[dict(id="minecraft:bee", width=1, height=2,
                                        category="creature")], layers=[
            dict(location="minecraft:bee#main", field="BEE", model=layer())])
        report, entities, _ = entity_sync.generate(
            inventory, {}, ["entity/bee/bee", "entity/bee/bee_angry"], "26.2", 4903)
        self.assertFalse(entities)
        self.assertIn("texture", report["unresolved"][0]["reason"])

    def test_existing_records_are_immutable_and_generated_data_is_deterministic(self):
        existing = {"minecraft:bee": [dict(id="minecraft:bee", variants=[],
                                           versions=dict(min=4903, max=4903))]}
        saved = copy.deepcopy(existing)
        inventory = dict(entities=[dict(id="minecraft:bee", width=1, height=2,
                                        category="creature")], layers=[])
        result = entity_sync.generate(inventory, existing, [], "26.2", 4903)
        self.assertEqual(existing, saved)
        self.assertFalse(result[0]["newEntityIds"])
        self.assertEqual(result, entity_sync.generate(inventory, existing, [], "26.2", 4903))

    def test_duplicate_registry_ids_and_unsafe_output_ids_fail(self):
        entity = dict(id="minecraft:bee", width=1, height=2, category="creature")
        for values in [[entity, entity], [dict(entity, id="minecraft:../escape")]]:
            with self.assertRaises(ValueError):
                entity_sync.generate(dict(entities=values, layers=[]), {}, [], "26.2", 4903)

    def test_open_ended_existing_version_range_is_covered(self):
        entity = dict(id="minecraft:bee", width=1, height=2, category="creature")
        existing = {"minecraft:bee": [dict(versions=dict(min=3465, max=None))]}
        report, _, _ = entity_sync.generate(
            dict(entities=[entity], layers=[]), existing, [], "26.2", 4903)
        self.assertTrue(report["existingRegistrations"][0]["versionCovered"])


class NewEntityDetectionTests(unittest.TestCase):
    def test_report_lists_only_registry_ids_the_repository_does_not_register(self):
        existing = entity_sync.existing_catalog()
        self.assertTrue(existing, "the repository entity catalog must be readable")
        registered = sorted(existing)[0]
        probe = "minecraft:entity_sync_probe"
        self.assertNotIn(probe, existing)
        inventory = dict(entities=[dict(id=registered, width=1, height=2, category="creature"),
                                   dict(id=probe, width=1, height=2, category="creature")],
                         layers=[])
        before = copy.deepcopy(existing)
        report, candidates, models = entity_sync.generate(inventory, existing, [], "26.2", 4903)
        self.assertEqual(report["newEntityIds"], [probe])
        self.assertEqual(report["newCandidateEntityIds"], [])
        self.assertEqual(report["entityIds"], sorted([registered, probe]))
        self.assertEqual(report["removedEntityIds"],
                         sorted(id for id in existing if id != registered))
        # Detection reads the source catalog; it never rewrites a registration.
        self.assertEqual(existing, before)
        entry = next(e for e in report["existingRegistrations"]
                     if e["entityId"] == registered)
        self.assertTrue(entry["registered"])
        self.assertEqual(candidates, [])
        self.assertEqual(models, {})

    def test_unregistered_ids_with_a_main_layer_become_new_candidates(self):
        existing = {"minecraft:bee": [dict(id="minecraft:bee", variants=[],
                                           versions=dict(min=4903, max=4903))]}
        inventory = dict(entities=[dict(id="minecraft:bee", width=1, height=2,
                                        category="creature"),
                                   dict(id="minecraft:new_mob", width=1, height=2,
                                        category="creature")],
                         layers=[dict(location="minecraft:bee#main", field="BEE", model=layer()),
                                 dict(location="minecraft:new_mob#main", field="NEW_MOB",
                                      model=layer())])
        report, candidates, _ = entity_sync.generate(
            inventory, existing, ["entity/bee/bee", "entity/new_mob/new_mob"], "26.2", 4903)
        self.assertEqual(report["newEntityIds"], ["minecraft:new_mob"])
        self.assertEqual(report["newCandidateEntityIds"], ["minecraft:new_mob"])
        self.assertEqual([c["id"] for c in candidates],
                         ["minecraft:bee", "minecraft:new_mob"])
        self.assertFalse(any(variant["reviewed"] for candidate in candidates
                             for variant in candidate["variants"]))


class InputTests(unittest.TestCase):
    def test_offline_mode_rejects_missing_local_inputs_before_acquisition(self):
        with patch.object(entity_sync, "acquire", side_effect=AssertionError("network forbidden")):
            with self.assertRaisesRegex(ValueError, "requires --jar and --libraries"):
                entity_sync.run(["--offline"])

    def test_texture_dimensions_survive_a_model_registry_initialisation_failure(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            jar, libraries, output = root / "local.jar", root / "libraries", root / "evidence"
            libraries.mkdir()
            header = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR" + (16).to_bytes(4,"big") + (32).to_bytes(4,"big")
            with zipfile.ZipFile(jar,"w") as archive:
                archive.writestr("version.json", json.dumps(dict(id="1.21.11",world_version=4671)))
                archive.writestr("assets/minecraft/textures/entity/probe.png", header)
            with patch.object(entity_sync,"discover",side_effect=ValueError("incompatible local ABI")):
                with self.assertRaisesRegex(ValueError,"incompatible local ABI"):
                    entity_sync.run(["--offline","--jar",str(jar),"--libraries",str(libraries),
                                     "--profile","1.21.11","--output",str(output)])
            textures=json.loads((output / "texture-inventory.json").read_text())
            self.assertEqual((textures[0]["width"],textures[0]["height"]),(16,32))
            self.assertFalse((output / "entities.json").exists(), "partial assets must not masquerade as model candidates")

    def test_explicit_historical_profile_is_bound_to_jar_version(self):
        with tempfile.TemporaryDirectory() as tmp:
            jar = Path(tmp) / "local.jar"
            with zipfile.ZipFile(jar, "w") as archive:
                archive.writestr("version.json", json.dumps(dict(id="1.21.11", world_version=4671)))
            with self.assertRaisesRegex(ValueError, "obfuscated"):
                entity_sync.inspect_jar(jar)
            metadata, _ = entity_sync.inspect_jar(jar, "1.21.11")
            self.assertEqual(metadata["world_version"], 4671)
            with self.assertRaisesRegex(ValueError, "does not match"):
                entity_sync.inspect_jar(jar, "1.20.1")

    def test_missing_historical_registry_is_not_reported_as_removed_entities(self):
        report, _, models = entity_sync.generate(
            dict(entityRegistryAvailable=False, entities=[],
                 layers=[dict(location="minecraft:bee#main", model=layer())]),
            {"minecraft:bee": []}, [], "1.21.11", 4671)
        self.assertFalse(report["entityRegistryAvailable"])
        self.assertEqual(report["removedEntityIds"], [])
        self.assertTrue(entity_sync.reviews_required(report))
        self.assertFalse(next(iter(models.values()))["reviewed"])

    def test_jar_inventory_reads_paths_without_extracting_assets(self):
        with tempfile.TemporaryDirectory() as tmp:
            jar = Path(tmp)/"test.jar"
            with zipfile.ZipFile(jar, "w") as archive:
                archive.writestr("version.json", json.dumps(dict(id="26.2", world_version=4903)))
                archive.writestr("assets/minecraft/textures/entity/bee/bee.png", b"not needed")
                archive.writestr("net/minecraft/client/model/geom/ModelLayers.class", b"synthetic")
            metadata, textures = entity_sync.inspect_jar(jar)
            self.assertEqual(metadata["world_version"], 4903)
            self.assertEqual(textures, ["entity/bee/bee"])
            self.assertFalse((Path(tmp)/"assets").exists())

    def test_download_checksum_mismatch_is_rejected(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp)/"asset.jar"
            path.write_bytes(b"corrupt")
            with self.assertRaises(ValueError):
                entity_sync.verify_file(path, hashlib.sha1(b"valid").hexdigest(), 5)

    def test_write_refuses_to_replace_prior_evidence(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp)/"evidence"
            path.mkdir()
            (path/"old.json").write_text("preserve")
            with self.assertRaises(ValueError):
                entity_sync.prepare_output(path)
            self.assertEqual((path/"old.json").read_text(), "preserve")


if __name__ == "__main__":
    unittest.main()
