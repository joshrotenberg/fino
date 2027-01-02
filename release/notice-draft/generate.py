#!/usr/bin/env python3
"""Generate offline third-party notice drafts for Fino #144."""

import argparse
from collections import defaultdict
import csv
import hashlib
from html.parser import HTMLParser
import io
import json
import os
from pathlib import Path, PurePosixPath
import re
import subprocess
import tempfile
import tarfile
import tomllib
from urllib.parse import quote


HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
FINO_VERSION = tomllib.loads((ROOT / "crates/fino/Cargo.toml").read_text())["package"]["version"]
RUST_VERSION = "1.100.1"
RUST_COMMIT = "20ddd01716a87c0fcf06ae4752d85a4abc15bcdf"
# From https://static.rust-lang.org/dist/channel-rust-1.100.1.toml. Rustup writes its
# own copy of that manifest, and the bytes of the copy depend on the rustup version.
RUST_ARCHIVES = {
    ("rust-std", "aarch64-apple-darwin"): "8095a1b29a4ea8cc9233515a47aacc7708c2ff79a5b9b914242ce4dff1627b84",
    ("rust-std", "x86_64-unknown-linux-gnu"): "27c6ff8ce7d6a968dc98c74e0c214a92a1e7b61d7c2b027189040bc649a4bdc1",
    ("rustc", "aarch64-apple-darwin"): "48a4996564c1abca4cc127fb6c4a074fa3f30a5a4e28541352410507dd994201",
    ("rustc", "x86_64-unknown-linux-gnu"): "e8e8f0a79da23a7526aea34f2da59e96ea8f51e4ef5e5a3831f71f41e63a495e",
}
AUDITED_REVISION = "1baf864b748154f34475f287b2e5d98dc124983f"
LOCK_SHA256 = "65d886551442286df6ee1572469523052264299c57812ebb9e7f4481f468f2e5"
# The Cargo package to describe and the arguments that select it.
RELEASE = ("fino", ["--features", "mcp,sqlite"])
TARGETS = {"macos-arm64": "aarch64-apple-darwin", "linux-x86_64": "x86_64-unknown-linux-gnu"}
REGISTRY = "registry+https://github.com/rust-lang/crates.io-index"
NOTICE = re.compile(r"^(?:licen[cs]es?|notices?|copyrights?|copying|unlicense|authors)(?:$|[._-])", re.I)
PACKAGE_LICENSE = re.compile(r"^(?:licen[cs]es?|copying|unlicense)(?:$|[._-])", re.I)
SHIPPED = {"target-normal", "native-input", "generated-output", "host-proc-macro", "runtime-inventory"}
NON_RUNTIME = {"test", "tests", "testing", "testdata", "test_data", "fixtures", "benches",
               "bench", "examples", "fuzz", "fuzzing", "test_vectors", "wycheproof_testvectors",
               ".github"}
SOURCE_SUFFIXES = {".rs", ".c", ".cpp", ".cc", ".h", ".hpp", ".s", ".inc"}
COPYRIGHT = re.compile(r"\bcopyright\s*(?:\(c\)|©|\d{4}|(?-i:[A-Z][a-z]))|©\s*\d{4}", re.I)
LEGAL = re.compile(r"permission is hereby|redistribution and use|public domain|"
                   r"spdx-license-identifier|creativecommons.org/public-?domain", re.I)
OWN_SOURCE_TERMS = re.compile(r"licensed under|copyright\s*:", re.I)
LEADING_COMMENT = re.compile(r"\s*(/\*.*?\*/|(?:(?:[ \t]*(?://|# |; )[^\n]*)(?:\n|$))+)", re.S)
ASM_DIRECTIVE = re.compile(r"\s*#[ \t]*(?:include|if|ifdef|ifndef|elif|else|endif|"
                           r"define|undef|pragma|error)\b[^\n]*(?:\n|$)")
AUTHOR = re.compile(r"\b(?:written by|authors?\s*:)", re.I)


def digest(data):
    return hashlib.sha256(data).hexdigest()


def source_files(path):
    if path.is_symlink():
        raise ValueError(f"unexpected symlink in source inputs: {path}")
    if path.is_file():
        yield path
    elif path.is_dir():
        for child in path.iterdir():
            yield from source_files(child)
    else:
        raise ValueError(f"expected source file or directory: {path}")


