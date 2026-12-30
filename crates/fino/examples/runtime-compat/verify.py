"""Run the compatibility fixtures against the pinned releases."""

import argparse
from collections import Counter
from concurrent.futures import ThreadPoolExecutor, TimeoutError as FutureTimeoutError
import hashlib
from http.server import BaseHTTPRequestHandler, HTTPServer, ThreadingHTTPServer
import json
import os
from pathlib import Path
import shutil
import socket
import subprocess
import sys
import tempfile
from threading import Event, Thread
import time
from urllib.parse import urlsplit


HERE = Path(__file__).resolve().parent
VERSIONS = {"lune": "lune 0.11.2", "lute": "1.0.0"}
FILESYSTEM = "filesystem: read, binary, list, recursive selection, missing file, metadata"
LIST = "filesystem list: empty directory, file error, missing directory error, retry"
BOUNDED_READ = "filesystem bounded read: exact limit, overflow, recovery"
MUTATION = "filesystem mutation: mkdir, write, replace, metadata, remove"
CAPTURE = "process capture: argv, cwd, env overlay, stdout, stderr, exit status"
LAUNCH = "process launch: missing executable raised"
INPUT = "process stdin: one-shot input"
LIVE = "process handle: read, write, close, wait"
EXPECTED = {
    "fino": [
        FILESYSTEM, LIST, BOUNDED_READ, CAPTURE, INPUT,
        "process deadline: Fino timeout reported", LIVE, LAUNCH,
    ],
    "lune": [FILESYSTEM, LIST, MUTATION, CAPTURE, INPUT, LIVE],
    "lute": [FILESYSTEM, LIST, MUTATION, CAPTURE, LAUNCH],
}
MKDIR = {
    "fino": "ok error error ok ok error error error",
    "lune": "ok ok ok ok ok error error error",
    "lute": "ok error error ok ok error ok error",
}
RMDIR = {
    "fino": "ok error ok error error error error",
    "lune": "ok ok ok error error error error",
    "lute": "ok error ok error ok error ok",
}
# Outcome, followed by survival of the plain symlink, its target's sentinel,
# the trailing-slash symlink's target directory, and the dangling symlink.
RMDIR_LINKS = {
    "fino": ("ok error error error", (True, True, True, True)),
    "lune": ("ok ok ok ok", (False, True, False, False)),
    "lute": ("ok error ok ok", (True, False, False, True)),
}
COPY_FILE = {
    "fino": "ok error ok ok error",
    "lune": "ok error ok ok error",
    "lute": "ok ok ok ok error",
}
COPY_FILE_LINKS = {
    "fino": "ok error error error error error error",
    "lune": "ok error error ok ok error ok",
    "lute": "ok error ok ok ok error error",
}
MOVE_FILE = {
    "fino": "ok error ok ok ok error",
    "lune": "ok error ok ok error error",
}
MOVE_FILE_LINKS = {
    "fino": "ok ok ok error ok error ok ok ok",
    "lune": "ok error ok error ok ok ok ok ok",
}
SCHEDULER = "scheduler: immediate spawn, deferred callback, timer, elapsed wait, cancellation"
HTTP = "http: loopback POST, bytes, headers, non-success response, server close"
FINO_SCHEDULER = [
    "spawn", "body", "defer", "timer", "cancel scope",
    "second timer", "second timer again", "second done",
]


def executable(name):
    found = shutil.which(name)
    if found is None:
        raise argparse.ArgumentTypeError(f"executable not found: {name}")
    return Path(found).absolute()


def run(argv, **options):
    result = subprocess.run(argv, capture_output=True, text=True, timeout=15, **options)
    if result.returncode:
        raise SystemExit(
            f"{subprocess.list2cmdline(list(map(str, argv)))} exited {result.returncode}\n"
            f"{result.stdout}{result.stderr}"
        )
    return result


def expect(name, result, expected):
    actual = result.stdout.splitlines()
    if actual != expected or result.stderr:
        raise SystemExit(f"{name}: expected {expected!r}, got {actual!r}\nstderr: {result.stderr}")


def check_toml(fino, lune, lute):
    common = "nested tables and arrays, located error, "
    for name, command, expected in [
        ("fino", [fino], common + "string dates, rejected integer"),
        ("lune", [lune, "run"], common + "table dates, rounded integer"),
        ("lute", [lute, "run"], "TOML module unavailable"),
    ]:
        result = run([*command, HERE / f"{name}-toml.luau"])
        expect(f"{name} TOML", result, [expected])
        print(f"{name} TOML: {expected}")
        if name != "lute":
            result = run([*command, HERE / f"{name}-toml-encode.luau"])
            expect(f"{name} TOML encoding", result, ["configuration round trip"])
            print(f"{name} TOML encoding: configuration round trip")


def check_hash(fino, lune, lute):
    expected = "SHA-256 empty, ASCII, binary and block-boundary vectors"
    for name, command in [("fino", [fino]), ("lune", [lune, "run"]), ("lute", [lute, "run"])]:
        expect(f"{name} SHA-256", run([*command, HERE / f"{name}-hash.luau"]), [expected])
        print(f"{name} SHA-256: {expected}")


def check_gzip(fino, lune, lute):
    common = "binary round trip, external member, trailers and concatenation"
    for name, command, expected in [
        ("fino", [fino], common),
        ("lune", [lune, "run"], common),
        ("lute", [lute, "run"], "gzip imports unavailable"),
    ]:
        expect(f"{name} gzip", run([*command, HERE / f"{name}-gzip.luau"]), [expected])
        print(f"{name} gzip: {expected}")


def check_base64(fino, lune, lute):
    for name, command, expected in [
        ("fino", [fino], "RFC vectors, binary bytes, invalid alphabet and pad bits"),
        ("lune", [lune, "run"], "Base64 module and serde format unavailable"),
        ("lute", [lute, "run"], "Base64 imports unavailable to disk script"),
    ]:
        expect(f"{name} Base64", run([*command, HERE / f"{name}-base64.luau"]), [expected])
        print(f"{name} Base64: {expected}")


def check_time(fino, lune, lute):
    common = "offsets, leap day, Unix milliseconds and UTC formatting"
    for name, command, expected in [
        ("fino", [fino], common),
        ("lune", [lune, "run"], common),
        ("lute", [lute, "run"], "elapsed time and durations available, timestamp conversion unavailable in probed modules"),
    ]:
        expect(f"{name} time", run([*command, HERE / f"{name}-time.luau"]), [expected])
        print(f"{name} time: {expected}")


