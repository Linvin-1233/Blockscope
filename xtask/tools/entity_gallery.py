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
    if isinstance(value, dict) and set(value) == {"$nbt", "value"}:
        kind = value["$nbt"]
        payload = value["value"]
        scalar = {"byte": (1, "b"), "short": (2, "h"), "int": (3, "i"),
                  "long": (4, "q"), "float": (5, "f"), "double": (6, "d")}
        arrays = {"byte-array": (7, "b"), "int-array": (11, "i"), "long-array": (12, "q")}
        try:
            if kind in scalar:
                tag, encoding = scalar[kind]
                return tag, struct.pack(">" + encoding, payload)
            if kind in arrays and isinstance(payload, list):
                tag, encoding = arrays[kind]
                return tag, struct.pack(">i", len(payload)) + struct.pack(
                    ">" + encoding * len(payload), *payload)
        except (struct.error, TypeError) as error:
            raise ValueError(f"invalid typed NBT {kind}: {error}") from error
        raise ValueError(f"unsupported typed NBT value: {kind}")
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


def fixture(entity_id, data, version, block_state=None, block_entity=False):
    data = copy.deepcopy(data)
    if block_entity:
        data.update(id=entity_id, x=0, y=0, z=0)
    else:
        data.update(id=entity_id, Pos=[0.0, 0.0, 0.0])
        data.setdefault("Rotation", [0.0, 0.0])
    region = {"Position": {"x": 0, "y": 0, "z": 0},
              "Size": {"x": 1, "y": 1, "z": 1}, "DataVersion": version,
              "BlockStatePalette": [block_state or {"Name": "minecraft:air"}],
              "Entities": [] if block_entity else [data],
              "TileEntities": [data] if block_entity else []}
    kind, payload = nbt(region)
    # BlockStates is a long array, which ordinary JSON-like values cannot encode.
    payload = payload[:-1] + bytes([12]) + string("BlockStates") + struct.pack(">iq", 1, 0) + b"\x00"
    regions = bytes([kind]) + string("sample") + payload + b"\x00"
    fields = {"Version": 7, "SubVersion": 1, "MinecraftDataVersion": version,
              "Metadata": {"Name": "Synthetic catalog review", "RegionCount": 1,
                           "TotalVolume": 1, "TotalBlocks": int(block_state is not None)}}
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
            if entry["id"] == "minecraft:falling_block":
                data.setdefault("BlockState", {"Name": "minecraft:sand"})
            if entry["id"] == "minecraft:ominous_item_spawner":
                data.setdefault("item", {"id": "minecraft:diamond", "count": 1})
            if entry["id"] == "minecraft:text_display":
                data["text"] = json.dumps("Blockscope")
            yield variant, variant["id"], data, None
        except (ValueError, KeyError) as error:
            yield variant, variant["id"], {}, str(error)


def review_samples(entries, witnesses, cases, version):
    if cases is None:
        for entry in entries:
            for variant, name, data, error in samples(entry, witnesses):
                yield {"id": entry["id"], "sample": name, "data": data,
                       "expectedVariant": variant["id"], "kind": "entity",
                       "planningError": error,
                       "humanReview": {"status": "pending-user-review", "reviewer": None, "notes": ""}}
        return
    if cases.get("schemaVersion") != 1 or not isinstance(cases.get("samples"), list):
        raise ValueError("--cases requires schemaVersion=1 and a samples array")
    seen = set()
    for case in cases["samples"]:
        if case.get("dataVersion", version) != version:
            raise ValueError("case data version does not match the selected JAR/version")
        if case.get("kind", "entity") not in ("entity", "block-entity"):
            raise ValueError("case kind must be entity or block-entity")
        if not isinstance(case.get("data", {}), dict):
            raise ValueError("case saved data must be an object")
        if case.get("kind") == "block-entity" and not isinstance(case.get("blockState"), dict):
            raise ValueError("block-entity case requires a blockState object")
        key = (case.get("kind", "entity"), case["id"], case["sample"])
        if key in seen:
            raise ValueError(f"duplicate review case: {key}")
        seen.add(key)
        for reference in case.get("references", []):
            scheme = re.match(r"^[A-Za-z][A-Za-z0-9+.-]*:", reference)
            drive = re.match(r"^[A-Za-z]:[\\/]", reference)
            if (scheme and not drive) or reference.startswith(("//", "\\\\")):
                raise ValueError("review references must be local files, never network URLs")
        yield {**copy.deepcopy(case), "kind": case.get("kind", "entity"),
               "data": copy.deepcopy(case.get("data", {})),
               "humanReview": {"status": "pending-user-review", "reviewer": None, "notes": ""}}


