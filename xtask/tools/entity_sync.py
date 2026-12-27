"""Discover vanilla entities/layers and generate reviewable catalog candidates."""

import argparse
import hashlib
import json
import math
import os
from pathlib import Path
import re
import subprocess
import sys
import zipfile

from entity_sync_fetch import acquire, verify_file

ROOT = Path(__file__).resolve().parents[2]
TOOLS = Path(__file__).resolve().parent
IDENTIFIER = re.compile(r"minecraft:[a-z0-9_]+")


def finite(values):
    if not all(isinstance(v, (int, float)) and math.isfinite(v) for v in values):
        raise ValueError("nonfinite or nonnumeric geometry")
    return list(values)


def cube_scale(size, grow):
    # A per-axis deformation grows both faces of an axis by `grow`, which equals
    # scaling the undeformed box about its own centre. Zero-width axes cannot be
    # scaled, and an inverted or collapsed result has no valid representation.
    scale = []
    for dimension, deformation in zip(size, grow):
        if dimension == 0:
            if deformation != 0:
                raise ValueError("nonuniform deformation on a zero-width box requires "
                                 "renderer review")
            scale.append(1.0)
            continue
        value = (dimension + 2 * deformation) / dimension
        if value <= 0:
            raise ValueError("nonuniform deformation inverts or collapses a box")
        scale.append(value)
    return finite(scale)


def normalize_layer(raw, family_id, version):
    roots = raw["parts"]
    if len(roots) != 1:
        raise ValueError("requires exactly one root")
    root = roots[0]
    offset = finite([root.get(k, 0) for k in ["x", "y", "z"]])
    names = set()

    def unique(name):
        if name in names:
            raise ValueError(f"duplicate part name: {name}")
        names.add(name)
        return name

    def convert(part, parent):
        name = unique(part["name"])
        scale = finite([part.get(k, 1) for k in ["xScale", "yScale", "zScale"]])
        if any(v == 0 for v in scale):
            raise ValueError(f"zero part scale: {name}")
        pivot = finite([parent[i] + part.get(k, 0)
                        for i, k in enumerate(["x", "y", "z"])])
        rotation = finite([part.get(k, 0) * sign * 180 / math.pi
                           for k, sign in [("xRot", -1), ("yRot", 1), ("zRot", -1)]])
        cubes, wrappers = [], []
        for index, cube in enumerate(part.get("boxes", [])):
            origin, size, grow = [finite(cube[k]) for k in ["origin", "dimensions", "grow"]]
            if len(origin) != 3 or len(size) != 3 or len(grow) != 3:
                raise ValueError("invalid box vector")
            directions = ["down", "up", "north", "south", "west", "east"]
            faces = cube.get("faces", directions)
            if not isinstance(faces, list) or not set(faces) <= set(directions):
                raise ValueError("invalid cube face mask")
            # The stored catalog uses Y-up; CubeDefinition selects its raw
            # Y-down polygons before mirror reflection.
            visible_faces = [face in faces for face in ["up", "down", "north", "south", "west", "east"]]
            uv_scale = finite([cube.get("uScale", 1), cube.get("vScale", 1)])
            if any(value <= 0 for value in uv_scale):
                raise ValueError("UV atlas multipliers must be positive")
            if any(value < 0 for value in size):
                raise ValueError("negative box dimension")
            xyz = [pivot[i] + origin[i] for i in range(3)]
            box = {"from": [xyz[0], 24 - xyz[1] - size[1], xyz[2]],
                   "to": [xyz[0] + size[0], 24 - xyz[1], xyz[2] + size[2]],
                   "uv": finite([cube["u"], cube["v"]]),
                   "inflate": grow[0], "mirror": cube["mirror"], "uvScale": uv_scale,
                   "visibleFaces": visible_faces}
            if grow[0] == grow[1] == grow[2]:
                cubes.append(box)
                continue
            # The catalog only inflates boxes uniformly, so a per-axis deformation
            # becomes a wrapper part scaled about the box centre. The vertices match
            # vanilla exactly and the raw UV dimensions stay unscaled.
            box["inflate"] = 0
            wrappers.append(dict(
                name=unique(f"__jar_cube_{name}_{index}"),
                pivot=[(box["from"][i] + box["to"][i]) / 2 for i in range(3)],
                scale=cube_scale(size, grow), rotation=[0, 0, 0],
                boxes=[box], children=[]))
        children = [convert(child, pivot) for child in
                    sorted(part.get("children", []), key=lambda p: p["name"])]
        return dict(name=name, pivot=[pivot[0], 24 - pivot[1], pivot[2]], scale=scale,
                    rotation=rotation, boxes=cubes, children=children + wrappers)

    dimensions = [raw["textureWidth"], raw["textureHeight"]]
    if any(not isinstance(n, int) or n <= 0 for n in dimensions):
        raise ValueError("invalid texture dimensions")
    has_root_transform = (any(offset) or root.get("boxes")
                          or any(root.get(k, 0) != 0 for k in ["xRot", "yRot", "zRot"])
                          or any(root.get(k, 1) != 1 for k in ["xScale", "yScale", "zScale"]))
    if has_root_transform:
        root = dict(root, name="__jar_root__")
        parts = [convert(root, [0, 0, 0])]
    else:
        parts = [convert(child, offset) for child in
                 sorted(root.get("children", []), key=lambda p: p["name"])]
    return dict(id=family_id, textureSize=dimensions, parts=parts,
                reviewed=False, sourceVersion=version,
                notes="Automatically extracted baked layer; renderer transforms, pose, "
                      "texture selection and visual correctness require review.")