def check_regex(fino, lune, lute):
    result = "first Unicode match, byte offsets, empty match, miss and invalid pattern"
    for name, command, expected in [
        ("fino", [fino], result),
        ("lune", [lune, "run"], result),
        ("lute", [lute, "run"], "Regex module unavailable"),
    ]:
        expect(f"{name} regex", run([*command, HERE / f"{name}-regex.luau"]), [expected])
        print(f"{name} regex: {expected}")


def check_yaml(fino, lune, lute):
    for name, command, expected in [
        ("fino", [fino], "nested configuration and located parse error"),
        ("lune", [lune, "run"], "nested configuration and located parse error"),
        ("lute", [lute, "run"], "YAML module unavailable"),
    ]:
        expect(f"{name} YAML", run([*command, HERE / f"{name}-yaml.luau"]), [expected])
        print(f"{name} YAML: {expected}")


def check_paths(fino, lune, lute, scratch):
    (scratch / "existing").mkdir()
    (scratch / "path-compat.txt").write_bytes(b"control")
    lune_result = run([lune, "run", HERE / "lune-paths.luau"], cwd=scratch)
    if json.loads(lune_result.stdout) != {
        "direct": "control", "dotted": "control", "hasPath": False, "missing": False,
    } or lune_result.stderr:
        raise SystemExit(f"unexpected Lune path probe: {lune_result!r}")

    entries = {
        "Fino": [fino, HERE / "fino-paths.luau"],
        "Lute": [lute, "run", HERE / "lute-paths.luau"],
    }
    results = {}
    for name, command in entries.items():
        output = run(command, cwd=scratch)
        if output.stderr:
            raise SystemExit(f"{name} path diagnostics: {output.stderr}")
        results[name] = json.loads(output.stdout)

    fino_rows, fino_joins = results["Fino"][:13], results["Fino"][13:]
    lute_rows, lute_joins = results["Lute"][:13], results["Lute"][13:]
    if [row[:2] for row in fino_rows] != [row[:2] for row in lute_rows]:
        raise SystemExit(f"Fino and Lute normalization differ: {results!r}")
    differences = {
        f[0]: [f[2:], l[2:]]
        for f, l in zip(fino_rows, lute_rows)
        if f[2:] != l[2:]
    }
    if differences != {
        ".": [[False, "."], [".", "."]],
        "..": [[False, "."], ["..", "."]],
        "a//b/": [["b", "a"], ["b", "a/"]],
        "a/../..": [[False, "a/.."], ["..", "a/.."]],
        "a/.": [["a", "."], [".", "a"]],
    }:
        raise SystemExit(f"unexpected Fino/Lute basename or dirname results: {differences!r}")
    print(f"paths: Fino and Lute agree on {len(fino_rows)} normalizations, with five basename or dirname differences")
    expected_fino_joins = [
        ["join", "root/dir", "child.txt", "root/dir/child.txt", "root/dir/child.txt"],
        ["join", "/root/dir", "../child.txt", "/root/dir/../child.txt", "/root/child.txt"],
        ["join", "root/dir", "/foreign.txt", "/foreign.txt", "/foreign.txt"],
        ["join", "/root/dir", "/foreign.txt", "/foreign.txt", "/foreign.txt"],
        ["join", "root/dir", "", "root/dir/", "root/dir"],
        ["join", "", "café/🧪.txt", "café/🧪.txt", "café/🧪.txt"],
        ["join", "a//b", "./child", "a//b/./child", "a/b/child"],
    ]
    lute_join_differences = {
        ("root/dir", "/foreign.txt"): [False, False],
        ("/root/dir", "/foreign.txt"): [False, False],
        ("root/dir", ""): ["root/dir", "root/dir"],
    }
    expected_lute_joins = [
        [kind, base, child, *lute_join_differences.get((base, child), [raw, normalized])]
        for kind, base, child, raw, normalized in expected_fino_joins
    ]
    if fino_joins != expected_fino_joins or lute_joins != expected_lute_joins:
        raise SystemExit(f"unexpected POSIX path joins: Fino={fino_joins!r}, Lute={lute_joins!r}")
    print("paths: seven Fino and Lute POSIX joins, including absolute and empty children")
    print("paths: Lune reads through an existing parent and reports a missing parent")


def check_stdio_bytes(fino, lune, lute):
    # One small pipe write, including every byte value and a trailing CRLF.
    payload = bytes(range(256)) + b"\r\n"
    for name, command in [
        ("Fino", [fino, HERE.parent / "stdio-bytes.luau"]),
        ("Lune", [lune, "run", HERE / "lune-stdio-bytes.luau"]),
        ("Lute", [lute, "run", HERE / "lute-stdio-bytes.luau"]),
    ]:
        result = subprocess.run(command, input=payload, capture_output=True, timeout=10)
        if result.returncode or result.stderr or result.stdout != payload:
            raise SystemExit(f"{name} binary stdin: unexpected {result!r}")
    print("Terminal input: Fino, Lune and Lute preserved all 258 piped bytes")


def check_scheduler(fino, lune, lute):
    expect("Fino scheduler", run([fino, HERE / "fino-scheduler.luau"]), [SCHEDULER])
    expect("Lune scheduler", run([lune, "run", HERE / "lune-scheduler.luau"]), [SCHEDULER])
    expect("Lute scheduler", run([lute, "run", HERE / "lute-scheduler.luau"]), [SCHEDULER])
    expect("Fino scope lifecycle", run([fino, HERE.parent / "task-scope.luau"]), FINO_SCHEDULER)
    print("scheduler: Fino, Lune and Lute passed the shared probe; Fino also verified scope restart")


def check_http(fino, lune, lute):
    env = {**os.environ, "NO_PROXY": "127.0.0.1", "no_proxy": "127.0.0.1"}
    # Lune 0.11.2 binds port zero but its handle does not expose the assigned port.
    # Select an ephemeral port and retry only if another socket takes it before Lune.
    for _ in range(3):
        with socket.socket() as listener:
            listener.bind(("127.0.0.1", 0))
            port = listener.getsockname()[1]
        result = subprocess.run(
            [lune, "run", HERE / "lune-http.luau", str(port)],
            capture_output=True, text=True, env=env, timeout=15,
        )
        if result.returncode == 0 or "address already in use" not in result.stderr.lower():
            break
    if result.returncode:
        raise SystemExit(f"Lune HTTP exited {result.returncode}\n{result.stdout}{result.stderr}")
    expect("Lune HTTP", result, [HTTP])
    expect("Lute HTTP", run([lute, "run", HERE / "lute-http.luau"], env=env), [HTTP])
    expect("Fino HTTP", run([fino, HERE.parent / "http-loopback.luau"]), ["loopback streamed typed binary data"])
    print("HTTP: Lune and Lute passed the buffered loopback probe; Fino passed its streaming loopback probe")


