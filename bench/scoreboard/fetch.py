"""Download, verify and unpack the pinned runtimes and data sets.

Everything fetched is untrusted. A runtime archive is unpacked only after its
SHA-256 matches the manifest, members that would land outside the target
directory are refused, and nothing from an archive is executed except the
runtime binary itself (and the one documented `make` for LuaJIT).

Nothing half-done is left where a later run would use it: downloads and
unpacked trees are built under a `.part-<pid>` or `.partial-<pid>` name and
renamed into place when complete, the temporary name is removed when the work
is interrupted, and `clean_stale` removes what a killed run left behind. An
unpacked tree is used again only if it still has the digest recorded when it
was unpacked.

Use one cache directory from one run at a time.
"""

from __future__ import annotations

import hashlib
import json
import os
import shutil
import stat
import subprocess
import tarfile
import urllib.error
import urllib.request
import zipfile
import zlib
from pathlib import Path, PurePosixPath

USER_AGENT = "fino-scoreboard"
UPSTREAM_BENCH_DIRS = ("bench/tests", "bench/micro_tests", "bench/gc")
BROKEN_DOWNLOAD = (urllib.error.URLError, OSError, EOFError, tarfile.TarError, zlib.error)


class Unavailable(Exception):
    """A pinned download could not be produced; the reason is the message."""


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with open(path, "rb") as handle:
        for block in iter(lambda: handle.read(1 << 20), b""):
            digest.update(block)
    return digest.hexdigest()


def open_url(url: str):
    request = urllib.request.Request(url, headers={"User-Agent": USER_AGENT})
    return urllib.request.urlopen(request, timeout=120)


def remove(path: Path) -> None:
    """Remove a file, a link or a whole directory, if it is there."""
    if path.is_dir() and not path.is_symlink():
        shutil.rmtree(path, ignore_errors=True)
    else:
        path.unlink(missing_ok=True)


def clean_stale(cache: Path) -> int:
    """Remove what an interrupted run left in the cache; return how many.

    That is every `.part-*` download and `.partial-*` tree, and the luau
    source archive that versions before the streamed fetch kept on disk for a
    moment. Each is removed by name, without being opened."""
    stale: list[Path] = []
    for directory in [cache / "data", *(cache / "runtimes").glob("*"), *(cache / "runtimes").glob("*/download")]:
        if directory.is_dir():
            stale.extend(entry for entry in directory.iterdir()
                         if ".part-" in entry.name or ".partial-" in entry.name or entry.name.endswith(".part"))
    stale.extend((cache / "data").glob("luau-source.tar.gz*"))
    for entry in set(stale):
        remove(entry)
    return len(set(stale))


def download(url: str, target: Path, expected: str, offline: bool, log) -> None:
    """Leave a file at `target` whose SHA-256 is `expected`, or raise Unavailable."""
    if target.exists() and sha256_file(target) == expected:
        return
    if offline:
        raise Unavailable(f"not in the cache and --offline was given: {url}")
    log(f"fetch {url}")
    target.parent.mkdir(parents=True, exist_ok=True)
    partial = target.with_name(f"{target.name}.part-{os.getpid()}")
    digest = hashlib.sha256()
    try:
        with open_url(url) as response, open(partial, "wb") as out:
            for block in iter(lambda: response.read(1 << 20), b""):
                digest.update(block)
                out.write(block)
        if digest.hexdigest() != expected:
            raise Unavailable(f"SHA-256 mismatch for {url}: manifest pins {expected}, download is {digest.hexdigest()}")
        partial.replace(target)
    except BROKEN_DOWNLOAD as error:
        raise Unavailable(f"download failed: {url}: {error}") from None
    finally:
        partial.unlink(missing_ok=True)  # also on Ctrl-C; gone already after a successful rename


def _safe_relative(name: str) -> PurePosixPath | None:
    path = PurePosixPath(name)
    if path.is_absolute() or ".." in path.parts or not path.parts:
        return None
    return path


def unpack(archive: Path, kind: str, target: Path) -> None:
    """Unpack a verified archive into `target`, which must not exist yet."""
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


# --------------------------------------------------------------------------
# Unpacked trees: built aside, renamed into place, checked on every use


def tree_digest(root: Path) -> str:
    """One SHA-256 over every file under `root`: its path, whether it is
    executable, and its contents (for a symbolic link, its target)."""
    digest = hashlib.sha256()
    entries = []
    for directory, names, files in os.walk(root):
        names.sort()
        entries.extend(Path(directory, name) for name in files)
        entries.extend(Path(directory, name) for name in names if Path(directory, name).is_symlink())
    for path in sorted(entries):
        relative = path.relative_to(root).as_posix()
        if path.is_symlink():
            line = f"link {relative} -> {os.readlink(path)}"
        else:
            executable = "x" if path.stat().st_mode & stat.S_IXUSR else "-"
            line = f"file {executable} {relative} {sha256_file(path)}"
        digest.update(line.encode("utf-8", "surrogateescape") + b"\n")
    return digest.hexdigest()


def _seal_path(tree: Path) -> Path:
    return tree.with_name(tree.name + ".tree-sha256")


def publish_tree(partial: Path, tree: Path) -> None:
    """Move a finished tree into place and record its digest beside it. The
    record is written last, so a tree without one is known to be unfinished."""
    digest = tree_digest(partial)
    remove(_seal_path(tree))
    remove(tree)
    partial.rename(tree)
    pending = _seal_path(tree).with_name(f"{_seal_path(tree).name}.part-{os.getpid()}")
    pending.write_text(digest + "\n")
    pending.replace(_seal_path(tree))