def verify_native_sources(inputs):
    files = (path for root in inputs["paths"] for path in source_files(ROOT / root))
    fingerprint = hashlib.sha256()
    for path in sorted(files, key=lambda p: p.relative_to(ROOT).as_posix()):
        name = path.relative_to(ROOT).as_posix().encode()
        data = path.read_bytes().replace(b"\r\n", b"\n")
        fingerprint.update(name + b"\0" + hashlib.sha256(data).digest())
    if fingerprint.hexdigest() != inputs["sha256"]:
        raise ValueError("native Luau source inputs differ from the audited tree")


def locked_packages():
    """Read Cargo.lock, which must match its pin in everything but the versions of Fino's crates."""
    data = (ROOT / "Cargo.lock").read_bytes().replace(b"\r\n", b"\n")
    own = rb'(name = "fino(?:-convert)?"\nversion = )"[^"]+"'
    if digest(re.sub(own, rb'\1"0.1.0"', data)) != LOCK_SHA256:
        raise ValueError("pinned checkout input changed: Cargo.lock")
    return tomllib.loads(data.decode())["package"]


def pinned_checkout_bytes(path, expected):
    data = path.read_bytes()
    if digest(data) == expected:
        return data
    # Git can check these LF text files out with CRLF. Emit only the exact pinned bytes.
    canonical = data.replace(b"\r\n", b"\n")
    if digest(canonical) != expected:
        raise ValueError(f"pinned checkout input changed: {path}")
    return canonical


def json_bytes(value):
    return (json.dumps(value, ensure_ascii=False, indent=2, sort_keys=True) + "\n").encode()


def run(command, env):
    return subprocess.check_output(command, cwd=ROOT, env=env, text=True).strip()


def verify_own_native_sources(inputs):
    """Fino's own C++ needs no notice. Reject third-party code that is added beside it."""
    known = {path for entry in inputs["workspace"].values() for path in entry["checkout_inputs"]["paths"]}
    for path in sorted((ROOT / "vendor").iterdir()):
        name = path.relative_to(ROOT).as_posix()
        if name not in known:
            raise ValueError(f"{name} has no entry in inputs.json")
    for path in source_files(ROOT / "crates/fino/native"):
        text = path.read_text(encoding="utf-8")
        if COPYRIGHT.search(text) or LEGAL.search(text) or OWN_SOURCE_TERMS.search(text):
            raise ValueError(f"third-party terms in {path.relative_to(ROOT)}: add a notice entry for them")


def pinned_toolchain(toolchain):
    """Return the Cargo path, the environment for it and the host of the pinned Rust release."""
    cargo = toolchain / "bin/cargo"
    env = dict(os.environ, CARGO_NET_OFFLINE="true", CARGO_TERM_COLOR="never",
               RUSTC=str(toolchain / "bin/rustc"))
    version = run([env["RUSTC"], "-vV"], env).splitlines()
    if not {f"release: {RUST_VERSION}", f"commit-hash: {RUST_COMMIT}"} <= set(version):
        raise ValueError("expected the pinned Rust 1.100.1 compiler")
    host_triple = next(line.removeprefix("host: ") for line in version if line.startswith("host: "))
    return cargo, env, host_triple


def cargo_graph(cargo, target, host_triple, env, locked, build):
    root, selection = build
    queries = {
        "target-normal": "normal,no-proc-macro",
        "normal-with-macros": "normal",
        "normal-build-without-macros": "normal,build,no-proc-macro",
        "release": "normal,build",
        "with-dev": "normal,build,dev",
    }
    metadata = json.loads(run([cargo, "metadata", "--format-version", "1", "--locked", "--offline",
                               *selection, "--filter-platform", target,
                               # Build scripts can need packages that the target does not.
                               "--filter-platform", host_triple], env))
    resolved = defaultdict(list)
    for item in metadata["packages"]:
        resolved[item["name"], item["version"]].append(item)
    trees = {}
    release_features = defaultdict(set)
    for name, edges in queries.items():
        tree = run([cargo, "tree", "--locked", "--offline", "-p", root, *selection,
                    "--target", target, "-e", edges, "--prefix", "none", "--format", "{p} [{f}]"], env)
        keys = set()
        for line in tree.splitlines():
            identity, marker, features = line.removesuffix(" (*)").rpartition(" [")
            if not marker or not features.endswith("]"):
                raise ValueError(f"unexpected Cargo feature listing for {target}: {line}")
            name_and_version = identity.split(" ", 2)[:2]
            if len(name_and_version) != 2 or not name_and_version[1].startswith("v"):
                raise ValueError(f"unexpected Cargo tree entry for {target}: {line}")
            key = (name_and_version[0], name_and_version[1][1:])
            if key not in locked:
                raise ValueError(f"package absent from Cargo.lock for {target}: {line}")
            keys.add(key)
            if name == "release":
                package_key = f"{key[0]}-{key[1]}"
                release_features[package_key].add(tuple(sorted(filter(None, features[:-1].split(",")))))
        trees[name] = keys

    roots = {}
    for key in trees["with-dev"]:
        candidates = resolved[key]
        if len(candidates) != 1 or candidates[0]["source"] != locked[key].get("source"):
            raise ValueError(f"resolved source differs from Cargo.lock for {key[0]} {key[1]}")
        manifest = Path(candidates[0]["manifest_path"])
        if candidates[0]["source"] is None and (
                key[0] not in ("fino", root) or manifest != ROOT / "crates" / key[0] / "Cargo.toml"):
            raise ValueError(f"unexpected workspace source for {key[0]} {key[1]}")
        roots[key] = manifest.parent
    return trees, queries, roots, release_features