def check_http_response(fino, lune, lute):
    payload = b"http\x00\xff\n"
    replies = []
    expected_replies = [("/response/truncated", len(payload) - 1), ("/response", len(payload))]

    class Response(BaseHTTPRequestHandler):
        timeout = 5

        def log_message(self, *_args):
            pass

        def do_GET(self):
            # Lune can send an absolute-form request target.
            path = urlsplit(self.path).path
            if path not in ("/response/truncated", "/response"):
                self.send_error(404)
                return
            body = payload[:-1] if path == "/response/truncated" else payload
            self.send_response(202)
            self.send_header("Connection", "close")
            self.send_header("Content-Type", "application/octet-stream")
            self.send_header("Content-Length", str(len(payload)))
            self.send_header("x-part", "one")
            self.send_header("x-part", "two")
            self.end_headers()
            written = self.wfile.write(body)
            self.wfile.flush()
            replies.append((path, written))

    env = {**os.environ, "NO_PROXY": "127.0.0.1", "no_proxy": "127.0.0.1"}
    cases = [
        ("fino", [fino], ["x-part[1]=one", "x-part[2]=two"]),
        ("lune", [lune, "run"], ["x-part=one"]),
        ("lute", [lute, "run"], ["x-part=one, two"]),
    ]
    with HTTPServer(("127.0.0.1", 0), Response) as listener, ThreadPoolExecutor(max_workers=1) as pool:
        listener.timeout = 5
        for name, command, expected in cases:
            replies.clear()
            served = [pool.submit(listener.handle_request) for _ in expected_replies]
            result = run([*command, HERE / f"{name}-http-response.luau", str(listener.server_port)], env=env)
            for request in served:
                request.result()
            if replies != expected_replies:
                raise SystemExit(f"{name} HTTP response: expected {expected_replies!r}, got {replies!r}")
            expect(f"{name} HTTP response", result, expected)
    print("HTTP response: all three rejected truncation, then read the exact bytes and expected repeated headers")


def check_http_redirects(fino, lune, lute):
    hits = Counter()
    hostname = "localhost."
    try:
        addresses = {result[4][0] for result in socket.getaddrinfo(hostname, None, type=socket.SOCK_STREAM)}
    except socket.gaierror:
        addresses = set()
    if "127.0.0.1" not in addresses or not addresses <= {"127.0.0.1", "::1"}:
        print(f"HTTP hostname probe skipped because {hostname} did not resolve to the expected loopback addresses")
        hostname = "127.0.0.1"

    class Redirects(BaseHTTPRequestHandler):
        def log_message(self, *_args):
            pass

        def do_GET(self):
            # Lune sends absolute-form request targets even on a direct connection.
            path = urlsplit(self.path).path
            hits[path] += 1
            base = f"http://{hostname}:{self.server.server_port}"
            routes = {
                "/absolute": (302, f"{base}/middle", b""),
                "/relative": (302, "./middle", b""),
                "/bare-relative": (302, "middle", b""),
                "/middle": (307, f"{base}/final", b""),
                "/final": (200, None, b"done"),
                "/loop": (302, f"{base}/loop", b""),
            }
            status, location, body = routes.get(path, (404, None, b""))
            if path == "/loop" and hits[path] > 24:
                status, location, body = 508, None, b"fixture cap"
            self.send_response(status)
            if location is not None:
                self.send_header("Location", location)
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

    cases = [
        ("Fino", [fino, HERE / "fino-http-redirects.luau"], "200:done", "200:done", "error", 3),
        ("Lune", [lune, "run", HERE / "lune-http-redirects.luau"], "302:", "error", "error", 11),
        ("Lute", [lute, "run", HERE / "lute-http-redirects.luau"], "200:done", "200:done", "508:fixture cap", 25),
    ]
    bypass = "127.0.0.1,localhost,localhost."
    env = {**os.environ, "NO_PROXY": bypass, "no_proxy": bypass}
    with HTTPServer(("127.0.0.1", 0), Redirects) as listener:
        url = f"http://{hostname}:{listener.server_port}"
        server = Thread(target=listener.serve_forever)
        server.start()
        try:
            for name, command, relative, bare, loop, requests in cases:
                hits.clear()
                result = run([*command, url], env=env)
                expect(f"{name} HTTP redirects", result,
                       [f"absolute=200:done relative={relative} bare={bare} loop={loop}"])
                deliveries = 1 if name == "Lune" else 3
                expected = {"/absolute": 1, "/relative": 1, "/bare-relative": 1, "/middle": deliveries,
                            "/final": deliveries, "/loop": requests}
                if hits != expected:
                    raise SystemExit(f"{name} HTTP redirects: expected {expected!r}, got {dict(hits)!r}")
        finally:
            listener.shutdown()
            server.join()
    if hostname == "localhost.":
        print("HTTP hostnames: all three resolved localhost. and connected over IPv4 loopback")
    print("HTTP redirects: Fino bounded the chain, Lune stopped at relative Locations, and Lute reached the fixture cap")


def check_websocket(fino, lune, lute):
    expect("Fino WebSocket echo", run([fino, HERE.parent / "websocket-loopback.luau"]),
           ["websocket echoed text, binary, and empty messages"])
    with tempfile.TemporaryDirectory(prefix="fino-ws-compat-") as directory:
        ready = Path(directory) / "ready"
        with subprocess.Popen(
            [fino, HERE / "fino-websocket-server.luau", ready],
            stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True,
        ) as server:
            try:
                until = time.monotonic() + 4
                while not ready.exists():
                    if server.poll() is not None or time.monotonic() >= until:
                        raise SystemExit("Fino WebSocket listener did not publish its loopback URL")
                    time.sleep(0.02)
                url = ready.read_text()
                for name, executable in [("lune", lune), ("lute", lute)]:
                    result = run([executable, "run", HERE / f"{name}-websocket.luau", url])
                    expect(f"{name} WebSocket echo", result,
                           ["websocket: text, binary, empty text, empty binary, close"])
                stdout, stderr = server.communicate(timeout=5)
                if server.returncode or stdout or stderr:
                    raise SystemExit(f"Fino WebSocket listener exited {server.returncode}\n{stdout}{stderr}")
            finally:
                if server.poll() is None:
                    server.kill()
                    server.communicate()
    print("WebSockets: Fino echoed text, binary, empty text, and empty binary to Lune and Lute")


