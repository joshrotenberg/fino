#!/usr/bin/env python3
"""Generate the third-party notices of the browser playground for #261.

The Rust crates, the Luau sources and the Rust standard library follow the rules
of generate.py. The parts of Emscripten follow the link map of the module."""

import argparse
import csv
from pathlib import Path
import re
import subprocess
import sys
import tomllib

import generate


TARGET = "wasm32-unknown-emscripten"
PLAYGROUND = ("fino-playground", ["--manifest-path", "crates/fino-playground/Cargo.toml"])
SUBJECT = ["The Fino playground module for {stem} contains or was built with the",
           "third-party components below. Fino's own license is in LICENSE, LICENSE-MIT and",
           "LICENSE-APACHE at https://github.com/joshrotenberg/fino."]
RUST_STD_SHA256 = "d5fa5823f4c8e272ed91f97b49c4d7845f8943e03db48925f980146192266452"
EMSCRIPTEN_VERSION = "4.0.23"
EMSCRIPTEN = "https://github.com/emscripten-core/emscripten/blob/7a5d93b50f6a3a35e85a0d2fc9e667b8498e6aed"
LLVM = "Apache-2.0 WITH LLVM-exception, with the older NCSA and MIT terms in the text"
# Name: version, license, license file, its SHA-256, the lines that apply, a note for the reader.
PARTS = {
    "emscripten": (
        EMSCRIPTEN_VERSION, "MIT OR NCSA", "LICENSE",
        "620a78084fc7ca97c0b5dea9abf891f3ffcadfdbf305276f099c9c4e12fc1d86", None,
        "The JavaScript that loads the module, with parts of Node.js, and support code in the module."),
    "musl": (
        "1.2.5", "MIT, with the permissive notices in the texts", "system/lib/libc/musl/COPYRIGHT",
        "f9bc4423732350eb0b3f7ed7e91d530298476f8fec0c6c427a1c04ade22655af", None,
        "Parts of the C library, as changed by Emscripten."),
    "dlmalloc": (
        "2.8.6", "Public domain (CC0-1.0)", "system/lib/dlmalloc.c",
        "c008dc3c2b005ba822efb1bf6187a9d7a6aecd096826c6f28c6f5ee62885053d", (51, 57),
        "The memory allocator, as changed by Emscripten."),
    "libc++": (
        "20.1.8", LLVM, "system/lib/libcxx/LICENSE.TXT",
        "539dd7aed86e8a4f12cbdd0e6c50c189c7d74847e4fecc64ce2c6ee3a01da38b", None,
        "Parts of the C++ library, as changed by Emscripten."),
    "libc++abi": (
        "20.1.8", LLVM, "system/lib/libcxxabi/LICENSE.TXT",
        "e2b35be49f7284a45b7baca8fc7b3ab7440e7902392b2528a457816b5bb2a15c", None,
        "C++ exceptions and type information, as changed by Emscripten."),
    "libunwind": (
        "20.1.8", LLVM, "system/lib/libunwind/LICENSE.TXT",
        "b5efebcaca80879234098e52d1725e6d9eb8fb96a19fce625d39184b705f7b6d", None,
        "Raises exceptions, as changed by Emscripten."),
    "compiler-rt": (
        "20.1.8", LLVM, "system/lib/compiler-rt/LICENSE.TXT",
        "1a8f1058753f1ba890de984e48f0242a3a5c29a6a8f2ed9fd813f36985387e8d", None,
        "Two support functions, as changed by Emscripten."),
}
# The component of each linked archive, without the variant in its name, and the
# places below system/lib with its sources. Emscripten's own code is in most of them.
ARCHIVES = {
    "libc.a": ("musl", ("libc", "pthread")),
    "libc_optz.a": ("musl", ("libc",)),
    "libstubs.a": ("emscripten", ("libc",)),
    "libnoexit.a": ("emscripten", ("libc",)),
    "libdlmalloc.a": ("dlmalloc", ("dlmalloc.c", "libc")),
    "libc++.a": ("libc++", ("libcxx/src",)),
    "libc++abi.a": ("libc++abi", ("libcxxabi/src",)),
    "libunwind.a": ("libunwind", ("libunwind/src",)),
    "libcompiler_rt.a": ("compiler-rt", ("compiler-rt",)),
}
# Rust libraries that the link names. The others are merged into one object.
RUST_LIBRARIES = {"libfino", "libmlua_sys", "libcompiler_builtins"}
MEMBER = re.compile(r"/([^/ ]+\.(?:a|rlib))\(([^()]+)\):\(")
# The license file of the component has these terms.
REFERS = re.compile(r"The Emscripten Authors|Part of the LLVM Project")


