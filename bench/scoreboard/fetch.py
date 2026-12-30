"""Download, verify and unpack the pinned runtimes and data sets.

Everything fetched is untrusted: an archive is only unpacked after its
SHA-256 matches the manifest, members that would land outside the target
directory are refused, and nothing from an archive is executed except the
runtime binary itself (and the one documented `make` for LuaJIT).
"""

from __future__ import annotations

import hashlib
import os
import shutil
import stat
import subprocess
import tarfile
import urllib.error
import urllib.request
import zipfile
from pathlib import Path, PurePosixPath

USER_AGENT = "fino-scoreboard"
UPSTREAM_BENCH_DIRS = ("bench/tests", "bench/micro_tests", "bench/gc")


class Unavailable(Exception):
    """A pinned download could not be produced; the reason is the message."""


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with open(path, "rb") as handle:
        for block in iter(lambda: handle.read(1 << 20), b""):
            digest.update(block)
    return digest.hexdigest()


def download(url: str, target: Path, expected: str, offline: bool, log) -> None:
    """Leave a file at `target` whose SHA-256 is `expected`, or raise Unavailable."""
    if target.exists() and sha256_file(target) == expected:
        return
    if offline:
        raise Unavailable(f"not in the cache and --offline was given: {url}")
    log(f"fetch {url}")
    target.parent.mkdir(parents=True, exist_ok=True)
    partial = target.with_name(target.name + ".part")
    request = urllib.request.Request(url, headers={"User-Agent": USER_AGENT})
    try:
        with urllib.request.urlopen(request, timeout=120) as response, open(partial, "wb") as out:
            shutil.copyfileobj(response, out, 1 << 20)
    except (urllib.error.URLError, OSError) as error:
        partial.unlink(missing_ok=True)
        raise Unavailable(f"download failed: {url}: {error}") from None
    actual = sha256_file(partial)
    if actual != expected:
        partial.unlink()
        raise Unavailable(f"SHA-256 mismatch for {url}: manifest pins {expected}, download is {actual}")
    partial.replace(target)


def _safe_relative(name: str) -> PurePosixPath | None:
    path = PurePosixPath(name)
    if path.is_absolute() or ".." in path.parts or not path.parts:
        return None
    return path


def unpack(archive: Path, kind: str, target: Path) -> None:
    """Unpack a verified archive into a fresh directory."""
    if target.exists():
        shutil.rmtree(target)
    target.mkdir(parents=True)
    if kind == "zip":
        with zipfile.ZipFile(archive) as bundle:
            for info in bundle.infolist():
                relative = _safe_relative(info.filename)
                if relative is None:
                    raise Unavailable(f"{archive.name}: refusing member {info.filename!r}")
                destination = target.joinpath(*relative.parts)
                if info.is_dir():
                    destination.mkdir(parents=True, exist_ok=True)
                    continue
                destination.parent.mkdir(parents=True, exist_ok=True)
                with bundle.open(info) as source, open(destination, "wb") as out:
                    shutil.copyfileobj(source, out, 1 << 20)
                mode = (info.external_attr >> 16) & 0o777
                if mode & stat.S_IXUSR:
                    destination.chmod(0o755)
    elif kind == "tar":
        with tarfile.open(archive) as bundle:
            bundle.extractall(target, filter="data")
    else:
        raise Unavailable(f"{archive.name}: unknown archive kind {kind!r}")


def fetch_runtime(runtime_id: str, spec: dict, cache: Path, offline: bool, log) -> Path:
    """Return the path of a verified runtime binary, downloading it when needed."""
    if "unavailable" in spec:
        raise Unavailable(spec["unavailable"])
    asset = spec["asset"]
    home = cache / "runtimes" / runtime_id
    archive = home / "download" / asset["url"].rsplit("/", 1)[-1]
    tree = home / asset["sha256"][:16]
    binary = tree / asset["binary"]
    if binary.exists():
        return binary
    download(asset["url"], archive, asset["sha256"], offline, log)
    unpack(archive, asset["archive"], tree)
    if "build" in asset:
        jobs = str(os.cpu_count() or 1)
        command = [part.format(dir=tree, jobs=jobs) for part in asset["build"]]
        if shutil.which(command[0]) is None:
            shutil.rmtree(tree)
            raise Unavailable(f"needs `{command[0]}` to build from source, and it is not installed")
        log(f"build {runtime_id}: {' '.join(command)}")
        built = subprocess.run(command, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
        if built.returncode != 0 or not binary.exists():
            (home / "build.log").write_text(built.stdout)
            shutil.rmtree(tree)
            raise Unavailable(f"build failed (exit {built.returncode}); log in {home / 'build.log'}")
    if not binary.exists():
        shutil.rmtree(tree)
        raise Unavailable(f"archive has no {asset['binary']}")
    binary.chmod(0o755)
    return binary


def fetch_data(name: str, spec: dict, cache: Path, offline: bool, log) -> Path:
    target = cache / "data" / name
    download(spec["url"], target, spec["sha256"], offline, log)
    return target


def held_back(path: str, rule: dict) -> bool:
    """True for an upstream file the scoreboard must skip without reading."""
    digest = hashlib.sha256((rule["prefix"] + path).encode()).digest()
    return digest[0] < rule["threshold"]


def fetch_upstream_bench(spec: dict, rule: dict, cache: Path, offline: bool, log) -> tuple[Path, dict]:
    """Unpack upstream's bench programs, minus the held-back ones.

    The held-back filter runs on member names while the archive is streamed:
    a held-back file is never written to disk, and the archive itself is
    deleted as soon as the kept files are out, so nothing can read it later.
    Returns the directory and {"kept": [...], "held_back": count}.
    """
    import json

    tree = cache / "data" / ("luau-bench-" + spec["sha256"][:16])
    index_path = tree / "index.json"
    if index_path.exists():
        return tree, json.loads(index_path.read_text())
    archive = cache / "data" / "luau-source.tar.gz"
    download(spec["url"], archive, spec["sha256"], offline, log)
    if tree.exists():
        shutil.rmtree(tree)
    tree.mkdir(parents=True)
    kept: list[str] = []
    skipped = 0
    try:
        with tarfile.open(archive, "r|gz") as bundle:
            for member in bundle:
                parts = PurePosixPath(member.name).parts[1:]  # drop "luau-<tag>/"
                if not parts or parts[0] != "bench" or not member.isfile():
                    continue
                relative = "/".join(parts)
                if _safe_relative(relative) is None:
                    continue
                if held_back(relative, rule):
                    skipped += 1
                    continue
                source = bundle.extractfile(member)
                destination = tree.joinpath(*parts)
                destination.parent.mkdir(parents=True, exist_ok=True)
                with open(destination, "wb") as out:
                    shutil.copyfileobj(source, out)
                kept.append(relative)
    finally:
        archive.unlink(missing_ok=True)
    index = {"kept": sorted(kept), "held_back": skipped}
    index_path.write_text(json.dumps(index, indent=1))
    return tree, index