def check_sse(fino, lune, lute):
    first = (
        ": ping\r\nevent: update\r\nid: 7\r\nretry: 125\r\n"
        "data: first\r\ndata: λ🧪\r\n\r\n"
    ).encode("utf-8")
    second = b"data: second\n\n"
    cases = [("fino", [fino], True), ("lune", [lune, "run"], False), ("lute", [lute, "run"], False)]
    env = {**os.environ, "NO_PROXY": "127.0.0.1", "no_proxy": "127.0.0.1"}
    for name, command, expected_early in cases:
        acknowledged = Event()
        observations = []

        class Events(BaseHTTPRequestHandler):
            def log_message(self, *_args):
                pass

            def do_GET(self):
                if urlsplit(self.path).path == "/ack":
                    acknowledged.set()
                    self.send_response(204)
                    self.end_headers()
                    return
                self.send_response(200)
                self.send_header("Content-Type", "text/event-stream")
                self.send_header("Content-Length", str(len(first) + len(second)))
                self.end_headers()
                self.wfile.write(first)
                self.wfile.flush()
                observations.append(acknowledged.wait(2))
                self.wfile.write(second)

        with ThreadingHTTPServer(("127.0.0.1", 0), Events) as listener:
            url = f"http://127.0.0.1:{listener.server_port}"
            worker = Thread(target=listener.serve_forever)
            worker.start()
            try:
                expect(f"{name} event stream", run([*command, HERE / f"{name}-sse.luau", url], env=env),
                       ["sse: received both events"])
                if observations != [expected_early]:
                    raise SystemExit(f"{name}: expected acknowledgement before EOF={expected_early}, got {observations!r}")
            finally:
                listener.shutdown()
                worker.join()
    print("Server-Sent Events: Fino acknowledged the first event before EOF; Lune and Lute HTTP request APIs buffered the response")


def check_checksum_stream(fino, lune, lute):
    example = HERE.parent / "checksum-stream"
    recovery = HERE / "fino-checksum-recovery.luau"
    for entry in (example / "server.luau", example / "client.luau", recovery):
        expect(entry.name, run([fino, "check", entry]), [])
    payload = b"stream\x00\xff\n"
    checksum = f"{len(payload)} {hashlib.sha256(payload).hexdigest()}"
    env = {**os.environ, "NO_PROXY": "127.0.0.1", "no_proxy": "127.0.0.1"}
    with tempfile.TemporaryDirectory(prefix="fino-checksum-stream-") as directory:
        root = Path(directory)
        (root / "artifact.bin").write_bytes(payload)
        (root / "service.toml").write_text('file = "artifact.bin"\n')
        with subprocess.Popen(
            [fino, example / "server.luau", "service.toml"], cwd=root,
            stdout=subprocess.PIPE, text=True,
        ) as service, ThreadPoolExecutor(max_workers=1) as pool:
            try:
                try:
                    url = pool.submit(service.stdout.readline).result(timeout=5).strip()
                except FutureTimeoutError as error:
                    raise SystemExit("checksum service did not publish its URL") from error
                if not url.startswith("http://127.0.0.1:"):
                    raise SystemExit(f"checksum service returned an invalid loopback URL: {url!r}")
                expect("Fino checksum source recovery", run([fino, recovery, url, root / "artifact.bin"]), [])
                expect("Fino checksum feed", run([fino, example / "client.luau", url], env=env),
                       [f"watch {checksum}", f"watch {checksum}", f"snapshot {checksum}"])
                for name, executable in [("lune", lune), ("lute", lute)]:
                    result = run([executable, "run", HERE / f"{name}-checksum-snapshot.luau", url], env=env)
                    expect(f"{name} checksum snapshot", result, [f"snapshot {checksum}"])
            finally:
                service.kill()
    print("Checksum service: Fino cancelled the live feed and all three clients matched the binary snapshot")


def check_tcp_echo(name, command, half_close, host, options=()):
    payload = b"tcp\0\xff"
    observed = []
    with socket.socket() as listener:
        listener.bind(("127.0.0.1", 0))
        listener.listen()
        listener.settimeout(5)

        def echo():
            try:
                with listener.accept()[0] as peer:
                    peer.settimeout(4)
                    with peer.makefile("rb") as incoming:
                        data = incoming.read(len(payload))
                        if half_close and incoming.read(1) != b"":
                            raise AssertionError("expected EOF before replying to Fino")
                        peer.sendall(data)
                        peer.shutdown(socket.SHUT_WR)
                        observed.append(data)
            except (OSError, AssertionError) as error:
                observed.append(error)

        worker = Thread(target=echo)
        worker.start()
        try:
            result = run([*command, str(listener.getsockname()[1]), host, *options])
            expect(f"{name} TCP echo via {host}", result, ["tcp: exact binary echo"])
        finally:
            worker.join()
        if observed != [payload]:
            raise SystemExit(f"{name} TCP peer via {host}: expected {payload!r}, got {observed!r}")


def check_lune_tcp_ttl(lune):
    cases = {
        "omitted", "0", "1", "64", "255", "256", "u32_max",
        "negative", "fraction", "numeric_string", "boolean", "nan", "infinity",
    }
    for family, address in [(socket.AF_INET, "127.0.0.1"), (socket.AF_INET6, "::1")]:
        try:
            listener = socket.socket(family)
        except OSError:
            if family != socket.AF_INET6:
                raise
            print("TCP TTL: skipped pinned Lune IPv6 probe because IPv6 sockets are unavailable")
            continue
        with listener:
            try:
                listener.bind((address, 0))
            except OSError:
                if family != socket.AF_INET6:
                    raise
                print("TCP TTL: skipped pinned Lune IPv6 probe because loopback is unavailable")
                continue
            listener.listen()
            listener.settimeout(0.1)
            stopped = Event()

            def drain():
                while not stopped.is_set():
                    try:
                        connection, _ = listener.accept()
                    except TimeoutError:
                        continue
                    connection.close()

            worker = Thread(target=drain)
            worker.start()
            try:
                command = [lune, "run", HERE / "lune-tcp-ttl.luau", str(listener.getsockname()[1]), address]
                result = run(command)
            finally:
                stopped.set()
                worker.join()
            rows = [line.split() for line in result.stdout.splitlines()]
            if (len(rows) != len(cases) or any(len(row) != 2 for row in rows)
                    or {row[0] for row in rows} != cases
                    or any(row[1] not in {"accepted", "rejected"} for row in rows)
                    or result.stderr):
                raise SystemExit(f"Lune TCP TTL via {address}: unexpected report {result!r}")
            accepted = {name for name, status in rows if status == "accepted"}
            if "omitted" not in accepted or accepted & {"negative", "fraction", "boolean", "nan", "infinity"}:
                raise SystemExit(f"Lune TCP TTL via {address}: unexpected types {accepted!r}")
            if family == socket.AF_INET and not {"1", "64", "255"} <= accepted:
                raise SystemExit(f"Lune TCP TTL via {address}: missing standard IPv4 TTL settings")
            print(f"Lune TCP TTL via {address}: accepted {', '.join(sorted(accepted))}")


