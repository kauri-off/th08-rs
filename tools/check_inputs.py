"""Identity of build tools, game files and recordings used by the local checks."""
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys


def git(*args):
    return subprocess.check_output(["git", *args], text=True).strip()


def main_dir():
    return Path(git("rev-parse", "--path-format=absolute", "--git-common-dir")).parent


def digest(values):
    return hashlib.sha256(json.dumps(values, sort_keys=True).encode()).hexdigest()


def toolchain():
    env = {k: v for k, v in os.environ.items() if k.startswith(
        ("RUST", "CARGO_PROFILE_", "CARGO_TARGET_", "CARGO_BUILD_", "CARGO_ENCODED_"))
        and k not in ("CARGO_BUILD_JOBS", "CARGO_TARGET_DIR")}
    versions = [subprocess.check_output([cmd, "-Vv"], text=True) for cmd in ("cargo", "rustc")]
    return digest([versions, env, os.environ.get("TH08_PUBLIC_SESSIONS_ONLY", "")])


def file_hash(path):
    with path.open('rb') as f:
        return hashlib.file_digest(f, 'sha256').hexdigest()


def recording(path):
    names = ['meta.txt', 'events.txt', 'polls.txt', 'input.txt', 'trace.txt.xz', 'trace.txt']
    files = [path / n for n in names if (path / n).is_file()]
    files += sorted(f for f in (path / "start").rglob("*") if f.is_file())
    return [(str(f.relative_to(path)), file_hash(f)) for f in files]


def inputs(kind):
    game = Path(os.environ.get("TH08_DIR") or os.environ["TH08_GAME_SRC"])
    data = {p.name: file_hash(p) for p in game.iterdir()
            if p.name.lower() in ("th08.dat", "th08.pak", "thbgm.dat", "thbgm.pak", "th08.cfg")}
    if not any(n.lower() in ("th08.dat", "th08.pak") for n in data):
        raise ValueError("missing game data")
    records = {}
    if kind == "batch":
        for name in ("ref500", "ref_b2"):
            manifest = Path("tools/batch", name + ".identical")
            records[name] = file_hash(manifest)
            for entry in manifest.read_text().splitlines():
                p = Path(os.environ["TH08_EXT_REPLAYS"], name, entry)
                records[name + "/" + entry] = recording(p)
        return digest([toolchain(), os.getenv("TH08_BATCH_PROFILE") or "release", data, records])
    for name in os.environ['SESSIONS'].split():
        root = "PRIVATE_SRC" if name in os.environ["PRIVATE_SESSIONS"].split() else "SESSION_SRC"
        records[name] = recording(Path(os.environ[root], name))
    if os.environ.get("PILOT_SRC"):
        for p in Path(os.environ["PILOT_SRC"]).glob("*/"):
            records["pilot/" + p.name] = recording(p)
    return digest([data, records])


def reference(mode, directory):
    manifest = directory / "digests.txt"
    metadata = directory / "reference.json"
    if mode == "freeze" and (not manifest.exists() or not metadata.exists()):
        return False
    data = {"inputs": inputs("arch"), "results": file_hash(manifest)}
    if mode == "compare":
        if not metadata.is_file():
            raise ValueError(f"{directory} has no reference metadata; freeze on the baseline first")
        saved = json.loads(metadata.read_text())
        if not all(saved.get(k) == v for k, v in data.items()):
            raise ValueError("reference recordings, game data or digests changed")
        return True
    data.update(tree=git("rev-parse", "HEAD^{tree}"), context=toolchain())
    if mode == "save":
        if git("status", "--porcelain"):
            raise ValueError("cannot cache a dirty reference")
        metadata.write_text(json.dumps(data, sort_keys=True) + "\n")
        return True
    return not git("status", "--porcelain") and json.loads(metadata.read_text()) == data


if __name__ == '__main__':
    try:
        if len(sys.argv) == 3:
            sys.exit(0 if reference(sys.argv[1], Path(sys.argv[2])) else 1)
        print(inputs(sys.argv[1]))
    except (OSError, KeyError, ValueError, subprocess.CalledProcessError) as e:
        sys.exit(f"cannot identify check inputs: {e}")
