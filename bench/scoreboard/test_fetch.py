"""Self-tests for the fetch step: the held-back filter, interruption and the cache.

    cd bench/scoreboard && python3 -m unittest
    python3 -m unittest discover -s bench/scoreboard      # from the repository root

They need no network: the download is replaced by an archive built in memory.
"""

from __future__ import annotations

import contextlib
import hashlib
import io
import tarfile
import tempfile
import unittest
import unittest.mock
from pathlib import Path

import fetch


class OneWayStream:
    """A stream that can only be read forwards, like a download."""

    def __init__(self, data: bytes):
        self._data = io.BytesIO(data)

    def read(self, size: int = -1) -> bytes:
        return self._data.read(size)


class FetchTest(unittest.TestCase):
    RULE = {"prefix": "fino-held-back-v1:", "threshold": 0x33}

    def archive(self, names: list[str]) -> bytes:
        buffer = io.BytesIO()
        with tarfile.open(fileobj=buffer, mode="w:gz") as bundle:
            for name in names:
                data = f"contents of {name}".encode()
                info = tarfile.TarInfo("luau-0.748/" + name)
                info.size = len(data)
                bundle.addfile(info, io.BytesIO(data))
        return buffer.getvalue()

    def test_held_back_rule(self):
        for path in ("bench/tests/a.lua", "bench/gc/b.lua"):
            first_byte = hashlib.sha256(("fino-held-back-v1:" + path).encode()).digest()[0]
            self.assertEqual(fetch.held_back(path, self.RULE), first_byte < 0x33)

    def test_filter_writes_only_files_that_are_not_held_back(self):
        names = [f"bench/tests/program{index}.lua" for index in range(60)] + ["README.md", "VM/src/lvm.cpp"]
        held = [name for name in names if name.startswith("bench/") and fetch.held_back(name, self.RULE)]
        self.assertTrue(held, "the sample needs at least one held-back name")
        data = self.archive(names)
        with tempfile.TemporaryDirectory() as scratch:
            reader = fetch.HashingReader(OneWayStream(data))
            kept, skipped = fetch.filter_bench(reader, Path(scratch), self.RULE)
            while reader.read(1 << 16):
                pass
            on_disk = sorted(path.relative_to(scratch).as_posix() for path in Path(scratch).rglob("*") if path.is_file())
        self.assertEqual(skipped, len(held))
        self.assertEqual(on_disk, kept)
        self.assertEqual(sorted(kept + held), sorted(name for name in names if name.startswith("bench/")))
        self.assertFalse(set(held) & set(on_disk))
        self.assertEqual(reader.digest.hexdigest(), hashlib.sha256(data).hexdigest())

    def fetch_from(self, cache: Path, data: bytes, sha256: str, stream=None) -> tuple[Path, dict]:
        """fetch_upstream_bench with the download replaced by `data`."""
        spec = {"url": "https://example.invalid/luau.tar.gz", "sha256": sha256}
        with unittest.mock.patch.object(fetch, "open_url", lambda url: contextlib.nullcontext(stream or OneWayStream(data))):
            return fetch.fetch_upstream_bench(spec, self.RULE, cache, False, lambda message: None)

    def test_upstream_fetch_never_stores_the_archive_or_a_held_back_file(self):
        names = [f"bench/tests/program{index}.lua" for index in range(60)]
        held = {name for name in names if fetch.held_back(name, self.RULE)}
        data = self.archive(names)
        seen_during_download = set()

        class Watched(OneWayStream):
            def read(inner, size: int = -1) -> bytes:
                for path in cache.rglob("*"):
                    seen_during_download.add(path.relative_to(cache / "data").as_posix().split("/", 1)[-1])
                return super().read(size)

        with tempfile.TemporaryDirectory() as scratch:
            cache = Path(scratch)
            tree, index = self.fetch_from(cache, data, hashlib.sha256(data).hexdigest(), Watched(data))
            self.assertEqual(index["held_back"], len(held))
            self.assertEqual(set(index["kept"]), set(names) - held)
            self.assertTrue(fetch.tree_intact(tree))
            self.assertEqual(sorted(path.name for path in (cache / "data").iterdir()), [tree.name, tree.name + ".tree-sha256"])
            self.assertFalse(seen_during_download & held)
            self.assertFalse(any(name.endswith((".gz", ".part")) for name in seen_during_download))
            again, same = self.fetch_from(cache, b"not read: the tree is in the cache", hashlib.sha256(data).hexdigest())
            self.assertEqual((again, same), (tree, index))

    def test_upstream_fetch_with_the_wrong_digest_leaves_nothing(self):
        data = self.archive(["bench/tests/a.lua", "bench/tests/b.lua"])
        with tempfile.TemporaryDirectory() as scratch:
            with self.assertRaisesRegex(fetch.Unavailable, "SHA-256 mismatch"):
                self.fetch_from(Path(scratch), data, "0" * 64)
            self.assertEqual(list(Path(scratch, "data").iterdir()), [])

    def test_interrupted_upstream_fetch_leaves_nothing(self):
        data = self.archive([f"bench/tests/program{index}.lua" for index in range(60)])

        class Interrupted(OneWayStream):
            reads = 0

            def read(inner, size: int = -1) -> bytes:
                inner.reads += 1
                if inner.reads > 1:
                    raise KeyboardInterrupt
                return super().read(512)

        with tempfile.TemporaryDirectory() as scratch:
            with self.assertRaises(KeyboardInterrupt):
                self.fetch_from(Path(scratch), data, hashlib.sha256(data).hexdigest(), Interrupted(data))
            self.assertEqual(list(Path(scratch, "data").iterdir()), [])

    def test_interrupted_download_leaves_no_partial_file(self):
        class Interrupted(OneWayStream):
            def read(inner, size: int = -1) -> bytes:
                raise KeyboardInterrupt

        with tempfile.TemporaryDirectory() as scratch:
            target = Path(scratch, "data", "canada.json")
            with unittest.mock.patch.object(fetch, "open_url", lambda url: contextlib.nullcontext(Interrupted(b""))):
                with self.assertRaises(KeyboardInterrupt):
                    fetch.download("https://example.invalid/canada.json", target, "0" * 64, False, lambda message: None)
            self.assertEqual(list(target.parent.iterdir()), [])

    def test_tree_digest_notices_a_change(self):
        with tempfile.TemporaryDirectory() as scratch:
            partial, tree = Path(scratch, "tree.partial-1"), Path(scratch, "tree")
            (partial / "bin").mkdir(parents=True)
            (partial / "bin" / "tool").write_text("one")
            self.assertFalse(fetch.tree_intact(partial))  # no record yet
            fetch.publish_tree(partial, tree)
            self.assertFalse(partial.exists())
            self.assertTrue(fetch.tree_intact(tree))
            (tree / "bin" / "tool").write_text("two")
            self.assertFalse(fetch.tree_intact(tree))
            (tree / "bin" / "tool").write_text("one")
            (tree / "bin" / "extra").write_text("")
            self.assertFalse(fetch.tree_intact(tree))

    def test_clean_stale_removes_leftovers_only(self):
        with tempfile.TemporaryDirectory() as scratch:
            cache = Path(scratch)
            (cache / "data").mkdir()
            (cache / "runtimes" / "lune" / "download").mkdir(parents=True)
            (cache / "runtimes" / "lune" / "0123.partial-77").mkdir()
            keep = [cache / "data" / "canada.json", cache / "runtimes" / "lune" / "download" / "lune.zip"]
            stale = [cache / "data" / "luau-source.tar.gz", cache / "data" / "luau-source.tar.gz.part",
                     cache / "data" / "twitter.json.part-12", cache / "runtimes" / "lune" / "download" / "lune.zip.part-9"]
            for path in keep + stale:
                path.write_text("x")
            self.assertEqual(fetch.clean_stale(cache), len(stale) + 1)
            self.assertTrue(all(path.exists() for path in keep))
            self.assertFalse(any(path.exists() for path in stale))
            self.assertFalse((cache / "runtimes" / "lune" / "0123.partial-77").exists())


if __name__ == "__main__":
    unittest.main()