def check_tcp(fino, lune, lute):
    expect("Lute TCP surface", run([lute, "run", HERE / "lute-tcp.luau"]),
           ["tcp: no public raw TCP surface"])
    hosts = ["127.0.0.1"]
    try:
        addresses = {info[4][0] for info in socket.getaddrinfo("localhost.", None, type=socket.SOCK_STREAM)}
    except socket.gaierror:
        addresses = set()
    if "127.0.0.1" in addresses and addresses <= {"127.0.0.1", "::1"}:
        hosts.append("localhost.")
    else:
        print("TCP: skipped 'localhost.' because system resolution did not return IPv4 loopback with only loopback addresses")
    for name, command, half_close in [
        ("Fino", [fino, HERE / "fino-tcp.luau"], True),
        ("Lune", [lune, "run", HERE / "lune-tcp.luau"], False),
    ]:
        for host in hosts:
            check_tcp_echo(name, command, half_close, host)
    print(f"TCP: Fino and Lune echoed exact bytes via {', '.join(repr(host) for host in hosts)}. "
          "Fino also half-closed before reply. Lute exposed no raw TCP API in the probe.")
    for host in ["127.0.0.1", "::ffff:127.0.0.1"]:
        check_tcp_echo("Fino TCP TTL 37", [fino, HERE / "fino-tcp.luau"], True, host, ("37",))
    check_lune_tcp_ttl(lune)


def check_mkdir(name, command, scratch):
    destination = scratch / f"{name}-mkdir"
    destination.mkdir()
    existing_file = destination / "file"
    existing_file.write_bytes(b"control")
    result = run([*command, HERE / f"{name}-mkdir.luau"], cwd=destination)
    expect(f"{name} mkdir", result, [MKDIR[name]])
    for path in ["leaf", "nested", "nested/child"]:
        if not (destination / path).is_dir():
            raise SystemExit(f"{name} mkdir did not create directory {path}")
    missing = destination / "missing"
    if name == "lune":
        if not (missing / "child").is_dir():
            raise SystemExit("Lune did not create missing parents by default")
    elif missing.exists():
        raise SystemExit(f"{name} mkdir created a parent without a request")
    if existing_file.read_bytes() != b"control":
        raise SystemExit(f"{name} mkdir altered an existing file")


def check_rmdir(name, command, scratch):
    destination = scratch / f"{name}-rmdir"
    (destination / "empty").mkdir(parents=True)
    for path in ["nonempty", "tree/nested"]:
        directory = destination / path
        directory.mkdir(parents=True)
        (directory / "sentinel").write_bytes(b"control")
    existing_file = destination / "file"
    existing_file.write_bytes(b"control")
    args = ["."] if name == "fino" else []
    expected = RMDIR[name]
    links = os.name == "posix"
    if links:
        for path in ["outside", "plain-target", "trailing-target"]:
            (destination / path).mkdir()
            (destination / path / "sentinel").write_bytes(b"control")
        (destination / "links").mkdir()
        (destination / "links/inside-link").symlink_to("../outside", target_is_directory=True)
        (destination / "plain-link").symlink_to("plain-target", target_is_directory=True)
        (destination / "trailing-link").symlink_to("trailing-target", target_is_directory=True)
        (destination / "dangling").symlink_to("absent", target_is_directory=True)
        args.append("links")
        link_results, surviving = RMDIR_LINKS[name]
        expected += f" {link_results}"
    expect(f"{name} rmdir", run([*command, HERE / f"{name}-rmdir.luau", *args], cwd=destination), [expected])
    for path in ["empty", "tree"]:
        if (destination / path).exists():
            raise SystemExit(f"{name} rmdir did not remove {path}")
    nonempty = destination / "nonempty"
    if name == "lune":
        if nonempty.exists():
            raise SystemExit("Lune did not remove nonempty directory by default")
    elif (nonempty / "sentinel").read_bytes() != b"control":
        raise SystemExit(f"{name} rmdir altered a nonempty directory without recursion")
    if existing_file.read_bytes() != b"control":
        raise SystemExit(f"{name} rmdir altered an existing file")
    if links:
        actual = (
            (destination / "plain-link").is_symlink(),
            (destination / "plain-target/sentinel").is_file(),
            (destination / "trailing-target").is_dir(),
            (destination / "dangling").is_symlink(),
        )
        if (actual != surviving or not (destination / "trailing-link").is_symlink()
                or not (destination / "plain-target").is_dir()
                or (destination / "links").exists()
                or (destination / "outside/sentinel").read_bytes() != b"control"):
            raise SystemExit(f"{name} rmdir symlink case left an unexpected tree: {actual}")
        if name == "fino" and (destination / "trailing-target/sentinel").read_bytes() != b"control":
            raise SystemExit("Fino rmdir altered the trailing-slash symlink target")
    return len(expected.split())


def unlink_follows_slash(scratch):
    """Report whether this kernel removes the target of `link/`, as macOS 15 does."""
    directory = Path(tempfile.mkdtemp(dir=scratch))
    (directory / "target").write_bytes(b"target")
    (directory / "link").symlink_to("target")
    try:
        os.unlink(f"{directory}/link/")
    except OSError:
        return False
    return not (directory / "target").exists()


def check_remove_file(name, command, scratch):
    destination = scratch / f"{name}-remove-file"
    # Fino rejects the trailing slash itself. Lune and Lute leave it to the kernel.
    follows = os.name == "posix" and name != "fino" and unlink_follows_slash(scratch)
    directory = destination / "directory"
    directory.mkdir(parents=True)
    (directory / "sentinel").write_bytes(b"directory")
    (destination / "regular").write_bytes(b"file")
    args = ["."] if name == "fino" else []
    expected = "ok error error"
    removed = ["regular"]
    if os.name == "posix":
        (destination / "file-target").write_bytes(b"\x00\xff\n")
        (destination / "dir-target").mkdir()
        (destination / "dir-target/sentinel").write_bytes(b"target")
        for link, target in [
            ("file-link", "file-target"),
            ("dir-link", "dir-target"),
            ("dangling", "absent"),
            ("file-link-slash", "file-target"),
            ("dir-link-slash", "dir-target"),
        ]:
            (destination / link).symlink_to(target, target_is_directory=target == "dir-target")
        args.append("links")
        expected += f" ok ok ok {'ok' if follows else 'error'} error"
        removed.extend(["file-link", "dir-link", "dangling"])
        if follows:
            removed.append("file-target")
    result = run([*command, HERE / f"{name}-remove-file.luau", *args], cwd=destination)
    expect(f"{name} remove file", result, [expected])
    for path in [*removed, "missing"]:
        if os.path.lexists(destination / path):
            raise SystemExit(f"{name} remove file left an entry at {path}")
    if (directory / "sentinel").read_bytes() != b"directory":
        raise SystemExit(f"{name} remove file altered the directory")
    if os.name == "posix":
        if (
            (not follows and (destination / "file-target").read_bytes() != b"\x00\xff\n")
            or (destination / "dir-target/sentinel").read_bytes() != b"target"
            or (destination / "file-link-slash").readlink() != Path("file-target")
            or (destination / "dir-link-slash").readlink() != Path("dir-target")
            or os.path.lexists(destination / "absent")
        ):
            raise SystemExit(f"{name} remove file altered a symlink target or a trailing-slash link")
    return len(expected.split())