class Package:
    def __init__(self, row, cache, resolved_root):
        self.resolved_root = resolved_root
        self.name = row["name"]
        self.version = row["version"]
        self.key = f"{self.name}-{self.version}"
        if row["source"] != REGISTRY:
            raise ValueError(f"unexpected source for {self.key}")
        self.url = f"https://static.crates.io/crates/{self.name}/{quote(self.key)}.crate"
        self.checksum = row["checksum"]
        raw = (cache / f"{self.key}.crate").read_bytes()
        if digest(raw) != self.checksum:
            raise ValueError(f"Cargo.lock checksum mismatch for {self.key}")
        self.files = {}
        with tarfile.open(fileobj=io.BytesIO(raw), mode="r:gz") as archive:
            for entry in archive:
                path = PurePosixPath(entry.name)
                if (path.parts[:1] != (self.key,) or ".." in path.parts or
                        (not entry.isfile() and not entry.isdir())):
                    raise ValueError(f"unexpected archive member in {self.key}: {entry.name}")
                if entry.isfile():
                    relative = path.relative_to(self.key).as_posix()
                    if relative in self.files:
                        raise ValueError(f"duplicate archive member in {self.key}: {relative}")
                    self.files[relative] = archive.extractfile(entry).read()
        resolved_files = {path.relative_to(resolved_root).as_posix()
                          for path in source_files(resolved_root)}
        extra = resolved_files - self.files.keys() - {".cargo-ok", ".cargo-checksum.json"}
        if extra:
            raise ValueError(f"unexpected resolved package file: {self.key}/{min(extra)}")
        for relative, expected in self.files.items():
            if (resolved_root / relative).read_bytes() != expected:
                raise ValueError(f"resolved package bytes differ: {self.key}/{relative}")
        self.manifest = tomllib.loads(self.files["Cargo.toml"].decode())
        self.vcs = json.loads(self.files.get(".cargo_vcs_info.json", b"{}"))

    def source(self, path):
        return {"path": f"{self.key}/{path}", "source_url": self.url,
                "sha256": digest(self.files[path]), "package_sha256": self.checksum}


class Draft:
    def __init__(self):
        self.texts = {}
        self.owners = defaultdict(set)
        self.components = {}

    def add_text(self, component, kind, source, data, *, include, lines=None):
        # Hash the exact notice bytes. A source-file hash remains available for excerpts.
        text = data.decode("utf-8")
        sha256 = digest(data)
        location = dict(source, kind=kind, notice_sha256=sha256, in_notice=include)
        if lines:
            location["source_lines"] = lines
        copyright_lines = sorted({line.strip() for line in text.splitlines() if COPYRIGHT.search(line)})
        if copyright_lines:
            location["copyright_lines"] = copyright_lines
        component["notices"].append(location)
        if include:
            self.texts[sha256] = data
            self.owners[sha256].add(component["id"])

    def component(self, identity, version, role, url, checksum, **fields):
        row = dict(id=identity, version=version, role=role, source_url=url,
                   sha256=checksum, notices=[], gaps=[], **fields)
        self.components[identity] = row
        return row


def source_area(path):
    parsed = PurePosixPath(path.lower())
    return (not any(part in NON_RUNTIME for part in parsed.parts[:-1]) and
            not re.search(r"(?:^test[_-]|[_-](?:test|tests|bench)$)", parsed.stem))


