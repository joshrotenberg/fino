"""Summarize one Apple or LLD link map using the Cargo JSON from its native build.

An Apple map counts the symbols that each object contributes. An LLD map counts
the bytes, because it lists input sections and the shipped runner has no symbols.
"""

import argparse
import csv
import json
import re
import sys
from collections import Counter, defaultdict
from pathlib import Path


def read_apple_map(path):
    objects, live = {}, Counter()
    section = None
    with path.open("rb") as stream:
        for line in stream:
            if line.startswith(b"# Dead Stripped Symbols:"):
                break
            if line.startswith(b"# Object files:"):
                section = "objects"
            elif line.startswith(b"# Sections:"):
                section = None
            elif line.startswith(b"# Symbols:"):
                section = "symbols"
            elif section == "objects":
                match = re.match(rb"^\[\s*(\d+)\] (.+)", line)
                if match:
                    objects[int(match[1])] = match[2].decode()
            elif section == "symbols":
                match = re.match(rb"^0x[\da-f]+\s+0x([\da-f]+)\s+\[\s*(\d+)\]", line, re.I)
                if match and int(match[1], 16):
                    live[int(match[2])] += 1
    if not live or not objects or not live.keys() <= objects.keys():
        raise ValueError("expected indexed Apple linker inputs and live symbols")
    return objects, live


def read_lld_map(path):
    """Return the inputs with the bytes that each one adds to the loaded image."""
    objects, live = {}, Counter()
    addressed = False
    with path.open(encoding="utf-8", errors="replace") as stream:
        for line in stream:
            # VMA, LMA, size and alignment, then output section, input section or symbol by indent.
            match = re.match(r"\s*([\da-f]+)\s+[\da-f]+\s+([\da-f]+)\s+\d+( +)(\S.*)", line)
            if not match:
                continue
            address, size, indent, name = match.groups()
            if len(indent) < 9:
                # Sections without an address, such as debug information, are not loaded.
                addressed = int(address, 16) != 0
            elif len(indent) < 17 and addressed:
                source, sep, _ = name.rpartition(":(")
                if sep:
                    index = objects.setdefault(source, len(objects))
                    live[index] += int(size, 16)
    if not live:
        raise ValueError("expected LLD input sections")
    return {index: name for name, index in objects.items()}, +live


ROOT = Path(__file__).resolve().parents[2]
# The C++ sources that crates/fino/build.rs compiles into Fino's own package.
FINO_NATIVE = Counter(path.stem for tree in ("vendor/luau-analysis", "crates/fino/native")
                      for path in (ROOT / tree).rglob("*.cpp"))


def owner(name, cargo, unused):
    archive, sep, member = name.partition(".rlib(")
    if sep:
        path = archive + ".rlib"
        # Whole-program optimization links a copy without the Rust objects.
        package = cargo.get(path) or cargo.get(Path(path).name)
        if package:
            if package.startswith("fino@") and not member.endswith(".rcgu.o)"):
                # A second object of the same name comes from another source file.
                source = member.removesuffix(".o)").partition("-")[2]
                unused[source] -= 1
                if unused[source] < 0:
                    package += f"({member}"
            return "cargo", package
        if "/rustlib/" in path:
            return "rust-sysroot", Path(archive).name.split("-")[0].removeprefix("lib")
        raise ValueError(f"missing Cargo artifact for {path}")
    if name.endswith(".tbd"):
        return "sdk-stub", Path(name).name
    archive, sep, member = name.partition(".a(")
    if sep:
        component = Path(archive).name + ".a"
        # These two members hold fast_float and Ryu, which need notices of their own.
        if member in ("floating_from_chars.o)", "floating_to_chars.o)"):
            component += f"({member}"
        return "native-archive", component
    if name == "<internal>":
        return "linker", "synthesized/temporary"
    if "fino." in Path(name).name and name.endswith(".rcgu.o"):
        return "binary", "fino"
    if name == "linker synthesized" or Path(name).name == "symbols.o":
        return "linker", "synthesized/temporary"
    return "other-native", Path(name).name


def check_notices(path, linked):
    """Require a notice entry for each linked package and archive, and no object of unknown origin."""
    listed = set(path.read_text(encoding="utf-8").partition("\n" + "=" * 80)[0].splitlines())
    # libgcc_s.a is the build script's name for its copy of libgcc_eh.a.
    archives = {"libstdc++.a": "gcc-runtime-libraries 13.3.0", "libgcc_s.a": "gcc-runtime-libraries 13.3.0",
                "libgcc_eh.a": "gcc-runtime-libraries 13.3.0", "libgcc.a": "gcc-runtime-libraries 13.3.0"}
    # Startup files of the C library and GCC, with the terms in native-evidence.md.
    startup = {"Scrt1.o", "crti.o", "crtn.o", "crtbeginS.o", "crtendS.o"}
    missing = []
    for origin, component in linked:
        if origin == "cargo":
            if component.startswith("fino@") and "(" not in component:
                continue
            entry = component.replace("@", " ")
        elif origin == "native-archive":
            entry = archives.get(component)
        elif origin == "other-native" and component not in startup:
            entry = None
        else:
            continue
        if entry not in listed:
            missing.append(component)
    if missing:
        sys.exit(f"no entry in {path} for: {', '.join(missing)}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("map", type=Path)
    parser.add_argument("cargo_json", type=Path)
    parser.add_argument("--notices", type=Path, help="fail when this notice file lacks a linked component")
    args = parser.parse_args()
    cargo = {}
    with args.cargo_json.open() as stream:
        for line in stream:
            event = json.loads(line)
            if event["reason"] == "compiler-artifact":
                identity = event["package_id"].rsplit("#", 1)[-1]
                if "@" not in identity:
                    identity = f"{event['target']['name']}@{identity}"
                for path in event["filenames"]:
                    cargo[path] = cargo[Path(path).name] = identity
    with args.map.open("rb") as stream:
        apple = stream.readline().startswith(b"# Path:")
    objects, live = (read_apple_map if apple else read_lld_map)(args.map)
    unused = FINO_NATIVE.copy()
    totals = defaultdict(lambda: [0, 0, 0])
    for index, name in objects.items():
        counts = totals[owner(name, cargo, unused)]
        counts[0] += 1
        counts[1] += index in live
        counts[2] += live[index]
    writer = csv.writer(sys.stdout, delimiter="\t", lineterminator="\n")
    writer.writerow(["origin", "component", "objects",
                     *(["objects_with_live_symbols", "live_symbols_nonzero_size"] if apple
                       else ["objects_with_bytes", "bytes"])])
    for key, counts in sorted(totals.items()):
        writer.writerow([*key, *counts])
    if args.notices:
        check_notices(args.notices, [key for key, counts in sorted(totals.items()) if counts[1]])


if __name__ == "__main__":
    main()