def command(argv, output):
    result = subprocess.run([str(x) for x in argv], capture_output=True, timeout=180)
    output.with_suffix(".stderr.txt").write_bytes(result.stderr)
    output.write_bytes(result.stdout)
    if result.returncode:
        raise RuntimeError(f"command failed ({result.returncode}): {result.stderr.decode(errors='replace')[-1000:]}")
    return json.loads(result.stdout)


def write_report(output, report):
    (output / "report.json").write_text(json.dumps(report, indent=2, ensure_ascii=False), encoding="utf-8")
    checklist = {"schemaVersion": 1, "dataVersion": report["dataVersion"],
                 "visualApproval": "pending-user-review",
                 "samples": [{key: sample.get(key) for key in
                              ("caseId", "id", "sample", "kind", "directory",
                               "views", "references", "limitations", "error", "humanReview")}
                             for sample in report["samples"]]}
    (output / "review-checklist.json").write_text(
        json.dumps(checklist, indent=2, ensure_ascii=False), encoding="utf-8")
    body = ['<!doctype html><html lang="zh-CN"><meta charset="utf-8">',
            '<meta name="viewport" content="width=device-width,initial-scale=1">',
            '<title>实体逐项 review</title>',
            '<style>body{font:15px system-ui;margin:32px;background:#eee}section{background:white;padding:16px;margin:16px 0}',
            'img{width:256px;max-width:100%;height:auto;background:repeating-conic-gradient(#ddd 0 25%,#fff 0 50%) 0/16px 16px}',
            'figure{display:inline-block;vertical-align:top;margin:0 0 8px;max-width:100%}figcaption{font-size:13px;overflow-wrap:anywhere}',
            '.error{color:#a00}code{white-space:pre-wrap;overflow-wrap:anywhere}h2{font-size:18px}</style>',
            '<main><h1>实体逐项 review</h1><p>最终视觉验收由用户逐项完成；所有新项目均为待用户审阅。',
            '自动检查、生成图片和初步检查不构成批准。合成保存数据；CPU exact；静态姿态。',
            '每项保留可定位编号、NBT、审计、渲染日志和相机角度。</p>',
            '<p><a href="review-checklist.json">逐项审阅清单</a> · <a href="report.json">完整证据</a></p>',
            f'<p>数据版本 {report["dataVersion"]}，{len(report["samples"])} 项。</p>']
    for sample in report["samples"]:
        title = html.escape(sample["id"] + " / " + sample["sample"])
        body.append(f'<section id="{html.escape(sample.get("anchor", sample["directory"]), quote=True)}"><h2>{title}</h2>')
        body.append('<p><strong>用户验收：待审阅</strong> · <code>' +
                    html.escape(sample.get("caseId", title)) + '</code></p>')
        if sample.get("limitations"):
            body.append('<p>限制：' + html.escape(sample["limitations"]) + '</p>')
        if sample.get("references"):
            body.append('<h3>历史实现对照（不是原客户端）</h3>')
        for reference in sample.get("references", []):
            ref = html.escape(reference, quote=True)
            caption = html.escape(Path(reference).name)
            body.append(f'<figure><figcaption>历史实现 {caption}</figcaption><a href="{ref}"><img loading="lazy" src="{ref}" alt="{title} 历史实现对照"></a></figure>')
        if not sample.get("references"):
            body.append('<p>原客户端对照：未提供；不得据此宣称与原版一致。</p>')
        if sample.get("error"):
            body.append('<p class="error">' + html.escape(sample["error"]) + '</p>')
        codes = sorted({diagnostic["code"] for view in sample.get("render", [])
                        for diagnostic in view.get("renderReport", {}).get("diagnostics", [])})
        if codes:
            body.append('<p class="error">渲染诊断（仍需核查）：' + html.escape(", ".join(codes)) + '</p>')
        directory = html.escape(sample["directory"], quote=True)
        body.append('<h3>当前候选（待用户审阅）</h3>')
        body.append(f'<p><a href="{directory}/audit.json">保存字段与变体审计</a> · <a href="{directory}/render.json">渲染报告及诊断</a> · <a href="{directory}/case.json">本项完整记录</a></p>')
        for yaw in sample.get("views", []):
            body.append(f'<figure><figcaption>相机 yaw {yaw}°</figcaption><a href="{directory}/view-{yaw}.png"><img loading="lazy" src="{directory}/view-{yaw}.png" alt="{title} yaw {yaw}"></a></figure>')
        body.append('<details><summary>保存数据与状态</summary><code>' + html.escape(json.dumps(sample, ensure_ascii=False, indent=2)) + '</code></details></section>')
    body.append("</main></html>")
    (output / "index.html").write_text("\n".join(body), encoding="utf-8")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bin", type=Path, required=True)
    parser.add_argument("--jar", type=Path, required=True)
    parser.add_argument("--data-version", type=int, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--size", type=int, default=256)
    parser.add_argument("--id")
    parser.add_argument("--views", default="0,90,180,225,270")
    parser.add_argument("--witnesses", type=Path)
    parser.add_argument("--cases", type=Path,
                        help="versioned explicit entity/state and block-entity review cases")
    args = parser.parse_args()
    if not 64 <= args.size <= 4096:
        parser.error("--size must be 64..4096")
    try:
        views = [int(value) for value in args.views.split(",")]
        if len(views) < 2 or len(set(views)) != len(views):
            raise ValueError("views require at least two distinct integer angles")
    except ValueError as error:
        parser.error(str(error))
    binary, jar = args.bin.resolve(), args.jar.resolve()
    with __import__("zipfile").ZipFile(jar) as archive:
        metadata = json.loads(archive.read("version.json"))
    if metadata["world_version"] != args.data_version:
        parser.error("JAR world version does not match --data-version")
    witnesses = json.loads(args.witnesses.read_text(encoding="utf-8")) if args.witnesses else {}
    if not isinstance(witnesses, dict):
        parser.error("--witnesses must contain a JSON object")
    cases = json.loads(args.cases.read_text(encoding="utf-8")) if args.cases else None
    entries = inventory(args.data_version)
    try:
        planned = list(review_samples(entries, witnesses, cases, args.data_version))
    except (ValueError, KeyError) as error:
        parser.error(str(error))
    if args.id:
        planned = [sample for sample in planned if sample["id"] == args.id]
    if not planned:
        parser.error("no active review samples")
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=True)
    if any(output.iterdir()):
        parser.error("output must be empty; retain previous review evidence")
    report = {"schemaVersion": 1, "dataVersion": args.data_version, "version": metadata["id"],
              "visualApproval": "pending-user-review", "reviewed": False,
              "jarSha256": hashlib.sha256(jar.read_bytes()).hexdigest(),
              "binarySha256": hashlib.sha256(binary.read_bytes()).hexdigest(),
              "samples": []}
    audit_bin = ROOT / "target/debug/xtask.exe" if __import__("os").name == "nt" else ROOT / "target/debug/xtask"
    failures = 0
    for sample in planned:
        case_id = f'dv{args.data_version}/{sample["kind"]}/{sample["id"]}/{sample["sample"]}'
        slug = re.sub(r"[^a-zA-Z0-9_-]", "-", sample["id"] + "--" + sample["sample"])
        directory = slug + "-" + hashlib.sha256(case_id.encode()).hexdigest()[:8]
        path = output / directory
        path.mkdir()
        sample.update(caseId=case_id, directory=directory, anchor=directory, views=[])
        report["samples"].append(sample)
        try:
            if sample.get("planningError"):
                raise ValueError(sample["planningError"])
            source = path / "sample.litematic"
            source.write_bytes(fixture(sample["id"], sample["data"], args.data_version,
                                       sample.get("blockState"), sample["kind"] == "block-entity"))
            audit = command([audit_bin, "entity-fixture-audit", "--litematic", source,
                             "--jar", jar, "--json"], path / "audit.json")
            actual = audit.get("ids", {}).get(sample["id"], {}).get("variants", {})
            sample["actualVariants"] = actual
            expected = sample.get("expectedVariant")
            if expected is not None and actual != {expected: 1}:
                raise ValueError(f"witness selected {actual}, expected {expected}")
            sample["missingTextures"] = audit["missing_textures"]
            result = command([binary, "render", source, "--client-jar", jar,
                              "--output", path / "view.png", "--views", args.views,
                              "--width", args.size, "--height", args.size,
                              "--backend", "cpu", "--precision", "exact", "--lighting", "flat-v1",
                              "--background", "transparent", "--supersample", "1", "--threads", "1",
                              "--stream-mesh", "off", "--json"], path / "render.json")
            for yaw in views:
                image = path / f"view-{yaw}.png"
                if not image.is_file():
                    raise ValueError(f"render did not produce {image.name}")
            sample["views"] = views
            sample["render"] = result
            sample["automaticCheck"] = "render-command-and-view-files-present"
        except (RuntimeError, ValueError, OSError, subprocess.TimeoutExpired) as exc:
            sample["error"] = str(exc)
            failures += 1
        report["failures"] = failures
        (path / "case.json").write_text(json.dumps(sample, indent=2, ensure_ascii=False), encoding="utf-8")
        if len(report["samples"]) % 10 == 0 or sample.get("error"):
            write_report(output, report)
        print(f'{len(report["samples"])} {sample["id"]} {sample["sample"]}: {sample.get("error", "rendered; user review pending")}', flush=True)
    write_report(output, report)
    print(f"Gallery: {len(report['samples'])} samples, {failures} failures; {output / 'index.html'}")
    return 1 if failures else 0


if __name__ == "__main__":
    raise SystemExit(main())