def source_excerpt(data, lines):
    """Use LF delimited source lines, keeping original byte endings."""
    first, last = lines
    parts = data.splitlines(keepends=True)
    if not 1 <= first <= last <= len(parts):
        raise ValueError(f"invalid source excerpt range: {lines}")
    return b"".join(parts[first - 1:last])


def source_headers(data, *, assembly=False):
    """Yield legal comments in the source preamble, including preprocessed assembly."""
    text = data.decode("utf-8", errors="surrogateescape")
    offset = 0
    while True:
        if assembly and (directive := ASM_DIRECTIVE.match(text, offset)):
            offset = directive.end()
            continue
        match = LEADING_COMMENT.match(text, offset)
        if not match:
            break
        start, end = match.span(1)
        offset = match.end()
        block = match[1]
        if COPYRIGHT.search(block) or LEGAL.search(block) or (assembly and AUTHOR.search(block)):
            try:
                raw = block.encode("utf-8")
            except UnicodeEncodeError:
                continue
            first = text.count("\n", 0, start) + 1
            byte_start = len(text[:start].encode("utf-8", errors="surrogateescape"))
            yield raw, [first, first + block.rstrip("\n").count("\n")], [byte_start, byte_start + len(raw)]


def load_inputs():
    inputs = json.loads((HERE / "inputs.json").read_bytes())
    for entry in inputs["workspace"].values():
        verify_native_sources(entry["checkout_inputs"])
    verify_own_native_sources(inputs)
    return inputs


def load_curated_texts():
    inputs = json.loads((HERE / "curated-inputs.json").read_bytes())
    texts = {}
    for identity, entries in inputs.items():
        texts[identity] = []
        for entry in entries:
            filename = entry["file"]
            if Path(filename).name != filename or filename in {"", ".."}:
                raise ValueError(f"expected a curated text filename: {filename}")
            data = (HERE / "texts" / filename).read_bytes()
            if digest(data) != entry["sha256"]:
                raise ValueError(f"curated notice checksum mismatch for {identity}: {filename}")
            texts[identity].append((entry, data))
    return texts


def collect_package(draft, package, role, scopes, curated, packages, texts, target, release_features):
    manifest = package.manifest["package"]
    component = draft.component(
        package.key, package.version, role, package.url, package.checksum,
        cargo_trees=scopes, release_feature_sets=sorted(release_features), declared_license=manifest.get("license"),
        proc_macro=package.manifest.get("lib", {}).get("proc-macro", False),
        repository=manifest.get("repository"), published_vcs=package.vcs,
        context=curated.get("context", []), source_references=curated.get("sources", []),
        reader_note=curated.get("reader_note"))
    include = role in SHIPPED
    component["gaps"].extend(curated.get("gaps", []))
    declared_file = manifest.get("license-file")
    published_source = curated.get("published_source")
    if published_source and (
        package.vcs.get("git", {}).get("sha1") != published_source["revision"]
        or manifest.get("repository") != published_source["repository"]
    ):
        raise ValueError(f"published provenance changed for {package.key}")
    root_text = bool(texts) and curated.get("curated_package_license", False)
    for entry, data in texts:
        draft.add_text(component, entry["kind"], entry, data, include=include)
    excluded = (*curated.get("exclude_paths", []),
                *curated.get("exclude_by_target", {}).get(target, []))
    for path, data in sorted(package.files.items()):
        if not (NOTICE.match(PurePosixPath(path).name) or path == declared_file):
            continue
        if not source_area(path):
            kind = "test, example or development source notice"
            selected = False
        elif path.startswith(excluded):
            kind = "unselected feature source notice"
            selected = False
        else:
            kind = "published notice"
            selected = include
        try:
            draft.add_text(component, kind, package.source(path), data, include=selected)
            if kind == "published notice" and data.strip() and (
                path == declared_file or ("/" not in path and PACKAGE_LICENSE.match(path))
            ):
                root_text = True
        except UnicodeDecodeError:
            component["gaps"].append(f"Review non-UTF-8 notice {path} ({digest(data)}).")
    for donor_key, path in curated.get("shared_text", []):
        donor = packages[donor_key]
        if (donor.vcs.get("git", {}).get("sha1") is None or
                donor.vcs["git"] != package.vcs.get("git") or
                donor.manifest["package"].get("repository") != manifest.get("repository")):
            raise ValueError(f"shared notice source changed for {package.key}")
        draft.add_text(component, "shared repository notice", donor.source(path),
                       donor.files[path], include=include)
        root_text = True
    if not root_text:
        component["gaps"].append("No applicable package-level license text verified.")
    for path, data in sorted(package.files.items()):
        if (not source_area(path) or path.startswith(excluded) or
                PurePosixPath(path).suffix.lower() not in SOURCE_SUFFIXES):
            continue
        for block, lines, span in source_headers(data, assembly=path.lower().endswith(".s")):
            source = dict(package.source(path), source_byte_range=span)
            draft.add_text(component, "source attribution", source, block,
                           include=include, lines=lines)
    for entry in [*curated.get("evidence", []), *curated.get("evidence_by_target", {}).get(target, [])]:
        path = entry["path"]
        data = package.files[path]
        source = package.source(path)
        if "generates" in entry:
            source["generated_sources"] = [package.source(name) for name in entry["generates"]]
        if "lines" in entry:
            data = source_excerpt(data, entry["lines"])
        draft.add_text(component, entry["kind"], source, data,
                       include=include and entry.get("include", False), lines=entry.get("lines"))
    if package.name.startswith("icu_") and package.name.endswith("_data"):
        component["context"].append("Published ICU4X data and Unicode license; see data/mod.rs "
                                    "and the generation versions in the package README.")
        for path in sorted(package.files):
            if path == "README.md" or path.startswith("data/"):
                component["source_references"].append(package.source(path))