def check_copy_file(name, command, scratch):
    destination = scratch / f"{name}-copy-file"
    destination.mkdir()
    payload = b"payload\x00\xff\n"
    for path, contents in [
        ("source", payload),
        ("default-target", b"default"),
        ("overwrite-target", b"overwrite"),
        ("self", b"self"),
    ]:
        (destination / path).write_bytes(contents)
    args = ["."] if name == "fino" else []
    expected = COPY_FILE[name]
    links = os.name == "posix"
    if links:
        (destination / "link-target-default").write_bytes(b"keep by default")
        (destination / "link-target-overwrite").write_bytes(b"keep on overwrite")
        (destination / "dir-target").mkdir()
        (destination / "dir-target/sentinel").write_bytes(b"directory")
        symlinks = {
            "source-link": "source",
            "dangling-source": "missing",
            "to-link-default": "link-target-default",
            "to-link-overwrite": "link-target-overwrite",
            "to-dangling": "absent-target",
            "to-dir-link": "dir-target",
            "from-dir-link": "dir-target",
        }
        for link, target in symlinks.items():
            (destination / link).symlink_to(target, target_is_directory=target == "dir-target")
        args.append("links")
        expected += f" {COPY_FILE_LINKS[name]}"
    result = run([*command, HERE / f"{name}-copy-file.luau", *args], cwd=destination)
    expect(f"{name} copy file", result, [expected])
    files = {
        "source": payload,
        "fresh": payload,
        "default-target": payload if name == "lute" else b"default",
        "overwrite-target": payload,
        "self": b"" if name == "lune" else b"self",
    }
    absent = ["missing", "missing-output"]
    if links:
        files.update({
            "from-link": payload,
            "link-target-default": payload if name == "lute" else b"keep by default",
            "link-target-overwrite": b"keep on overwrite" if name == "fino" else payload,
            "dir-target/sentinel": b"directory",
        })
        absent.append("from-dangling")
        if name == "fino":
            absent.append("absent-target")
        else:
            files["absent-target"] = payload
        if name == "lune":
            if (destination / "from-dir-copy").is_symlink():
                raise SystemExit("Lune copied the directory link itself")
            files["from-dir-copy/sentinel"] = b"directory"
        else:
            absent.append("from-dir-copy")
        for link, target in symlinks.items():
            if (destination / link).readlink() != Path(target):
                raise SystemExit(f"{name} copy file altered symlink {link}")
        if set((destination / "dir-target").iterdir()) != {destination / "dir-target/sentinel"}:
            raise SystemExit(f"{name} copy file added entries to the directory target")
    for path, contents in files.items():
        entry = destination / path
        if entry.is_symlink() or entry.read_bytes() != contents:
            raise SystemExit(f"{name} copy file left unexpected bytes or entry type at {path}")
    for path in absent:
        if os.path.lexists(destination / path):
            raise SystemExit(f"{name} copy file created an unexpected entry at {path}")
    return len(expected.split())


def tree_snapshot(path):
    if path.is_symlink():
        return ("link", os.readlink(path))
    if path.is_dir():
        return {child.name: tree_snapshot(child) for child in path.iterdir()}
    return path.read_bytes() if path.exists() else None


def check_copy_dir(name, command, scratch):
    root = scratch / f"{name}-copy-dir"
    (root / "source/nested").mkdir(parents=True)
    (root / "source/empty").mkdir()
    payload = b"payload\x00\xff\n"
    (root / "source/nested/data").write_bytes(payload)
    (root / "empty").mkdir()
    (root / "control").mkdir()
    (root / "control/keep").write_bytes(b"control")
    for existing in [
        "existing", "overwrite", "nested-dest-link", "failed-overwrite", "overwrite-dangling-source",
    ]:
        (root / existing / "nested").mkdir(parents=True)
        (root / existing / "only").write_bytes(b"old")
    (root / "overwrite/nested/data").write_bytes(b"old")
    (root / "nested-dest-link/nested/data").symlink_to("../../control/keep")
    (root / "over-file").write_bytes(b"old")
    (root / "source-link").symlink_to("source")
    for destination in ["to-link", "overwrite-link"]:
        (root / destination).symlink_to("control")
    (root / "to-dangling").symlink_to("missing-target")
    (root / "nested-links").mkdir()
    (root / "nested-links/file").symlink_to("../control/keep")
    (root / "nested-links/dir").symlink_to("../control")
    (root / "nested-dangling").mkdir()
    (root / "nested-dangling/link").symlink_to("../missing-source-target")

    copied = {"nested": {"data": payload}, "empty": {}}
    cases = [
        ("source", "fresh", False),
        ("source", "fresh-overwrite", True),
        ("empty", "empty-copy", False),
        ("missing-source", "from-missing", False),
        ("source", "existing", False),
        ("source", "overwrite", True),
        ("source", "over-file", True),
        ("source-link", "from-link", False),
        ("source", "to-link", False),
        ("source", "overwrite-link", True),
        ("source", "to-dangling", True),
        ("nested-links", "links-copy", False),
        ("nested-dangling", "dangling-copy", False),
        ("source", "nested-dest-link", True),
        ("missing-source", "failed-overwrite", True),
        ("nested-dangling", "overwrite-dangling-source", True),
    ]
    successes = {
        "fino": {
            "fresh": copied,
            "fresh-overwrite": copied,
            "empty-copy": {},
            "overwrite": copied,
            "over-file": copied,
            "overwrite-link": copied,
            "to-dangling": copied,
            "links-copy": {"file": ("link", "../control/keep"), "dir": ("link", "../control")},
            "dangling-copy": {"link": ("link", "../missing-source-target")},
            "nested-dest-link": copied,
            "overwrite-dangling-source": {"link": ("link", "../missing-source-target")},
        },
        "lune": {
            "fresh": copied,
            "fresh-overwrite": copied,
            "empty-copy": {},
            "overwrite": copied,
            "over-file": copied,
            "from-link": copied,
            "overwrite-link": copied,
            "links-copy": {"file": b"control", "dir": {"keep": b"control"}},
            "nested-dest-link": copied,
        },
        "lute": {},
    }[name]
    for source, destination, overwrite in cases:
        expected = tree_snapshot(root)
        args = [source, destination]
        if name != "lute" and overwrite:
            args.append("overwrite")
        result = run([*command, HERE / f"{name}-copy-dir.luau", *args], cwd=root)
        expect(f"{name} copy directory {source} to {destination}", result,
               ["ok" if destination in successes else "error"])
        if destination in successes:
            expected[destination] = successes[destination]
        elif name == "lute" and destination in {"over-file", "to-dangling"}:
            # On macOS the failed directory copy removed the destination entry.
            del expected[destination]
            if destination == "to-dangling":
                expected["missing-target"] = b""
        if tree_snapshot(root) != expected:
            raise SystemExit(f"{name} directory copy changed unexpected entries: {source} to {destination}")
    return f"{len(cases)} directory copy cases passed"


