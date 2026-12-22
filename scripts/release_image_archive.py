#!/usr/bin/env python3
"""Join the images of both platforms into one OCI archive (MEDULLA-CONTRACT-R053.11).

    release_image_archive.py digest <archive>
    release_image_archive.py join <out> <image name> <platform>=<archive>...

`digest` prints the manifest digest of a one-platform archive. `join` writes one
archive with every blob and an image index over the platforms, and prints the `images`
entry of candidate.json. The images stay in the candidate set and reach a registry only
after the sign-off. Equal inputs give equal bytes.
"""

from __future__ import annotations

import hashlib
import io
import json
import sys
import tarfile
from pathlib import Path

INDEX = "application/vnd.oci.image.index.v1+json"


def blobs(path: Path) -> tuple[dict, dict[str, bytes]]:
    """The one manifest entry of an archive and its blobs, each checked by digest."""
    with tarfile.open(path) as archive:
        files = {
            member.name: stream.read()
            for member in archive.getmembers()
            if (stream := archive.extractfile(member)) is not None
        }
    entries = json.loads(files["index.json"])["manifests"]
    if len(entries) != 1:
        raise SystemExit(f"{path.name} holds {len(entries)} images, not one")
    found = {}
    for name, content in files.items():
        if name.startswith("blobs/sha256/"):
            digest = f"sha256:{hashlib.sha256(content).hexdigest()}"
            if digest != f"sha256:{name.rpartition('/')[2]}":
                raise SystemExit(f"{path.name}: {name} has other bytes")
            found[digest] = content
    return entries[0], found


def join(out: Path, image: str, sources: dict[str, Path]) -> dict:
    entries: list[dict] = []
    content: dict[str, bytes] = {}
    for platform, path in sorted(sources.items()):
        entry, found = blobs(path)
        manifest = json.loads(found[entry["digest"]])
        config = json.loads(found[manifest["config"]["digest"]])
        if f"{config['os']}/{config['architecture']}" != platform:
            raise SystemExit(f"{path.name} is no image for {platform}")
        entries.append(
            {
                "mediaType": entry["mediaType"],
                "digest": entry["digest"],
                "size": len(found[entry["digest"]]),
                "platform": {
                    "os": config["os"],
                    "architecture": config["architecture"],
                },
            }
        )
        needed = [entry["digest"], manifest["config"]["digest"]]
        needed += [layer["digest"] for layer in manifest["layers"]]
        content |= {digest: found[digest] for digest in needed}
    index = {"schemaVersion": 2, "mediaType": INDEX, "manifests": entries}
    body = json.dumps(index, separators=(",", ":")).encode()
    digest = f"sha256:{hashlib.sha256(body).hexdigest()}"
    content[digest] = body
    top = {"mediaType": INDEX, "digest": digest, "size": len(body)}
    files = {
        "oci-layout": b'{"imageLayoutVersion":"1.0.0"}',
        "index.json": json.dumps({"schemaVersion": 2, "manifests": [top]}).encode(),
    }
    files |= {
        f"blobs/sha256/{name.removeprefix('sha256:')}": data
        for name, data in sorted(content.items())
    }
    with tarfile.open(out, "w", format=tarfile.PAX_FORMAT) as archive:
        for name, data in files.items():
            member = tarfile.TarInfo(name)
            member.size = len(data)
            archive.addfile(member, io.BytesIO(data))
    platforms = {
        f"{e['platform']['os']}/{e['platform']['architecture']}": e["digest"]
        for e in entries
    }
    return {"image": image, "file": out.name, "index": digest, "platforms": platforms}


def main(argv: list[str]) -> int:
    if argv[0] == "digest":
        print(blobs(Path(argv[1]))[0]["digest"])
        return 0
    sources = {k: Path(v) for k, _, v in (item.partition("=") for item in argv[3:])}
    print(json.dumps(join(Path(argv[1]), argv[2], sources)))
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