class CopyrightText(HTMLParser):
    """Render Rust's generated report as text with its external source links."""

    def __init__(self):
        super().__init__()
        self.parts = []
        self.href = None

    def handle_starttag(self, tag, attributes):
        if tag == "a":
            self.href = dict(attributes).get("href")
        if tag in {"li", "br", "p", "pre", "h1", "h2", "h3", "h4", "tr", "details", "summary"}:
            self.parts.append("\n")

    def handle_endtag(self, tag):
        if tag == "a" and self.href:
            if self.href.startswith(("https://", "http://")):
                self.parts.append(f" <{self.href}>")
            self.href = None
        if tag in {"li", "p", "pre", "h1", "h2", "h3", "h4", "td", "summary"}:
            self.parts.append("\n")

    def handle_data(self, data):
        self.parts.append(data)

    def render(self, data):
        self.feed(data.decode())
        self.close()
        return (re.sub(r"\n{3,}", "\n\n", "".join(self.parts)).strip() + "\n").encode()


def collect_rust(draft, toolchain, target, host_triple, inputs, texts):
    report_dir = toolchain / "share/doc/rust"
    manifest = (toolchain / "lib/rustlib/multirust-channel-manifest.toml").read_bytes()
    channel = tomllib.loads(manifest.decode())
    std = channel["pkg"]["rust-std"]["target"][target]
    rustc = channel["pkg"]["rustc"]["target"][host_triple]
    for name, artifact, triple in (("rust-std", std, target), ("rustc", rustc, host_triple)):
        if (f"/{name}-{RUST_VERSION}-{triple}.tar.xz" not in artifact["xz_url"]
                or artifact["xz_hash"] != RUST_ARCHIVES.get((name, triple))):
            raise ValueError(f"Rust distribution manifest names a different {name} archive for {triple}")
    repo = f"https://github.com/rust-lang/rust/tree/{RUST_COMMIT}"
    library = draft.component("rust-standard-library", RUST_VERSION, "runtime-inventory",
                              std["xz_url"], std["xz_hash"], repository=f"{repo}/library", target=target,
                              declared_license="MIT OR Apache-2.0, with the in-tree terms in the texts",
                              checksum_evidence="Rust distribution manifest")
    host = draft.component("rust-toolchain", RUST_VERSION, "host-tool-inventory",
                           rustc["xz_url"], rustc["xz_hash"], repository=repo, host=host_triple,
                           checksum_evidence="Rust distribution manifest")
    component_manifest = toolchain / "lib/rustlib" / f"manifest-rustc-{host_triple}"
    compiler_files = set(component_manifest.read_text().splitlines())
    for path, checksum in sorted(inputs.items()):
        if f"file:share/doc/rust/{path}" not in compiler_files:
            raise ValueError(f"copyright input missing from rustc component manifest: {path}")
        data = (report_dir / path).read_bytes()
        if digest(data) != checksum:
            raise ValueError(f"pinned Rust copyright input changed: {path}")
        source = dict(path=f"share/doc/rust/{path}", sha256=checksum,
                      source_url=rustc["xz_url"], distribution_sha256=rustc["xz_hash"])
        if path == "COPYRIGHT.html":
            host["notices"].append(dict(source, kind="complete toolchain report", in_notice=False))
        else:
            html = path.endswith(".html")
            draft.add_text(library, "rendered standard-library report" if html else "Rust license",
                           source, CopyrightText().render(data) if html else data, include=True)
    for entry, data in texts:
        draft.add_text(library, entry["kind"], entry, data, include=True)
    host["context"] = ["Build tool, not part of the executable. The complete toolchain report is recorded "
                       "for comparison."]