def check_move_file(name, command, scratch):
    if name == "lute":
        result = run([*command, HERE / "lute-move-file.luau"], cwd=scratch)
        expect("lute move API", result, ["move and rename unavailable"])
        return "file move API absent"

    destination = scratch / f"{name}-move-file"
    destination.mkdir()
    payload = b"payload\x00\xff\n"
    for path, contents in {
        "src-fresh": payload,
        "src-existing": payload,
        "src-overwrite": payload,
        "src-self": payload,
        "dest-existing": b"default",
        "dest-overwrite": b"overwrite",
    }.items():
        (destination / path).write_bytes(contents)
    args = ["."] if name == "fino" else []
    expected = MOVE_FILE[name]
    links = os.name == "posix"
    if links:
        for path in ["to-link", "to-link-ow", "to-dangling", "to-dangling-ow", "to-dir-link"]:
            (destination / f"src-{path}").write_bytes(payload)
        (destination / "source-target").write_bytes(b"source target")
        (destination / "target-default").write_bytes(b"default target")
        (destination / "target-overwrite").write_bytes(b"overwrite target")
        (destination / "actual-directory").mkdir()
        (destination / "actual-directory/sentinel").write_bytes(b"directory")
        (destination / "relocated").mkdir()
        for link, target in {
            "src-link": "source-target",
            "src-relative": "source-target",
            "src-dangling": "absent-source",
            "src-dir-link": "actual-directory",
            "dest-link": "target-default",
            "dest-link-ow": "target-overwrite",
            "dest-dangling": "absent-dest",
            "dest-dangling-ow": "absent-dest-ow",
            "dest-dir-link": "actual-directory",
        }.items():
            (destination / link).symlink_to(target, target_is_directory=target == "actual-directory")
        args.append("links")
        expected += f" {MOVE_FILE_LINKS[name]}"
    result = run([*command, HERE / f"{name}-move-file.luau", *args], cwd=destination)
    expect(f"{name} move file", result, [expected])
    files = {
        "dest-fresh": payload,
        "src-existing": payload,
        "dest-existing": b"default",
        "dest-overwrite": payload,
        "src-self": payload,
    }
    absent = ["src-fresh", "src-overwrite", "missing", "dest-missing"]
    if links:
        files.update({
            "source-target": b"source target",
            "src-to-link": payload,
            "target-default": b"default target",
            "target-overwrite": b"overwrite target",
            "actual-directory/sentinel": b"directory",
            "dest-link-ow": payload,
            "dest-dangling-ow": payload,
            "dest-dir-link": payload,
        })
        absent.extend([
            "src-link", "src-dir-link", "src-relative", "src-to-link-ow",
            "src-to-dangling-ow", "src-to-dir-link", "absent-source",
            "absent-dest", "absent-dest-ow", "relocated/source-target",
        ])
        remaining_links = {
            "from-link": "source-target",
            "from-dir-link": "actual-directory",
            "dest-link": "target-default",
            "relocated/from-relative": "source-target",
        }
        if name == "fino":
            absent.append("src-dangling")
            remaining_links["from-dangling"] = "absent-source"
            remaining_links["dest-dangling"] = "absent-dest"
            files["src-to-dangling"] = payload
        else:
            absent.extend(["src-to-dangling", "from-dangling"])
            remaining_links["src-dangling"] = "absent-source"
            files["dest-dangling"] = payload
        for link, target in remaining_links.items():
            if (destination / link).readlink() != Path(target):
                raise SystemExit(f"{name} move file altered symlink {link}")
        if set((destination / "actual-directory").iterdir()) != {destination / "actual-directory/sentinel"}:
            raise SystemExit(f"{name} move file added entries to the directory target")
    for path, contents in files.items():
        entry = destination / path
        if entry.is_symlink() or entry.read_bytes() != contents:
            raise SystemExit(f"{name} move file left unexpected bytes or entry type at {path}")
    for path in absent:
        if os.path.lexists(destination / path):
            raise SystemExit(f"{name} move file left an unexpected entry at {path}")
    return f"{len(expected.split())} file move cases passed"


def check_symlinks(name, command, scratch):
    destination = scratch / f"{name}-symlinks"
    (destination / "directory").mkdir(parents=True)
    (destination / "directory/sentinel").write_bytes(b"directory")
    (destination / "links").mkdir()
    (destination / "file").write_bytes(b"payload\x00\xff\n")
    args = [*command, HERE / f"{name}-symlinks.luau", destination]
    if name == "lune":
        (destination / "seed-file-link").symlink_to("file")
        (destination / "seed-dangling").symlink_to("missing")
        expect("lune symlinks", run(args), ["symlink creation and target text unavailable"])
        return "symlink creation and target text unavailable"

    expected = "ok ok ok ok error error error error error"
    if name == "fino":
        expected += " error"
    elif sys.platform == "darwin":
        args.append("probe-empty")
        expected += " ok"
    expect(f"{name} symlinks", run(args), [expected])
    targets = {
        "links/absolute": str(destination / "file"),
        "links/relative": ".././file",
        "links/directory": "../directory",
        "links/dangling": "../missing",
    }
    if name == "lute" and sys.platform == "darwin":
        targets["links/empty-target"] = ""
    else:
        if os.path.lexists(destination / "links/empty-target"):
            raise SystemExit(f"{name} created a link with an empty target")
    for link, target in targets.items():
        if os.readlink(destination / link) != target:
            raise SystemExit(f"{name} symlink changed the stored target for {link}")
    for name_to_check in ["missing", "absent", "links/trailing"]:
        if os.path.lexists(destination / name_to_check):
            raise SystemExit(f"{name} left an unexpected entry at {name_to_check}")
    if ((destination / "links/relative").read_bytes() != b"payload\x00\xff\n"
            or (destination / "links/directory/sentinel").read_bytes() != b"directory"
            or (destination / "file").is_symlink()):
        raise SystemExit(f"{name} symlink altered a target or a destination collision")
    return f"{len(expected.split())} symlink cases passed"


