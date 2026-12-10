"""Verified official launcher downloads for the entity sync tool (stdlib only)."""

import hashlib
import json
from pathlib import Path
import re
import urllib.request

MANIFEST = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json"


def read_url(url):
    if not url.startswith("https://"):
        raise ValueError("downloads require HTTPS")
    request = urllib.request.Request(url, headers={"User-Agent": "Blockscope-entity-sync/1"})
    with urllib.request.urlopen(request, timeout=120) as response:
        return response.read()


def verify_file(path, expected_sha1, expected_size):
    data = path.read_bytes()
    if len(data) != expected_size or hashlib.sha1(data).hexdigest() != expected_sha1:
        raise ValueError(f"download checksum/size mismatch: {path.name}")


def download(record, destination):
    if not re.fullmatch(r"[0-9a-f]{40}", record["sha1"]):
        raise ValueError("invalid SHA-1 in launcher metadata")
    if destination.exists():
        try:
            verify_file(destination, record["sha1"], record["size"])
            return destination
        except ValueError:
            pass
    destination.parent.mkdir(parents=True, exist_ok=True)
    data = read_url(record["url"])
    if (len(data) != record["size"]
            or hashlib.sha1(data).hexdigest() != record["sha1"]):
        raise ValueError(f"download checksum/size mismatch: {destination.name}")
    temporary = destination.with_suffix(destination.suffix + ".download")
    temporary.write_bytes(data)
    temporary.replace(destination)
    return destination


def resolve_version(version):
    manifest = json.loads(read_url(MANIFEST))
    version_id = manifest["latest"]["release"] if version == "latest" else version
    records = [v for v in manifest["versions"] if v["id"] == version_id]
    if len(records) != 1:
        raise ValueError(f"official version not found: {version_id}")
    record = records[0]
    raw = read_url(record["url"])
    if hashlib.sha1(raw).hexdigest() != record["sha1"]:
        raise ValueError("version metadata checksum mismatch")
    metadata = json.loads(raw)
    return metadata


def acquire(version, cache):
    metadata = resolve_version(version)
    cache.mkdir(parents=True, exist_ok=True)
    client = metadata["downloads"]["client"]
    jar = download(client, cache / f"{client['sha1']}.jar")
    libraries = cache / f"libraries-{client['sha1']}"
    libraries.mkdir(exist_ok=True)
    for lib in metadata["libraries"]:
        artifact = lib.get("downloads", {}).get("artifact")
        if artifact:
            download(artifact, libraries / f"{artifact['sha1']}.jar")
    return jar, libraries, metadata