def tree_intact(tree: Path) -> bool:
    """True when `tree` still has the digest recorded when it was unpacked.

    This catches an unpack that was cut short and files that changed since.
    It is not a defence against someone who can write to the cache: they can
    rewrite the record too."""
    try:
        recorded = _seal_path(tree).read_text().strip()
    except OSError:
        return False
    return tree.is_dir() and tree_digest(tree) == recorded


def fetch_runtime(runtime_id: str, spec: dict, cache: Path, offline: bool, log) -> Path:
    """Return the path of a verified runtime binary, downloading it when needed."""
    if "unavailable" in spec:
        raise Unavailable(spec["unavailable"])
    asset = spec["asset"]
    home = cache / "runtimes" / runtime_id
    archive = home / "download" / asset["url"].rsplit("/", 1)[-1]
    tree = home / asset["sha256"][:16]
    binary = tree / asset["binary"]
    if binary.exists() and tree_intact(tree):
        return binary
    if tree.exists():
        log(f"{runtime_id}: the unpacked tree has no matching digest record; unpacking the archive again")
    download(asset["url"], archive, asset["sha256"], offline, log)
    partial = tree.with_name(f"{tree.name}.partial-{os.getpid()}")
    try:
        unpack(archive, asset["archive"], partial)
        built = partial / asset["binary"]
        if "build" in asset:
            jobs = str(os.cpu_count() or 1)
            command = [part.format(dir=partial, jobs=jobs) for part in asset["build"]]
            if shutil.which(command[0]) is None:
                raise Unavailable(f"needs `{command[0]}` to build from source, and it is not installed")
            log(f"build {runtime_id}: {' '.join(command)}")
            run = subprocess.run(command, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
            if run.returncode != 0 or not built.exists():
                (home / "build.log").write_text(run.stdout)
                raise Unavailable(f"build failed (exit {run.returncode}); log in {home / 'build.log'}")
        if not built.exists():
            raise Unavailable(f"archive has no {asset['binary']}")
        built.chmod(0o755)
        publish_tree(partial, tree)
    finally:
        remove(partial)  # gone already after a successful rename
    return binary


def fetch_data(name: str, spec: dict, cache: Path, offline: bool, log) -> Path:
    target = cache / "data" / name
    download(spec["url"], target, spec["sha256"], offline, log)
    return target


# --------------------------------------------------------------------------
# Upstream Luau bench programs, minus the held-back ones


def held_back(path: str, rule: dict) -> bool:
    """True for an upstream file the scoreboard must skip without reading."""
    digest = hashlib.sha256((rule["prefix"] + path).encode()).digest()
    return digest[0] < rule["threshold"]


class HashingReader:
    """Pass reads through to `raw` and keep a SHA-256 of every byte read."""

    def __init__(self, raw):
        self.raw = raw
        self.digest = hashlib.sha256()

    def read(self, size: int = -1) -> bytes:
        block = self.raw.read(size)
        self.digest.update(block)
        return block


def filter_bench(stream, target: Path, rule: dict) -> tuple[list[str], int]:
    """Read a luau source tarball from `stream` and write the bench files that
    are not held back under `target`. Returns (kept paths, held-back count).

    `stream` is read once, front to back, and never stored. The held-back
    test runs on each member's name. The bytes of a held-back member pass
    through the decompressor on the way to the next member, as they must in
    a stream; they are not handed to this code, kept or written anywhere."""
    kept: list[str] = []
    skipped = 0
    with tarfile.open(fileobj=stream, mode="r|gz") as bundle:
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
            destination = target.joinpath(*parts)
            destination.parent.mkdir(parents=True, exist_ok=True)
            with bundle.extractfile(member) as source, open(destination, "wb") as out:
                shutil.copyfileobj(source, out)
            kept.append(relative)
    return sorted(kept), skipped


def fetch_upstream_bench(spec: dict, rule: dict, cache: Path, offline: bool, log) -> tuple[Path, dict]:
    """Return upstream's bench programs, minus the held-back ones.

    The source archive is filtered while it downloads: it is never written
    to disk, whole or in part, and neither is any held-back file. Because the
    SHA-256 of the archive is only known at its last byte, the kept files are
    written to a `.partial-<pid>` directory first; that directory becomes the
    tree only when the digest matches the manifest, and is deleted otherwise
    (also when the download is interrupted). Nothing reads it before then.
    Returns the directory and {"kept": [...], "held_back": count}.
    """
    tree = cache / "data" / ("luau-bench-" + spec["sha256"][:16])
    index_path = tree / "index.json"
    if index_path.exists() and tree_intact(tree):
        return tree, json.loads(index_path.read_text())
    if offline:
        raise Unavailable(f"not in the cache and --offline was given: {spec['url']}")
    if tree.exists():
        log("luau-bench: the unpacked tree has no matching digest record; fetching it again")
    log(f"fetch {spec['url']} (filtered while it streams)")
    partial = tree.with_name(f"{tree.name}.partial-{os.getpid()}")
    partial.mkdir(parents=True)
    try:
        with open_url(spec["url"]) as response:
            reader = HashingReader(response)
            kept, skipped = filter_bench(reader, partial, rule)
            while reader.read(1 << 20):  # the bytes after the last member count towards the digest
                pass
        actual = reader.digest.hexdigest()
        if actual != spec["sha256"]:
            raise Unavailable(f"SHA-256 mismatch for {spec['url']}: manifest pins {spec['sha256']}, download is {actual}")
        index = {"kept": kept, "held_back": skipped}
        (partial / "index.json").write_text(json.dumps(index, indent=1))
        publish_tree(partial, tree)
    except BROKEN_DOWNLOAD as error:
        raise Unavailable(f"download failed: {spec['url']}: {error}") from None
    finally:
        remove(partial)  # gone already after a successful rename
    return tree, index