def check_hard_links(name, command, scratch):
    script = HERE / f"{name}-hard-links.luau"
    if name == "lune":
        expect("lune hard links", run([*command, script]), ["hard-link creation unavailable"])
        return "hard-link creation unavailable"

    root = scratch / f"{name}-hard-links"
    (root / "folder").mkdir(parents=True)
    payload = b"payload\x00\xff\n"
    (root / "source").write_bytes(payload)
    (root / "occupied").write_bytes(b"occupied")
    # The pinned Lute symlink-source results were measured on macOS.
    symlinks = sys.platform == "darwin" or (os.name == "posix" and name == "fino")
    args = [*command, script, root]
    expected = "ok error error error error error error error"
    if symlinks:
        (root / "link-target").write_bytes(b"target")
        (root / "source-symlink").symlink_to("link-target")
        (root / "source-dangling").symlink_to("missing-target")
        (root / "blocked-link").symlink_to("missing-destination")
        args.append("symlinks")
        expected += " error ok error"
    expect(f"{name} hard links", run(args), [expected])
    source = root / "source"
    linked = root / "linked"
    if linked.is_symlink() or not source.samefile(linked) or linked.read_bytes() != payload:
        raise SystemExit(f"{name} did not create a second name for the source file")
    if (root / "occupied").read_bytes() != b"occupied":
        raise SystemExit(f"{name} changed an occupied destination")
    if symlinks:
        followed = root / "from-symlink"
        target = root / "link-target"
        if followed.is_symlink() or not followed.samefile(target) or followed.read_bytes() != b"target":
            raise SystemExit(f"{name} did not share the source symlink's target file")
        for link, target in {
            "source-symlink": "link-target",
            "source-dangling": "missing-target",
            "blocked-link": "missing-destination",
        }.items():
            if os.readlink(root / link) != target:
                raise SystemExit(f"{name} changed {link}")
    for path in [
        "from-missing", "from-directory", "missing-parent", "trailing-source",
        "trailing-destination", "from-dangling", "missing-target", "missing-destination",
    ]:
        if os.path.lexists(root / path):
            raise SystemExit(f"{name} left an unexpected entry at {path}")
    linked.write_bytes(b"changed in place")
    if source.read_bytes() != b"changed in place":
        raise SystemExit(f"{name} hard link did not share an in-place write")
    linked.unlink()
    if source.read_bytes() != b"changed in place":
        raise SystemExit(f"{name} unlinking one alias changed the other")
    return f"{len(expected.split())} hard-link cases passed"


def check_lune_process_exec(fino, lune, scratch, env):
    fixture = [sys.executable, HERE / "child.py", scratch]
    output = ["process.exec: captured status and bytes, argv, cwd, environment, stdin, signal, launch failure"]
    expect("Lune process.exec", run([lune, "run", HERE / "lune-process-exec.luau", *fixture], env=env), output)
    expect("Fino process.exec", run([fino, HERE / "fino-lune-process-exec.luau", *fixture], env=env), output)
    print("process.exec: Fino and Lune matched all seven cases")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in EXPECTED:
        parser.add_argument(f"--{name}", required=True, type=executable, metavar="EXECUTABLE")
    args = parser.parse_args()
    for name, expected in VERSIONS.items():
        actual = run([getattr(args, name), "--version"]).stdout.strip()
        if actual != expected:
            parser.error(f"expected {name} version {expected!r}, got {actual!r}")

    with tempfile.TemporaryDirectory(prefix="fino-runtime-compat-") as temporary:
        scratch = Path(temporary).resolve()
        root = scratch / "files"
        (root / "nested" / "empty").mkdir(parents=True)
        (root / "with space.txt").write_bytes(b"first\r\nsecond\n")
        (root / "binary.bin").write_bytes(b"\x00\xff\n")
        (root / "nested" / "inner.txt").write_text("nested\n")
        (scratch / "cwd.txt").write_text("cwd fixture\n")
        if os.name == "posix":
            path_scratch = scratch / "paths"
            path_scratch.mkdir()
            check_paths(args.fino, args.lune, args.lute, path_scratch)
        env = {
            **os.environ,
            "FINO_COMPAT_OVERLAY": "parent value",
            "FINO_COMPAT_PARENT": "inherited",
            "FINO_COMPAT_EMPTY": "original empty",
            "FINO_COMPAT_DROP": "original drop",
        }
        if os.name == "posix":
            check_lune_process_exec(args.fino, args.lune, scratch, env)
        for name, expected in EXPECTED.items():
            runner = getattr(args, name)
            command = [runner] if name == "fino" else [runner, "run"]
            check_mkdir(name, command, scratch)
            removal_cases = check_rmdir(name, command, scratch)
            file_cases = check_remove_file(name, command, scratch)
            copy_cases = check_copy_file(name, command, scratch)
            dir_copy = check_copy_dir(name, command, scratch) if sys.platform == "darwin" else "directory copy comparison skipped"
            move_result = check_move_file(name, command, scratch)
            symlink_result = check_symlinks(name, command, scratch) if os.name == "posix" else "symlink fixture skipped"
            hard_link_result = check_hard_links(name, command, scratch)
            fixture = [*command, HERE / f"{name}.luau", root, scratch, sys.executable, HERE / "child.py"]
            if os.name == "posix" and name in ("fino", "lute"):
                fixture.append("signal")
                expected = [*expected, "process signal: SIGTERM"]
            expect(name, run(fixture, env=env), expected)
            if (scratch / "mutation").exists():
                raise SystemExit(f"{name}: mutation fixture did not remove its directory")
            print(
                f"{name}: {len(expected)} filesystem/process probes, 8 mkdir, "
                f"{removal_cases} rmdir, {file_cases} file removal and {copy_cases} file copy cases passed, "
                f"{dir_copy}, {move_result}, {symlink_result}, {hard_link_result}"
            )
    failed = False
    for check in (check_toml, check_yaml, check_regex, check_time, check_base64, check_gzip, check_hash, check_stdio_bytes, check_scheduler, check_http, check_http_response, check_http_redirects, check_websocket, check_sse, check_checksum_stream, check_tcp):
        try:
            check(args.fino, args.lune, args.lute)
        except (OSError, subprocess.TimeoutExpired, SystemExit) as error:
            print(error, file=sys.stderr)
            failed = True
    if failed:
        raise SystemExit(1)


if __name__ == "__main__":
    main()