NATIVE = {
    "macos-arm64": {
        "system": "macOS 15.8.3 arm64 with SDK 15.5",
        "revision": AUDITED_REVISION,
        "runner_sha256": "cbbe85539e2ecb639f5f477517e0b004b30d8a4d53d60708c594374e306000b8",
        "table": ("macos-objects.tsv", "a67957a4637bf7ed692b1fdfdcdb4a45c894f8e9d2c8d2eaecca6648065bbe03"),
    },
    "linux-x86_64": {
        "system": "Ubuntu 22.04 x86_64 with GCC 11.4.0 and glibc 2.35",
        "revision": "2112779bace41a520dde168ad300b6093a24f178",
        "runner_sha256": "f1b9bd62abc50da16e069750bbfa479a3d68896a13d60965a37e2f6e6c30d6df",
        "table": ("linux-objects.tsv", "ee63b19ac7c5c1ff711833acd96d4412612199875e75578190def86f42a96c3d"),
    },
}


def native_observations(stem):
    recorded = NATIVE[stem]
    name, table_sha256 = recorded["table"]
    table = pinned_checkout_bytes(HERE / name, table_sha256)
    return {
        "status": f"rehearsal link of {recorded['revision']} on {recorded['system']}",
        "runner_sha256": recorded["runner_sha256"],
        "link_map_object_table_sha256": table_sha256,
        "link_map_objects": list(csv.DictReader(io.StringIO(table.decode()), delimiter="\t")),
        "embedded_data": {
            "webpki-roots-1.0.12": "All 112 published DER public key sequences matched.",
            "icu_normalizer_data-2.4.0": "Whole byte literals matched four generated data files.",
            "icu_properties_data-2.4.0": "Whole byte literals matched three generated data files.",
        },
    }


def ranges(numbers):
    """Write 1, 2, 3, 7 as 1-3, 7."""
    spans = []
    for number in sorted(numbers):
        if spans and spans[-1][1] == number - 1:
            spans[-1][1] = number
        else:
            spans.append([number, number])
    return ", ".join(str(first) if first == last else f"{first}-{last}" for first, last in spans)


EXECUTABLE = [f"The Fino {FINO_VERSION} executable for {{stem}} contains or was built with the third-party",
              "components below. Fino's own license is in LICENSE, LICENSE-MIT and LICENSE-APACHE."]


def proposed_notices(stem, draft, subject=EXECUTABLE):
    """Render the text to approve. It holds nothing that differs between generating hosts or revisions."""
    order, components = {}, []
    for key, row in sorted(draft.components.items()):
        included = sorted({n["notice_sha256"] for n in row["notices"] if n["in_notice"]})
        if not included:
            if row["role"] in SHIPPED:
                raise ValueError(f"no notice text for {key} on {stem}")
            continue
        numbers = [order.setdefault(sha256, len(order) + 1) for sha256 in included]
        name = key.removesuffix(f"-{row['version']}")
        components.append(f"{name} {row['version']}")
        if row.get("declared_license"):
            components.append(f"  License: {row['declared_license']}")
        components.append(f"  Source: {row['source_url']}")
        if row.get("reader_note"):
            components.append(f"  Note: {row['reader_note']}")
        components.extend([f"  Texts: {ranges(numbers)}", ""])
    parts = ["\n".join([
        "THIRD-PARTY NOTICES", "",
        *(line.format(stem=stem) for line in subject), "",
        "Each component names the numbered texts that apply to it. The texts follow the list",
        "and are copied unchanged from the named sources, except that the report of the Rust",
        "standard library is converted from HTML.", "", *components]).encode()]
    for sha256, number in order.items():
        parts.append(f"\n{'=' * 80}\nText {number}\n{'=' * 80}\n\n".encode() + draft.texts[sha256].rstrip(b"\n") + b"\n")
    return b"".join(parts)