def inspect_jar(jar, profile="named"):
    with zipfile.ZipFile(jar) as archive:
        names = archive.namelist()
        if len(names) != len(set(names)):
            raise ValueError("duplicate ZIP entries")
        metadata = json.loads(archive.read("version.json"))
        prefix = "assets/minecraft/textures/"
        textures = sorted(name[len(prefix):-4] for name in names
                          if name.startswith(prefix + "entity/") and name.endswith(".png"))
        # Inspect archive entries directly. Never extract paths supplied by a ZIP.
        if profile != "named" and metadata["id"] != profile:
            raise ValueError(f"extraction profile {profile} does not match JAR {metadata['id']}")
        if profile == "named" and "net/minecraft/client/model/geom/ModelLayers.class" not in names:
            raise ValueError("client jar is obfuscated or incompatible: supply an officially "
                             "mapped jar or an explicit supported local extraction profile")
    return metadata, textures


def generated_id(location):
    if not re.fullmatch(r"minecraft:[a-z0-9_/]+#[a-z0-9_/]+", location):
        raise ValueError(f"invalid model layer location: {location}")
    slug = re.sub(r"[^a-z0-9]", "_", location.removeprefix("minecraft:"))
    return "jar_" + slug + "_" + hashlib.sha256(location.encode()).hexdigest()[:8]


def generate(inventory, existing, textures, version, data_version):
    entities = inventory["entities"]
    ids = [e["id"] for e in entities]
    registry_available = inventory.get("entityRegistryAvailable", True)
    if (not ids and registry_available) or len(ids) != len(set(ids)):
        raise ValueError("empty registry or duplicate entity IDs")
    if any(not IDENTIFIER.fullmatch(id) for id in ids):
        raise ValueError("unsafe or unexpected entity ID")
    if not isinstance(data_version, int) or data_version < 1:
        raise ValueError("invalid data version")
    models, layers, errors = {}, {}, []
    seen = set()
    for raw in sorted(inventory["layers"], key=lambda v: v["location"]):
        location = raw["location"]
        if location in seen:
            raise ValueError(f"duplicate model layer: {location}")
        seen.add(location)
        family_id = generated_id(location)
        try:
            if "error" in raw:
                raise ValueError(raw["error"])
            model = normalize_layer(raw["model"], family_id, version)
            models[family_id] = model
            layers[location] = family_id
        except (ValueError, KeyError) as error:
            errors.append(dict(layer=location, reason=str(error)))
    candidates, unresolved, reviews, comparisons = [], [], [], []
    new_candidates = []
    for entity in sorted(entities, key=lambda e: e["id"]):
        id = entity["id"]
        if id == "minecraft:player":
            continue
        prior = existing.get(id, [])
        active = [e for e in prior if e["versions"]["min"] <= data_version
                  <= (e["versions"].get("max") or 2**31 - 1)] if prior else []
        if prior:
            comparisons.append(dict(entityId=id, registered=True,
                                    versionCovered=bool(active)))
        location = id + "#main"
        family = layers.get(location)
        name = id.split(":")[1]
        possible = [t for t in textures if t == "entity/" + name or
                    t.startswith("entity/" + name + "/")]
        if not family:
            unresolved.append(dict(entityId=id, reason="no exact main model layer; "
                                   "special renderer or explicit association required"))
            continue
        if len(possible) != 1:
            unresolved.append(dict(entityId=id, reason="texture association is missing or "
                                   "ambiguous; explicit selector required", textures=possible))
            continue
        finite([entity["width"], entity["height"]])
        category = entity["category"].lower()
        category = "monster" if category == "monster" else (
            "misc" if category == "misc" else "animal")
        candidates.append(dict(id=id, versions=dict(min=data_version, max=data_version),
                               category=category,
                               dimensions=dict(width=entity["width"], height=entity["height"]),
                               defaultVariant="default", variants=[dict(
                                   id="default", model=dict(kind="parts", family=family,
                                                            textures=possible),
                                   reviewed=False, sourceVersion=version)]))
        reviews.append(id)
        if id not in existing:
            new_candidates.append(id)
    report = dict(schemaVersion=1, version=version, dataVersion=data_version,
                  entityIds=sorted(id for id in ids if id != "minecraft:player"),
                  newEntityIds=sorted(id for id in ids if id not in existing
                                      and id != "minecraft:player"),
                  newCandidateEntityIds=sorted(new_candidates),
                  removedEntityIds=sorted(id for id in existing if id not in ids)
                      if registry_available else [],
                  entityRegistryAvailable=registry_available,
                  modelLayerCount=len(seen), generatedModelCount=len(models),
                  candidateEntityCount=len(candidates), unsupportedLayers=errors,
                  unresolved=unresolved, rendererReviewRequired=reviews,
                  existingRegistrations=comparisons,
                  reviewed=False)
    return report, candidates, models


