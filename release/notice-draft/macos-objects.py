"""Summarize one Apple link map using the Cargo JSON from its native build."""

import argparse
import csv
import json
import re
import sys
from collections import Counter, defaultdict
from pathlib import Path


def read_symbols(path):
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


def owner(name, cargo):
    archive, sep, _ = name.partition(".rlib(")
    if sep:
        path = archive + ".rlib"
        if path in cargo:
            return "cargo", cargo[path]
        if "/rustlib/" in path:
            return "rust-sysroot", Path(archive).name.split("-")[0].removeprefix("lib")
        raise ValueError(f"missing Cargo artifact for {path}")
    if name.endswith(".tbd"):
        return "sdk-stub", Path(name).name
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
                    cargo[path] = identity
    objects, live = read_symbols(args.map)
    totals = defaultdict(lambda: [0, 0, 0])
    for index, name in objects.items():
        counts = totals[owner(name, cargo)]
        counts[0] += 1
        counts[1] += index in live
        counts[2] += live[index]
    writer = csv.writer(sys.stdout, delimiter="\t", lineterminator="\n")
    writer.writerow(["origin", "component", "objects", "objects_with_live_symbols", "live_symbols_nonzero_size"])
    for key, counts in sorted(totals.items()):
        writer.writerow([*key, *counts])


if __name__ == "__main__":
    main()