def linked_members(path):
    """Return the objects of each library in a map from wasm-ld."""
    with path.open(encoding="utf-8", errors="replace") as stream:
        if stream.readline().split() != ["Addr", "Off", "Size", "Out", "In", "Symbol"]:
            raise ValueError("expected a link map from wasm-ld")
        members = {match.groups() for line in stream if (match := MEMBER.search(line))}
    archives = {}
    for library, member in members:
        if library.endswith(".rlib"):
            if library.split("-")[0] not in RUST_LIBRARIES:
                raise ValueError(f"linked Rust library of unknown origin: {library}")
            continue
        archive = library.split("-")[0].removesuffix(".a") + ".a"
        if archive not in ARCHIVES:
            raise ValueError(f"linked archive without an entry in playground.py: {library}")
        archives.setdefault(archive, set()).add(member)
    if archives.keys() != ARCHIVES.keys():
        raise ValueError(f"archives no longer linked: {sorted(ARCHIVES.keys() - archives.keys())}")
    return archives


def member_sources(system, directories, member):
    """Every source that can be the one of an object. A few names occur twice."""
    stem = member.removesuffix(".o")
    found = [path for name in directories for path in generate.source_files(system / name)
             if path.stem == stem and path.suffix in {".c", ".cpp", ".S"}]
    if not found:
        raise ValueError(f"no source for the linked object {member}")
    return sorted(found)


def collect_emscripten(draft, emscripten, archives):
    version = (emscripten / "emscripten-version.txt").read_text().strip().strip('"')
    if version != EMSCRIPTEN_VERSION:
        raise ValueError(f"expected Emscripten {EMSCRIPTEN_VERSION}, not {version}")
    components = {}

    def add(name, path, data, checksum, lines=None, kind="source attribution"):
        source = dict(path=path, sha256=checksum, source_url=f"{EMSCRIPTEN}/{path}")
        draft.add_text(components[name], kind, source, data, include=True, lines=lines)

    for name, (version, license, path, checksum, lines, note) in PARTS.items():
        components[name] = draft.component(name, version, "native-input", f"{EMSCRIPTEN}/{path}",
                                           checksum, declared_license=license, reader_note=note)
        data = (emscripten / path).read_bytes()
        if generate.digest(data) != checksum:
            raise ValueError(f"pinned Emscripten input changed: {path} ({generate.digest(data)})")
        add(name, path, generate.source_excerpt(data, lines) if lines else data, checksum, lines, "license")

    system = emscripten / "system/lib"
    for archive, members in sorted(archives.items()):
        owner, directories = ARCHIVES[archive]
        for member in sorted(members):
            for source in member_sources(system, directories, member):
                data = source.read_bytes()
                for block, lines, _ in generate.source_headers(data):
                    if not REFERS.search(block.decode()):
                        add(owner, source.relative_to(emscripten).as_posix(), block,
                            generate.digest(data), lines)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--toolchain", required=True, type=Path, help="installed Rust 1.100.1 root")
    parser.add_argument("--registry-cache", required=True, type=Path, help="directory of .crate archives")
    parser.add_argument("--emscripten", required=True, type=Path, help="upstream/emscripten in the pinned SDK")
    parser.add_argument("--map", required=True, type=Path, help="link map of the module")
    parser.add_argument("--out", required=True, type=Path, help="notice file to write")
    args = parser.parse_args()
    try:
        toolchain = args.toolchain.resolve()
        cargo, env, host_triple = generate.pinned_toolchain(toolchain)
        generate.RUST_ARCHIVES["rust-std", TARGET] = RUST_STD_SHA256
        lock = tomllib.loads((generate.ROOT / "crates/fino-playground/Cargo.lock").read_text())
        locked = {(p["name"], p["version"]): p for p in lock["package"]}
        inputs = generate.load_inputs()
        known = {f"{name}-{version}" for name, version in locked}
        inputs["packages"] = {key: entry for key, entry in inputs["packages"].items() if key in known}
        archives = linked_members(args.map)
        draft, _ = generate.collect_target(
            TARGET, TARGET, PLAYGROUND, cargo, env, toolchain, host_triple, args.registry_cache,
            locked, inputs, generate.load_curated_texts(), {})
        collect_emscripten(draft, args.emscripten, archives)
        args.out.write_bytes(generate.proposed_notices(TARGET, draft, SUBJECT))
        generate.report(args.out, draft)
        writer = csv.writer(sys.stdout, delimiter="\t", lineterminator="\n")
        for archive, members in sorted(archives.items()):
            writer.writerow([archive, len(members), " ".join(sorted(members))])
    except (OSError, ValueError, KeyError, subprocess.CalledProcessError) as exc:
        parser.exit(1, f"notice draft failed: {exc}\n")


if __name__ == "__main__":
    main()
