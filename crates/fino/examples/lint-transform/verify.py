"""Verify the pinned Lute lint and transform workflow against Fino."""

import argparse
import json
from pathlib import Path
import shutil
import subprocess
import tempfile


HERE = Path(__file__).resolve().parent
LUTE_VERSION = "1.0.0"


def executable(value):
    path = shutil.which(value)
    if path is None:
        raise argparse.ArgumentTypeError(f"executable not found: {value}")
    return Path(path).absolute()


def run(argv, root, status=0):
    try:
        result = subprocess.run(argv, cwd=root, capture_output=True, timeout=30)
    except subprocess.TimeoutExpired as error:
        raise SystemExit(f"{argv!r} timed out after {error.timeout} seconds") from None
    if result.returncode != status or result.stderr:
        raise SystemExit(
            f"{argv!r}: expected status {status}, got {result.returncode}\n"
            f"{result.stdout.decode(errors='replace')}{result.stderr.decode(errors='replace')}"
        )
    return result


def expect(actual, expected):
    if actual != expected:
        raise SystemExit(f"expected {expected!r}, got {actual!r}")


def lute_diagnostics(result, source):
    report = json.loads(result.stdout)
    files = report["items"]
    expect([Path(file["uri"]).name for file in files], [source])
    return {item["code"]: item for item in files[0]["items"]}


def verify_lint(lute, fino, root, original):
    subject = root / "subject.luau"
    f = json.loads(run([fino, "check", "--json", subject.name], root).stdout)
    expect(f["ok"], True)
    expect([item["code"] for item in f["diagnostics"]], ["LocalUnused"])
    warning = f["diagnostics"][0]
    expect(warning["path"], subject.name)
    expect(warning["severity"], "warning")
    expect(warning["range"], {"start": {"line": 4, "column": 31}, "end": {"line": 4, "column": 37}})

    lint = [lute, "lint", "--json"]
    diagnostics = lute_diagnostics(run([*lint, subject.name], root), subject.name)
    expect(sorted(diagnostics), ["parenthesized_conditions", "unused_variable"])
    unused = diagnostics["unused_variable"]
    expect(unused["severity"], 2)
    expect(unused["range"], {"start": {"line": 3, "character": 34}, "end": {"line": 3, "character": 40}})
    parenthesized = diagnostics["parenthesized_conditions"]
    expect(parenthesized["suggestedfix"], {"range": parenthesized["range"], "fix": "enabled"})
    expect(subject.read_bytes(), original)

    # Check the status separately from the configured severity and parse diagnostics.
    (root / "severity.luau").write_bytes(
        b'return { lute = { lint = { ruleconfigs = { unused_variable = { severity = "error" } } } } }\n'
    )
    elevated = run([*lint, "--config", "severity.luau", subject.name], root)
    expect(lute_diagnostics(elevated, subject.name)["unused_variable"]["severity"], 1)
    bad = root / "invalid.luau"
    bad.write_bytes(b"--!strict\nlocal =\n")
    invalid_lint = run([*lint, bad.name], root)
    heading, _, payload = invalid_lint.stdout.partition(b"\n\n")
    expect(heading.startswith(b"Error linting file ") and b"parsing failed" in heading, True)
    expect(json.loads(payload)["items"], [])
    invalid_check = run([fino, "check", "--json", bad.name], root, status=1)
    failure = json.loads(invalid_check.stdout)
    expect(failure["ok"], False)
    expect(any(
        item["severity"] == "error" and item["code"] == "SyntaxError"
        for item in failure["diagnostics"]
    ), True)
    print("Lint: same unused variable, Fino scalar columns 31..37, Lute byte offsets 34..40")
    print("Lute lint: status 0 for configured severity error and for malformed input with mixed stdout")

    fixed = root / "fixed.luau"
    fixed.write_bytes(original)
    result = run([*lint, "--auto-fix", fixed.name], root)
    expect(sorted(lute_diagnostics(result, fixed.name)), ["unused_variable"])
    expect(fixed.read_bytes(), original.replace(b"if (enabled) then", b"if enabled then"))
    expect(subject.read_bytes(), original)
    expected = "café🧪:v1\n".encode("utf-8")
    expect(run([fino, subject.name], root).stdout, expected)
    expect(run([fino, fixed.name], root).stdout, expected)
    print("Auto-fix: removed parentheses on a copy and preserved Fino output")
    return fixed


def verify_transform(lute, fino, root, fixed):
    clean = fixed.read_bytes()
    candidate = root / "candidate.luau"
    transform = [lute, "transform", "--output", candidate.name, "migrate-version.luau", fixed.name]
    dry_run = run([*transform[:2], "--dry-run", *transform[2:]], root)
    expect(b"Executing in dry run mode" in dry_run.stdout, True)
    expect(b"Processed 1 files!" in dry_run.stdout, True)
    expect(b'"v2"' in dry_run.stdout, False)
    expect(fixed.read_bytes(), clean)
    expect(candidate.exists(), False)

    run(transform, root)
    expect(fixed.read_bytes(), clean)
    expect(candidate.read_bytes(), clean.replace(b'then "v1" else', b'then "v2" else'))
    report = json.loads(run([fino, "check", "--json", candidate.name], root).stdout)
    expect(report["ok"], True)
    expect(run([fino, candidate.name], root).stdout, "café🧪:v2\n".encode("utf-8"))
    print("Transform: dry run wrote nothing, output mode produced a checked candidate beside its input")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--lute", type=executable, required=True)
    parser.add_argument("--fino", type=executable, required=True)
    args = parser.parse_args()

    with tempfile.TemporaryDirectory(prefix="fino-lint-transform-") as temporary:
        root = Path(temporary)
        version = run([args.lute, "--version"], root).stdout.decode().strip()
        if version != LUTE_VERSION:
            parser.error(f"expected Lute {LUTE_VERSION}, got {version}")
        for name in ("subject.luau", "migrate-version.luau"):
            shutil.copyfile(HERE / name, root / name)
        original = (root / "subject.luau").read_bytes()
        fixed = verify_lint(args.lute, args.fino, root, original)
        verify_transform(args.lute, args.fino, root, fixed)
        expect((root / "subject.luau").read_bytes(), original)


if __name__ == "__main__":
    main()