def write_draft(out, stem, target, draft, queries, checkout):
    observed = native_observations(stem)
    header = [
        "FINO THIRD-PARTY NOTICES: REVIEW DRAFT",
        f"Target: {target} | Features: mcp,sqlite | Rust: {RUST_VERSION}",
        f"Cargo.lock SHA-256: {LOCK_SHA256}",
        f"Inventory checkout: {checkout['revision']} ({'dirty' if checkout['dirty'] else 'clean'})",
        f"Audited runtime baseline: {AUDITED_REVISION}",
        f"Native evidence: {observed['status']}.",
        f"{stem}.txt holds the same texts without the review details.",
        "First-party project license and Alpine guest are outside scope.",
        "",
    ]
    for key, row in sorted(draft.components.items()):
        included = sorted({n["notice_sha256"] for n in row["notices"] if n["in_notice"]})
        if not included and not row["gaps"]:
            continue
        header.extend([f"{key} [{row['role']}]", f"  Source: {row['source_url']}",
                       *([f"  SHA-256: {row['sha256']}"] if row["sha256"] else [])])
        if row.get("declared_license"):
            header.append(f"  Declared license: {row['declared_license']}")
        header.extend(f"  {item}" for item in row.get("context", []))
        header.extend(f"  Reference: {item['source_url']}" for item in row.get("source_references", [])
                      if item["source_url"] != row["source_url"])
        header.extend(f"  Review: {gap}" for gap in row["gaps"])
        header.extend(f"  Text: {sha256}" for sha256 in included)
        header.append("")
    with (out / f"{stem}.draft.txt").open("wb") as stream:
        stream.write("\n".join(header).encode())
        for sha256, data in sorted(draft.texts.items()):
            owners = ", ".join(sorted(draft.owners[sha256]))
            stream.write(f"\n=== SHA-256 {sha256} | {owners} ===\n".encode())
            stream.write(data)
            stream.write(b"\n")
    (out / f"{stem}.txt").write_bytes(proposed_notices(stem, draft))
    result = dict(schema_version=1, target=target, features=["mcp", "sqlite"],
                  lock_sha256=LOCK_SHA256, rust_version=RUST_VERSION, rust_commit=RUST_COMMIT,
                  rust_archive_sha256={f"{name}-{triple}": value for (name, triple), value in RUST_ARCHIVES.items()},
                  cargo_tree_edges=queries, inventory_checkout=checkout,
                  audited_runtime_baseline=AUDITED_REVISION, native_link_evidence=observed,
                  text_owners={key: sorted(owners) for key, owners in draft.owners.items()},
                  components=[draft.components[k] for k in sorted(draft.components)])
    (out / f"{stem}.source-map.json").write_bytes(json_bytes(result))


def report(notices, draft):
    """Print what a reviewer needs before the texts: digest, components and open questions."""
    data = notices.read_bytes()
    print(f"{notices.name}: {len(draft.texts)} texts, {len(data)} bytes, sha256 {digest(data)}")
    print(data.partition(b"\n" + b"=" * 80)[0].decode())
    print(f"Open questions for {notices.name}")
    for key, row in sorted(draft.components.items()):
        if row["role"] != "dev-only":
            for gap in row["gaps"]:
                print(f"  {key} [{row['role']}, {row.get('declared_license')}]: {gap}")
    print(f"Build tools left out of {notices.name}")
    print("  " + ", ".join(sorted(key for key, row in draft.components.items()
                                  if row["role"] in {"build-path-only", "proc-macro-path-only"})))
    print()