def prepare_output(path):
    if path.exists() and any(path.iterdir()):
        raise ValueError(f"output must be empty; prior evidence is preserved: {path}")
    path.mkdir(parents=True, exist_ok=True)


def write_json(path, value):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(value, indent=2, sort_keys=True, allow_nan=False) + "\n",
                    encoding="utf-8")


def discover(jar, libraries, work, profile="named"):
    entries = [str(jar)] + [str(p) for p in sorted(libraries.rglob("*.jar"))]
    if len(entries) == 1:
        raise ValueError("library directory contains no JARs")
    classpath = os.pathsep.join(entries)
    work.mkdir(parents=True, exist_ok=True)
    sources = ([TOOLS / "ModelDump.java", TOOLS / "EntityDiscovery.java"]
               if profile == "named" else [TOOLS / "LegacyLayerDump.java"])
    main = ["EntityDiscovery"] if profile == "named" else ["audit.LegacyLayerDump", profile]
    try:
        subprocess.run(["javac", "-cp", classpath, "-d", str(work),
                        *map(str, sources)], check=True, timeout=180)
        output = work / "inventory.json"
        with (work / "java.stdout.txt").open("wb") as stdout, (
                work / "java.stderr.txt").open("wb") as stderr:
            subprocess.run(["java", "-Djava.awt.headless=true", "-cp",
                            str(work) + os.pathsep + classpath,
                            *main, str(output)], check=True, timeout=300,
                           stdout=stdout, stderr=stderr)
    except subprocess.CalledProcessError as error:
        raise ValueError("JAR discovery failed: incompatible JAR/library ABI; "
                         f"see diagnostics retained in {work}") from error
    return json.loads(output.read_text(encoding="utf-8"))


def texture_inventory(jar):
    result = []
    with zipfile.ZipFile(jar) as archive:
        prefix = "assets/minecraft/textures/"
        for entry in sorted(archive.infolist(), key=lambda entry: entry.filename):
            if not entry.filename.startswith((prefix + "entity/", prefix + "block/")) or not entry.filename.endswith(".png"):
                continue
            with archive.open(entry) as image:
                header = image.read(24)
            record = {"path": entry.filename[len(prefix):], "encodedBytes": entry.file_size}
            if len(header) == 24 and header[:8] == b"\x89PNG\r\n\x1a\n" and header[12:16] == b"IHDR":
                record.update(width=int.from_bytes(header[16:20], "big"),
                              height=int.from_bytes(header[20:24], "big"))
            else:
                record["error"] = "missing PNG IHDR"
            result.append(record)
    return result


def existing_catalog():
    existing = {}
    for path in sorted((ROOT / "crates/entity/data/entities").rglob("*.json")):
        for entity in json.loads(path.read_text(encoding="utf-8"))["entities"]:
            existing.setdefault(entity["id"], []).append(entity)
    return existing


