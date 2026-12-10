"""Render isolated, reproducible catalog witnesses through the real CLI."""

import argparse
import copy
import hashlib
import html
import json
import math
from pathlib import Path
import re
import struct
import subprocess

ROOT = Path(__file__).resolve().parents[2]


def merge(target, source):
    for key, value in source.items():
        if isinstance(value, dict) and isinstance(target.get(key), dict):
            merge(target[key], value)
        else:
            target[key] = copy.deepcopy(value)
    return target


def put(target, path, value):
    keys = path.split(".")
    for key in keys[:-1]:
        match = re.fullmatch(r"([^\[]+)\[(\d+)\]", key)
        if match:
            name, index = match.group(1), int(match.group(2))
            entries = target.setdefault(name, [])
            while len(entries) <= index:
                entries.append({})
            target = entries[index]
        else:
            target = target.setdefault(key, {})
    key = keys[-1]
    match = re.fullmatch(r"([^\[]+)\[(\d+)\]", key)
    if match:
        name, index = match.group(1), int(match.group(2))
        entries = target.setdefault(name, [])
        while len(entries) <= index:
            entries.append({})
        entries[index] = value
    else:
        target[key] = value


def witness(predicate):
    if not predicate:
        return {}
    if "all" in predicate:
        result = {}
        for item in predicate["all"]:
            merge(result, witness(item))
        return result
    if "any" in predicate:
        return witness(predicate["any"][0])
    if "not" in predicate:
        raise ValueError("negative predicate needs an explicit witness")
    if predicate.get("exists") is False:
        return {}
    value = predicate.get("eq", predicate.get("in", [None])[0])
    if "lt" in predicate:
        value = math.ceil(predicate["lt"]) - 1
    if "gte" in predicate:
        value = math.ceil(predicate["gte"])
    if value is None:
        value = 1
    if "mask" in predicate:
        value = int(value) << predicate.get("shift", 0)
    result = {}
    put(result, predicate["path"], value)
    return result


def string(value):
    value = value.encode("utf-8")
    return struct.pack(">H", len(value)) + value


def nbt(value):
    if isinstance(value, bool):
        return 1, bytes([int(value)])
    if isinstance(value, str):
        return 8, string(value)
    if isinstance(value, int):
        return (3, struct.pack(">i", value)) if -(2**31) <= value < 2**31 else (4, struct.pack(">q", value))
    if isinstance(value, float):
        return 6, struct.pack(">d", value)
    if isinstance(value, list):
        values = [nbt(item) for item in value]
        kind = values[0][0] if values else 10
        if any(item[0] != kind for item in values):
            raise ValueError("NBT lists must have one type")
        return 9, bytes([kind]) + struct.pack(">i", len(values)) + b"".join(v for _, v in values)
    return 10, b"".join(bytes([kind]) + string(key) + payload
                        for key, val in value.items() for kind, payload in [nbt(val)]) + b"\x00"


def fixture(entity_id, data, version):
    data = copy.deepcopy(data)
    data.update(id=entity_id, Pos=[0.0, 0.0, 0.0], Rotation=[0.0, 0.0])
    region = {"Position": {"x": 0, "y": 0, "z": 0},
              "Size": {"x": 1, "y": 1, "z": 1}, "DataVersion": version,
              "BlockStatePalette": [{"Name": "minecraft:air"}],
              "Entities": [data], "TileEntities": []}
    kind, payload = nbt(region)
    # BlockStates is a long array, which ordinary JSON-like values cannot encode.
    payload = payload[:-1] + bytes([12]) + string("BlockStates") + struct.pack(">iq", 1, 0) + b"\x00"
    regions = bytes([kind]) + string("sample") + payload + b"\x00"
    fields = {"Version": 7, "SubVersion": 1, "MinecraftDataVersion": version,
              "Metadata": {"Name": "Synthetic catalog review", "RegionCount": 1,
                           "TotalVolume": 1, "TotalBlocks": 0}}
    _, payload = nbt(fields)
    return b"\x0a\x00\x00" + payload[:-1] + b"\x0a" + string("Regions") + regions + b"\x00"


def inventory(version):
    entries = []
    for path in sorted((ROOT / "crates/entity/data/entities").rglob("*.json")):
        entries.extend(json.loads(path.read_text(encoding="utf-8"))["entities"])
    entries = [e for e in entries if e["versions"]["min"] <= version
               and (e["versions"].get("max") is None or version <= e["versions"]["max"])]
    return sorted(entries, key=lambda e: e["id"])


def samples(entry, witnesses=None):
    witnesses = witnesses or {}
    for variant in entry["variants"]:
        key = entry["id"] + "/" + variant["id"]
        try:
            if key in witnesses:
                # An explicit witness replaces predicate synthesis, which cannot
                # express negated or otherwise unsatisfiable-by-construction cases.
                data = copy.deepcopy(witnesses[key])
            else:
                data = witness(variant.get("when"))
            model = variant["model"]
            if model["kind"] == "painting":
                for motive in model["motives"]:
                    sample = copy.deepcopy(data)
                    put(sample, model["motive"], "minecraft:" + motive)
                    yield variant, variant["id"] + "-" + motive, sample, None
                continue
            if entry["id"] in ["minecraft:item", "minecraft:item_display", "minecraft:item_frame", "minecraft:glow_item_frame"]:
                put(data, "item" if entry["id"] == "minecraft:item_display" else "Item",
                    {"id": "minecraft:diamond", "Count": 1, "count": 1})
            if entry["id"] == "minecraft:block_display":
                data["block_state"] = {"Name": "minecraft:stone"}
            if entry["id"] == "minecraft:text_display":
                data["text"] = json.dumps("Blockscope")
            yield variant, variant["id"], data, None
        except (ValueError, KeyError) as error:
            yield variant, variant["id"], {}, str(error)