def collect_target(stem, target, build, cargo, env, toolchain, host_triple, registry_cache,
                   locked, inputs, curated_texts, packages):
    """Collect the components of one build. `packages` keeps the verified archives between calls."""
    trees, queries, roots, release_features = cargo_graph(cargo, target, host_triple, env, locked, build)
    for key, selection in inputs["packages"].items():
        if "required_release_features" in selection:
            actual = release_features.get(key, set())
            if actual != {tuple(sorted(selection["required_release_features"]))}:
                raise ValueError(f"release features differ from the audited set for "
                                 f"{key} on {target}: {sorted(actual)}")
    draft = Draft()
    for key in sorted(trees["with-dev"]):
        row = locked[key]
        if "source" not in row:
            if key[0] not in ("fino", build[0]):
                raise ValueError(f"unexpected workspace member in notice scope: {key}")
            continue
        package_key = f"{key[0]}-{key[1]}"
        if package_key not in packages:
            packages[package_key] = Package(row, registry_cache, roots[key])
        elif packages[package_key].resolved_root != roots[key]:
            raise ValueError(f"resolved source directory varies by target for {package_key}")
    for key in sorted(trees["with-dev"]):
        if "source" not in locked[key]:
            continue
        package = packages[f"{key[0]}-{key[1]}"]
        curated = inputs["packages"].get(package.key, {})
        scopes = [name for name, nodes in trees.items() if key in nodes]
        if key not in trees["release"]:
            role = "dev-only"
        elif "role" in curated:
            role = curated["role"]
        elif package.manifest.get("lib", {}).get("proc-macro", False):
            role = "host-proc-macro"
        elif key in trees["target-normal"]:
            role = "target-normal"
        elif key not in trees["normal-build-without-macros"]:
            role = "proc-macro-path-only"
        else:
            role = "build-path-only"
        collect_package(draft, package, role, scopes, curated, packages,
                        curated_texts.get(package.key, []), target, release_features[package.key])
    for key, entry in sorted(inputs["workspace"].items()):
        component = draft.component(key, entry["version"], "native-input",
                                    entry["source_url"], entry["source_sha256"],
                                    declared_license=entry["license"], context=entry["context"],
                                    reader_note=entry["reader_note"])
        component["checkout_inputs"] = entry["checkout_inputs"]
        for path, notice in entry["notices"].items():
            checksum = notice["sha256"]
            data = pinned_checkout_bytes(ROOT / path, checksum)
            source = dict(path=path, sha256=checksum,
                          source_url=f"https://github.com/joshrotenberg/fino/blob/{AUDITED_REVISION}/{path}")
            lines = notice.get("lines")
            if lines:
                data = source_excerpt(data, lines)
            draft.add_text(component, "vendored notice", source, data, include=True, lines=lines)
    for key, entry in sorted(inputs["linked_archives"].items()):
        if stem in entry["targets"]:
            component = draft.component(key, entry["version"], "native-input", entry["source_url"],
                                        None, declared_license=entry["license"],
                                        context=entry["context"], reader_note=entry["reader_note"])
            for text, data in curated_texts[key]:
                draft.add_text(component, text["kind"], text, data, include=True)
    collect_rust(draft, toolchain, target, host_triple, inputs["rust_report_sha256"],
                 curated_texts["rust-standard-library"])
    return draft, queries


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--toolchain", required=True, type=Path, help="installed Rust 1.100.1 root")
    parser.add_argument("--registry-cache", required=True, type=Path, help="directory of .crate archives")
    parser.add_argument("--out", required=True, type=Path, help="new draft-only output directory")
    args = parser.parse_args()
    out = args.out.resolve()
    if (ROOT / "release/notices").resolve() in (out, *out.parents):
        parser.error("use a draft directory outside release/notices")
    if args.out.exists() or args.out.is_symlink():
        parser.error("output directory already exists")
    toolchain = args.toolchain.resolve()
    try:
        cargo, env, host_triple = pinned_toolchain(toolchain)
        checkout = {
            "revision": run(["git", "rev-parse", "HEAD"], env),
            "dirty": bool(run(["git", "status", "--porcelain=v1", "--untracked-files=normal"], env)),
        }
        locked = {(p["name"], p["version"]): p for p in locked_packages()}
        inputs = load_inputs()
        curated_texts = load_curated_texts()
        packages = {}
        results = {}
        for stem, target in TARGETS.items():
            draft, queries = collect_target(stem, target, RELEASE, cargo, env, toolchain, host_triple,
                                            args.registry_cache, locked, inputs, curated_texts, packages)
            results[stem] = (target, draft, queries)
        unmapped = (curated_texts.keys() | inputs["packages"].keys()) - {
            key for _, draft, _ in results.values() for key in draft.components
        }
        if unmapped:
            raise ValueError(f"curated components absent from both targets: {sorted(unmapped)}")
        with tempfile.TemporaryDirectory(prefix="fino-notices-", dir=out.parent) as scratch:
            staged = Path(scratch) / "draft"
            staged.mkdir()
            for stem, (target, draft, queries) in results.items():
                write_draft(staged, stem, target, draft, queries, checkout)
            # Reserve the destination so a concurrent caller cannot replace an existing directory.
            out.mkdir()
            try:
                staged.replace(out)
            except OSError:
                out.rmdir()
                raise
        for stem, (_, draft, _) in results.items():
            report(out / f"{stem}.txt", draft)
    except (OSError, ValueError, KeyError, subprocess.CalledProcessError) as exc:
        parser.exit(1, f"notice draft failed: {exc}\n")


if __name__ == "__main__":
    main()