def run(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--jar", type=Path)
    parser.add_argument("--libraries", type=Path)
    parser.add_argument("--version", default="latest")
    parser.add_argument("--output", type=Path, default=ROOT / "out/entity-sync")
    parser.add_argument("--cache", type=Path, default=ROOT / "cache/entity-sync")
    parser.add_argument("--require-complete", action="store_true")
    parser.add_argument("--offline", action="store_true",
                        help="require local JAR/libraries; never invoke launcher acquisition")
    parser.add_argument("--profile", choices=["named", "1.20.1", "1.21.10", "1.21.11"], default="named",
                        help="explicit audited ABI for supplied obfuscated historical JARs")
    options = parser.parse_args(argv)
    if bool(options.jar) != bool(options.libraries):
        raise ValueError("--jar and --libraries must be supplied together")
    if (options.offline or options.profile != "named") and not options.jar:
        raise ValueError("offline/historical extraction requires --jar and --libraries")
    prepare_output(options.output)
    launcher = None
    if options.jar:
        jar, libraries = options.jar.resolve(), options.libraries.resolve()
    else:
        jar, libraries, launcher = acquire(options.version, options.cache)
    metadata, textures = inspect_jar(jar, options.profile)
    version = metadata["id"]
    if options.version != "latest" and version != options.version:
        raise ValueError(f"requested version {options.version} does not match JAR {version}")
    # Keep independently readable asset metadata even if a historical JVM ABI
    # cannot initialise the model registry with the supplied local libraries.
    write_json(options.output / "texture-inventory.json", texture_inventory(jar))
    inventory = discover(jar, libraries, options.output / "extractor", options.profile)
    write_json(options.output / "inventory.json", inventory)
    report, candidates, models = generate(inventory, existing_catalog(), textures,
                                           version, metadata["world_version"])
    report["jarSha256"] = hashlib.sha256(jar.read_bytes()).hexdigest()
    report["librarySha256"] = {p.relative_to(libraries).as_posix():
                                hashlib.sha256(p.read_bytes()).hexdigest()
                                for p in sorted(libraries.rglob("*.jar"))}
    report["source"] = "official-launcher-download" if launcher else "local-user-jar"
    report["extractionProfile"] = options.profile
    report["visualApproval"] = "pending-user-review"
    report["geometryScope"] = "All registered baked layers, including block-entity layers; not renderer or saved-state transforms."
    report["rawInventory"] = "inventory.json"
    report["textureInventory"] = "texture-inventory.json"
    for family_id, model in models.items():
        write_json(options.output / "models" / f"{family_id}.json",
                   dict(schemaVersion=1, families=[model]))
    write_json(options.output / "entities.json", dict(schemaVersion=1, entities=candidates))
    write_json(options.output / "report.json", report)
    write_json(options.output / "versions.json", dict(schemaVersion=1, versions=[
        dict(label=version, dataVersion=metadata["world_version"])]))
    (options.output / "README.md").write_text(
        "# Generated entity candidates\n\n"
        "Read report.json first. Models are baked layer geometry, with reviewed=false.\n"
        "entities.json contains only unambiguous main-layer/texture candidates;\n"
        "renderer transforms, NBT selectors, layers and poses require review.\n"
        "Existing source registrations have not been overwritten.\n", encoding="utf-8")
    if not report["entityRegistryAvailable"]:
        print("Historical profile: entity registry is not extracted; empty ID lists are not evidence of registry coverage.")
    print(f"Discovered {len(report['entityIds'])} entities, "
          f"{len(report['newEntityIds'])} new IDs, generated {len(models)} models "
          f"and {len(candidates)} entity candidates: {options.output}")
    print(f"Unsupported layers: {len(report['unsupportedLayers'])}; unresolved "
          f"associations: {len(report['unresolved'])}; renderer review required: "
          f"{len(report['rendererReviewRequired'])}")
    if options.require_complete and (report["newEntityIds"] or report["unsupportedLayers"]
                                     or report["unresolved"] or reviews_required(report)):
        raise ValueError("entity sync requires review; see report.json")
    return report


def reviews_required(report):
    return not report.get("entityRegistryAvailable", True) or bool(report["rendererReviewRequired"]) or any(
        not entry["versionCovered"] for entry in report["existingRegistrations"])


if __name__ == "__main__":
    try:
        run()
    except (ValueError, OSError, KeyError, zipfile.BadZipFile,
            subprocess.TimeoutExpired) as error:
        print(f"entity-sync: {error}", file=sys.stderr)
        sys.exit(1)