def command(argv, output):
    result = subprocess.run([str(x) for x in argv], capture_output=True, timeout=180)
    output.with_suffix(".stderr.txt").write_bytes(result.stderr)
    output.write_bytes(result.stdout)
    if result.returncode:
        raise RuntimeError(f"command failed ({result.returncode}): {result.stderr.decode(errors='replace')[-1000:]}")
    return json.loads(result.stdout)


def write_report(output, report):
    (output / "report.json").write_text(json.dumps(report, indent=2, ensure_ascii=False), encoding="utf-8")
    body = ['<!doctype html><meta charset="utf-8"><title>实体逐项 review</title>',
            '<style>body{font:15px system-ui;margin:32px;background:#eee}section{background:white;padding:16px;margin:16px 0}',
            'img{width:256px;background:repeating-conic-gradient(#ddd 0 25%,#fff 0 50%) 0/16px 16px}',
            '.error{color:#a00}code{white-space:pre-wrap}h2{font-size:18px}</style>',
            '<h1>实体逐项 review</h1><p>合成保存数据；CPU exact；静态姿态；人工 review 待完成。',
            '不以图片存在或模型已登记证明精确度。每项保留 NBT、审计和渲染日志。</p>',
            f'<p>数据版本 {report["dataVersion"]}，{len(report["samples"])} 项。</p>']
    for sample in report["samples"]:
        title = html.escape(sample["id"] + " / " + sample["sample"])
        body.append(f'<section><h2>{title}</h2>')
        if sample.get("error"):
            body.append('<p class="error">' + html.escape(sample["error"]) + '</p>')
        directory = html.escape(sample["directory"], quote=True)
        for yaw in sample.get("views", []):
            body.append(f'<a href="{directory}/view-{yaw}.png"><img loading="lazy" src="{directory}/view-{yaw}.png" alt="{title} yaw {yaw}"></a>')
        body.append('<details><summary>保存数据与状态</summary><code>' + html.escape(json.dumps(sample, ensure_ascii=False, indent=2)) + '</code></details></section>')
    (output / "index.html").write_text("\n".join(body), encoding="utf-8")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bin", type=Path, required=True)
    parser.add_argument("--jar", type=Path, required=True)
    parser.add_argument("--data-version", type=int, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--size", type=int, default=256)
    parser.add_argument("--id")
    parser.add_argument("--witnesses", type=Path,
                        help="JSON object mapping '<entityId>/<variantId>' to saved NBT for "
                             "variants whose predicate cannot be synthesised")
    args = parser.parse_args()
    if not 64 <= args.size <= 4096:
        parser.error("--size must be 64..4096")
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=True)
    if any(output.iterdir()):
        parser.error("output must be empty; retain previous review evidence")
    binary, jar = args.bin.resolve(), args.jar.resolve()
    report = {"schemaVersion": 1, "dataVersion": args.data_version,
              "visualApproval": "pending-human-review", "jarSha256": hashlib.sha256(jar.read_bytes()).hexdigest(),
              "binarySha256": hashlib.sha256(binary.read_bytes()).hexdigest(), "samples": []}
    entries = inventory(args.data_version)
    if args.id:
        entries = [e for e in entries if e["id"] == args.id]
    if not entries:
        parser.error("no active entities")
    witnesses = {}
    if args.witnesses:
        witnesses = json.loads(args.witnesses.read_text(encoding="utf-8"))
        if not isinstance(witnesses, dict):
            parser.error("--witnesses must contain a JSON object")
    audit_bin = ROOT / "target/debug/xtask.exe" if __import__("os").name == "nt" else ROOT / "target/debug/xtask"
    failures = 0
    for entry in entries:
        for variant, name, data, error in samples(entry, witnesses):
            directory = re.sub(r"[^a-zA-Z0-9_-]", "-", entry["id"] + "--" + name)
            path = output / directory
            path.mkdir()
            sample = {"id": entry["id"], "sample": name, "expectedVariant": variant["id"],
                      "directory": directory, "data": data, "views": []}
            report["samples"].append(sample)
            try:
                if error:
                    raise ValueError(error)
                source = path / "sample.litematic"
                source.write_bytes(fixture(entry["id"], data, args.data_version))
                audit = command([audit_bin, "entity-fixture-audit", "--litematic", source,
                                 "--jar", jar, "--json"], path / "audit.json")
                actual = audit["ids"][entry["id"]]["variants"]
                if actual != {variant["id"]: 1}:
                    raise ValueError(f"witness selected {actual}, expected {variant['id']}")
                sample["missingTextures"] = audit["missing_textures"]
                result = command([binary, "render", source, "--client-jar", jar,
                                  "--output", path / "view.png", "--views", "0,90,225",
                                  "--width", args.size, "--height", args.size,
                                  "--backend", "cpu", "--precision", "exact", "--lighting", "flat-v1",
                                  "--background", "transparent", "--supersample", "1", "--threads", "1",
                                  "--stream-mesh", "off", "--json"], path / "render.json")
                sample["views"] = [0, 90, 225]
                sample["render"] = result
            except (RuntimeError, ValueError, OSError, subprocess.TimeoutExpired) as exc:
                sample["error"] = str(exc)
                failures += 1
            print(f'{len(report["samples"])} {entry["id"]} {name}: {sample.get("error", "rendered")}', flush=True)
        report["failures"] = failures
        write_report(output, report)
    print(f"Gallery: {len(report['samples'])} samples, {failures} failures; {output / 'index.html'}")
    return 1 if failures else 0


if __name__ == "__main__":
    raise SystemExit(main())
