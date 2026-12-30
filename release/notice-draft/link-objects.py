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


def owner(name, cargo):
    archive, sep, _ = name.partition(".rlib(")
    if sep:
        path = archive + ".rlib"
        if path in cargo:
            return "cargo", cargo[path]
        # Whole-program optimization links a copy without the Rust objects.
        if Path(path).name in cargo:
            return "cargo", cargo[Path(path).name]
        if "/rustlib/" in path:
            return "rust-sysroot", Path(archive).name.split("-")[0].removeprefix("lib")
        raise ValueError(f"missing Cargo artifact for {path}")
    if name.endswith(".tbd"):
        return "sdk-stub", Path(name).name
    archive, sep, _ = name.partition(".a(")
    if sep:
        return "native-archive", Path(archive).name + ".a"
    if name == "<internal>":
        return "linker", "synthesized/temporary"
    if "fino." in Path(name).name and name.endswith(".rcgu.o"):
        return "binary", "fino"
    if name == "linker synthesized" or Path(name).name == "symbols.o":
        return "linker", "synthesized/temporary"
    return "other-native", Path(name).name


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("map", type=Path)
    parser.add_argument("cargo_json", type=Path)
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
    totals = defaultdict(lambda: [0, 0, 0])
    for index, name in objects.items():
        counts = totals[owner(name, cargo)]
        counts[0] += 1
        counts[1] += index in live
        counts[2] += live[index]
    writer = csv.writer(sys.stdout, delimiter="\t", lineterminator="\n")
    writer.writerow(["origin", "component", "objects",
                     *(["objects_with_live_symbols", "live_symbols_nonzero_size"] if apple
                       else ["objects_with_bytes", "bytes"])])
    for key, counts in sorted(totals.items()):
        writer.writerow([*key, *counts])


if __name__ == "__main__":
    main()
