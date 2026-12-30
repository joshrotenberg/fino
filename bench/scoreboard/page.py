"""Render results.json as a self-contained page and as a plain-text table.

The page is static HTML with inline CSS and a few lines of inline script for
the theme switch. It loads nothing from the network. Every ranking shown here
(leader, distance from first, within 5%, within noise) is read from
results.json; nothing is recomputed or judged in the page.
"""

from __future__ import annotations

from html import escape

ROLE_ORDER = {"fino": 0, "contender": 1, "reference": 2}


def number(value: float, digits: int = 3) -> str:
    """A number with `digits` significant figures and thousands separators."""
    if value == 0:
        return "0"
    magnitude = abs(value)
    if magnitude >= 10 ** digits:
        return f"{value:,.0f}"
    decimals = digits - 1
    probe = magnitude
    while probe >= 10 and decimals > 0:
        probe /= 10
        decimals -= 1
    while probe < 1 and decimals < 9:
        probe *= 10
        decimals += 1
    return f"{value:,.{decimals}f}"


def percent(share: float) -> str:
    """A share as a percentage that never rounds a non-zero value to zero."""
    if 0 < share < 0.0001:
        return "under 0.01%"
    return f"{share * 100:.2f}%" if share < 0.1 else f"{share * 100:.0f}%"


def quantity(value: float, unit: str) -> str:
    if unit == "s":
        if value < 1e-3:
            return f"{number(value * 1e6)} µs"
        if value < 1:
            return f"{number(value * 1e3)} ms"
        return f"{number(value)} s"
    if unit == "bytes":
        return f"{number(value / 1048576)} MiB"
    if unit == "req/s":
        return f"{value:,.0f} req/s"
    return f"{number(value)} {unit}"


def scale(value: float, unit: str) -> tuple[float, str]:
    """The divisor and label `quantity` would use for this value."""
    if unit == "s":
        if value < 1e-3:
            return 1e-6, "µs"
        if value < 1:
            return 1e-3, "ms"
        return 1.0, "s"
    if unit == "bytes":
        return 1048576.0, "MiB"
    return 1.0, unit


def interval(low: float, high: float, unit: str) -> str:
    """`low–high unit`, both ends on the scale of the upper end."""
    divisor, label = scale(high, unit)
    if unit == "req/s":
        return f"{low:,.0f}–{high:,.0f} {label}"
    return f"{number(low / divisor)}–{number(high / divisor)} {label}"


def ordered_runtimes(results: dict) -> list[dict]:
    present = [runtime for runtime in results["runtimes"] if runtime["status"] == "present"]
    return sorted(present, key=lambda runtime: ROLE_ORDER[runtime["role"]])


def column_title(runtime: dict) -> str:
    if runtime["role"] != "fino":
        return runtime["name"]
    return f"Fino ({runtime['label']}, baseline)" if runtime.get("baseline") else f"Fino ({runtime['label']})"


def first_word(row: dict) -> str:
    """The badge of a first place; `row["leaders"]` has more than one entry when medians tie."""
    return "1st (tie)" if len(row["leaders"]) > 1 else "1st"


def outcome(cell: dict) -> str:
    """`failed (known)`, `timeout (unexpected)`, `not ranked`, ... for a cell that is not ranked."""
    if cell["status"] == "unranked":
        return "not ranked"
    if cell["status"] not in ("failed", "timeout"):
        return cell["status"]
    return f"{cell['status']} ({'known' if 'expected' in cell else 'unexpected'})"


def error_share(cell: dict) -> str:
    """`socket errors 0.26%` for an HTTP cell; the share is shown even when it is zero."""
    return f"socket errors {percent(cell['socket_error_rate']) if cell['socket_error_rate'] else '0%'}"


def cell_alerts(cell: dict) -> list[str]:
    """The caveats of a cell that has a number."""
    alerts = []
    if "note" in cell:
        alerts.append(cell["note"])
    load = cell.get("load", {})
    if load.get("busy"):
        alerts.append(f"busy machine: others used {load['others_cores']:.1f} cores")
    if "stale_expectation" in cell:
        alerts.append("listed as a known failure, but it did not happen")
    return alerts


def standing(row: dict, runtime_id: str, names: dict[str, str]) -> str:
    """Words for a cell's place relative to the row's leader."""
    cell = row["cells"][runtime_id]
    if row["leader"] is None or "vs_first" not in cell:
        return ""
    if runtime_id in row["leaders"]:
        return first_word(row)
    ratio = cell["vs_first"]
    word = "slower" if row["better"] == "lower" else "lower"
    if row["unit"] == "bytes":
        word = "larger"
    if ratio < 1:
        ahead = "faster" if row["unit"] != "bytes" else "smaller"
        if row["better"] == "higher":
            ahead = "higher"
        return f"{number(1 / ratio)}× {ahead} than 1st"
    if cell.get("within_5pct"):
        return f"within 5% (+{(ratio - 1) * 100:.1f}%)"
    return f"{number(ratio)}× {word}"


# --------------------------------------------------------------------------
# Plain text


def text_table(results: dict) -> str:
    runtimes = ordered_runtimes(results)
    names = {runtime["id"]: column_title(runtime) for runtime in runtimes}
    header = ["row"] + [names[runtime["id"]] for runtime in runtimes]
    lines = [header]
    for row in results["rows"]:
        line = [row["title"]]
        for runtime in runtimes:
            cell = row["cells"].get(runtime["id"], {"status": "unsupported"})
            if cell["status"] == "ok":
                text = quantity(cell["median"], row["unit"])
                if runtime["id"] in row["leaders"]:
                    text += " *"
            elif cell["status"] == "unranked":
                text = f"({quantity(cell['median'], row['unit'])}, not ranked)"
            elif cell["status"] == "unsupported":
                text = "-"
            else:
                text = outcome(cell)
            line.append(text)
        lines.append(line)
    widths = [max(len(line[index]) for line in lines) for index in range(len(header))]
    out = []
    for line in lines:
        out.append("  ".join(text.ljust(widths[index]) if index == 0 else text.rjust(widths[index])
                             for index, text in enumerate(line)).rstrip())
    out.append("* = first among Fino and the contenders; a failed, timed-out or unranked cell is never first")
    return "\n".join(out)


# --------------------------------------------------------------------------
# HTML

STYLE = """
:root {
  color-scheme: light;
  --page: #f7f7f5; --surface: #ffffff; --surface-2: #f1f1ee; --line: #dededa;
  --text: #191919; --muted: #5f5f5f; --bar: #257de0; --bar-track: #e6e6e2;
  --fino-tint: #eef5fd; --first: #0f4a96; --first-bg: #cce3fd;
  --bad: #b3261e; --warn: #8a5a00; --link: #1757ac;
}
@media (prefers-color-scheme: dark) {
  :root:where(:not([data-theme="light"])) {
    color-scheme: dark;
    --page: #121212; --surface: #191919; --surface-2: #222222; --line: #353535;
    --text: #efefef; --muted: #a3a3a3; --bar: #338ced; --bar-track: #2e2e2e;
    --fino-tint: #16222f; --first: #cce3fd; --first-bg: #0e3d7e;
    --bad: #ff8a80; --warn: #f2c14e; --link: #84b9f3;
  }
}
:root[data-theme="dark"] {
  color-scheme: dark;
  --page: #121212; --surface: #191919; --surface-2: #222222; --line: #353535;
  --text: #efefef; --muted: #a3a3a3; --bar: #338ced; --bar-track: #2e2e2e;
  --fino-tint: #16222f; --first: #cce3fd; --first-bg: #0e3d7e;
  --bad: #ff8a80; --warn: #f2c14e; --link: #84b9f3;
}
* { box-sizing: border-box; }
body { margin: 0; background: var(--page); color: var(--text);
  font: 15px/1.45 system-ui, -apple-system, "Segoe UI", Roboto, sans-serif; }
main { max-width: 1500px; margin: 0 auto; padding: 24px 20px 64px; }
header { display: flex; flex-wrap: wrap; gap: 12px 24px; align-items: flex-start; justify-content: space-between; }
h1 { font-size: 26px; line-height: 1.2; margin: 0 0 6px; }
h2 { font-size: 18px; margin: 40px 0 10px; }
p { margin: 6px 0; max-width: 78ch; }
a { color: var(--link); }
.muted, small { color: var(--muted); }
small { font-size: 12px; }
code { font: 12.5px/1.4 ui-monospace, SFMono-Regular, Menlo, Consolas, monospace; overflow-wrap: anywhere; }
button { font: inherit; color: var(--text); background: var(--surface); border: 1px solid var(--line);
  border-radius: 6px; padding: 6px 12px; cursor: pointer; min-height: 36px; }
button:hover { background: var(--surface-2); }
.banner { border: 1px solid var(--warn); border-left-width: 4px; border-radius: 6px; padding: 10px 14px;
  margin: 16px 0; background: var(--surface); }
.banner.bad { border-color: var(--bad); }
.tiles { display: grid; grid-template-columns: repeat(auto-fit, minmax(150px, 1fr)); gap: 12px; margin: 20px 0 8px; }
.tile { background: var(--surface); border: 1px solid var(--line); border-radius: 8px; padding: 12px 14px; }
.tile b { display: block; font-size: 24px; line-height: 1.2; font-variant-numeric: tabular-nums; }
.scroll { overflow-x: auto; background: var(--surface); border: 1px solid var(--line); border-radius: 8px; }
table { border-collapse: collapse; width: 100%; font-variant-numeric: tabular-nums; }
th, td { padding: 8px 10px; text-align: right; vertical-align: top; border-bottom: 1px solid var(--line); }
td { min-width: 104px; max-width: 132px; }
th:first-child, td:first-child { text-align: left; min-width: 180px; max-width: 220px;
  position: sticky; left: 0; background: var(--surface); z-index: 1; }
th small { font-weight: 400; }
thead th { font-size: 13px; vertical-align: bottom; background: var(--surface); }
thead th small { display: block; }
thead th span { white-space: nowrap; }
tr.group th { text-align: left; background: var(--surface-2); font-size: 13px; padding-top: 12px; }
tr.group th div { position: sticky; left: 10px; display: inline-block; }
tr.group th span { font-weight: 400; color: var(--muted); margin-left: 8px; }
td.fino, th.fino { background: var(--fino-tint); }
td.ref-first, th.ref-first { border-left: 2px solid var(--line); }
td .value { font-weight: 600; font-size: 14px; white-space: nowrap; }
td .place, td .more { display: block; font-size: 12px; color: var(--muted); }
td.first .place { color: var(--first); font-weight: 700; }
td.first .place span { background: var(--first-bg); border-radius: 4px; padding: 0 6px; }
td.problem .value { color: var(--bad); }
td.known .value { color: var(--warn); }
td.quiet .value { color: var(--muted); font-weight: 400; }
td.unranked .value { color: var(--muted); }
td.unranked.fino .value { color: var(--bad); }
td.unranked .bar { visibility: hidden; }
td .more.alert { color: var(--warn); }
.bar { display: block; height: 4px; border-radius: 2px; background: var(--bar-track); margin: 5px 0 3px auto; width: 100%; }
.bar i { display: block; height: 100%; border-radius: 2px; background: var(--bar); }
.noise { display: inline-block; font-size: 12px; color: var(--warn); border: 1px solid currentColor; border-radius: 4px;
  padding: 0 5px; margin-top: 3px; }
details { background: var(--surface); border: 1px solid var(--line); border-radius: 8px; padding: 10px 14px; margin: 10px 0; }
details summary { cursor: pointer; font-weight: 600; }
details .scroll { border: 0; margin-top: 8px; }
table.plain th, table.plain td { text-align: left; font-size: 13px; min-width: 0; max-width: none; position: static; }
table.plain td.num, table.plain th.num { text-align: right; white-space: nowrap; }
ul { padding-left: 20px; margin: 6px 0; }
li { margin: 3px 0; max-width: 90ch; }
@media (max-width: 600px) {
  main { padding: 16px 12px 48px; }
  h1 { font-size: 22px; }
  tr.group th span { display: none; }
  th, td { padding: 7px 9px; }
  th:first-child, td:first-child { min-width: 128px; max-width: 140px; font-size: 13px; }
  table.plain th:first-child, table.plain td:first-child { min-width: 0; max-width: none; }
}
"""

SCRIPT = """
(function () {
  var root = document.documentElement, button = document.getElementById("theme");
  function current() {
    return root.dataset.theme || (matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light");
  }
  function label() { button.textContent = current() === "dark" ? "Light theme" : "Dark theme"; }
  button.addEventListener("click", function () { root.dataset.theme = current() === "dark" ? "light" : "dark"; label(); });
  label();
})();
"""


def cell_html(row: dict, runtime: dict, names: dict[str, str], first_reference: bool, limit: float = 0.01) -> str:
    cell = row["cells"].get(runtime["id"], {"status": "unsupported", "reason": "not measured"})
    classes = []
    if runtime["role"] == "fino":
        classes.append("fino")
    if first_reference:
        classes.append("ref-first")
    status = cell["status"]
    if status == "ok":
        place = standing(row, runtime["id"], names)
        if runtime["id"] in row["leaders"]:
            classes.append("first")
            place = f"<span>{first_word(row)}</span>"
        else:
            place = escape(place)
        spread = ""
        if cell["n"] >= 2:
            kind = "interquartile range" if cell["n"] >= 4 else "range"
            spread = f"{kind} {interval(cell['low'], cell['high'], row['unit'])}, {cell['n']} samples"
        else:
            spread = "single sample: no spread"
        more = []
        if "p50_seconds" in cell:
            more.append(f"p50 {quantity(cell['p50_seconds'], 's')}")
            more.append(f"p99 {quantity(cell['p99_seconds'], 's')}")
        if "programs_compared" in cell:
            more.append(f"all {cell['programs_compared']} compared programs")
        if cell["n"] >= 2:
            more.append(interval(cell["low"], cell["high"], row["unit"]))
        if cell.get("within_noise_of_first"):
            more.append("within noise of 1st")
        alerts = cell_alerts(cell)
        if "socket_error_rate" in cell:
            (alerts if cell["socket_errors"] else more).append(error_share(cell))
        share = 100.0
        if "vs_first" in cell:
            share = max(2.0, min(100.0, 100.0 / cell["vs_first"]))
        bar = f'<span class="bar" aria-hidden="true"><i style="width:{share:.1f}%"></i></span>'
        extra = "".join(f'<span class="more">{escape(text)}</span>' for text in more)
        extra += "".join(f'<span class="more alert">{escape(text)}</span>' for text in alerts)
        body = (f'<span class="value">{escape(quantity(cell["median"], row["unit"]))}</span>{bar}'
                f'<span class="place">{place}</span>{extra}')
        title = f"{names[runtime['id']]}: median {quantity(cell['median'], row['unit'])}; {spread}"
    elif status == "unranked":
        # A number that is shown but not compared: no place, no bar, never first.
        classes.append("unranked")
        notes = ["not ranked: " + (error_share(cell) + f", above the {limit:.0%} limit" if "socket_error_rate" in cell
                                   else cell["reason"])]
        notes.extend(cell_alerts(cell))
        body = (f'<span class="value">{escape(quantity(cell["median"], row["unit"]))}</span>'
                f'<span class="bar" aria-hidden="true"></span>'
                + "".join(f'<span class="more alert">{escape(text)}</span>' for text in notes))
        title = f"{names[runtime['id']]}: median {quantity(cell['median'], row['unit'])}, not ranked: {cell['reason']}"
    elif status == "unsupported":
        classes.append("quiet")
        body = '<span class="value">n/a</span>'
        title = f"{names[runtime['id']]}: {cell.get('reason', '')}"
    else:
        known = "expected" in cell
        classes.append("quiet" if status == "skipped" else "known" if known else "problem")
        if status == "skipped":
            note, mark = cell.get("reason", ""), ""
        else:
            note, mark = "not ranked; " + ("known, see below" if known else "unexpected, see below"), "✕ "
        if cell.get("programs_missed"):
            note = f"{cell['programs_missed']} of {cell['programs_compared']} programs not completed; {note}"
        body = f'<span class="value">{mark}{status}</span><span class="more">{escape(note)}</span>'
        title = f"{names[runtime['id']]}: {cell.get('reason', '')}"
    class_attribute = f' class="{" ".join(classes)}"' if classes else ""
    return f'<td{class_attribute} title="{escape(title, quote=True)}">{body}</td>'


def main_table(results: dict, runtimes: list[dict], names: dict[str, str]) -> str:
    first_reference = next((runtime["id"] for runtime in runtimes if runtime["role"] == "reference"), None)
    head = ['<th scope="col">Row</th>']
    for runtime in runtimes:
        classes = [name for name, on in (("fino", runtime["role"] == "fino"),
                                         ("ref-first", runtime["id"] == first_reference)) if on]
        version = runtime.get("reported_version", "") if runtime["role"] == "fino" else runtime["version"]
        role = "<small>reference</small>" if runtime["role"] == "reference" else ""
        if runtime.get("baseline"):
            role = "<small>not under test</small>"
        class_attribute = f' class="{" ".join(classes)}"' if classes else ""
        head.append(f'<th scope="col"{class_attribute}><span>{escape(names[runtime["id"]])}</span>'
                    f'<small>{escape(version)}</small>{role}</th>')
    body = []
    for group in results["groups"]:
        rows = [row for row in results["rows"] if row["group"] == group["id"]]
        if not rows:
            continue
        body.append(f'<tr class="group"><th colspan="{len(runtimes) + 1}" scope="colgroup"><div>{escape(group["title"])}'
                    f'<span>{escape(group["about"])}</span></div></th></tr>')
        for row in rows:
            direction = "lower is better" if row["better"] == "lower" else "higher is better"
            noise = ""
            if row["within_noise"]:
                noise = '<br><span class="noise" title="The leader\'s spread overlaps another contender\'s">within noise</span>'
            cells = "".join(cell_html(row, runtime, names, runtime["id"] == first_reference,
                                      results["http_error_limit"]) for runtime in runtimes)
            body.append(f'<tr><th scope="row">{escape(row["title"])}<br><small>{escape(row["detail"])}'
                        f'{"; " if row["detail"] else ""}{direction}</small>{noise}</th>{cells}</tr>')
    return (f'<div class="scroll"><table><thead><tr>{"".join(head)}</tr></thead>'
            f'<tbody>{"".join(body)}</tbody></table></div>')


def failure_list(results: dict, runtimes: list[dict], names: dict[str, str]) -> str:
    lines = []
    for row in results["rows"]:
        for runtime in runtimes:
            cell = row["cells"].get(runtime["id"], {})
            if cell.get("status") not in ("failed", "timeout", "unranked"):
                continue
            reason = escape(cell.get("reason", "")[:400])
            if "expected" in cell:
                reason += f'<br><small>Known: {escape(cell["expected"])}</small>'
            elif "expected_differs" in cell:
                reason += ('<br><small>Not the failure the manifest lists for this cell, which is:'
                           f' {escape(cell["expected_differs"])}</small>')
            lines.append(f'<tr><td>{escape(row["title"])}</td><td>{escape(names[runtime["id"]])}</td>'
                         f'<td>{escape(outcome(cell))}</td><td>{reason}</td></tr>')
    if not lines:
        return ""
    return ('<h2>Failures, timeouts and unranked cells</h2><p class="muted">A cell without a result is a failure or'
            ' a timeout, never a silent gap, and it is never ranked. A failure is known when <code>manifest.json</code>'
            ' lists it for a pinned runtime, or for the Fino column named as the baseline, and what happened matches'
            ' the listed outcome and message. A Fino build under test has no known failures. Any other failure or'
            ' timeout makes the command exit non-zero, and so does a listed failure that did not happen.</p>'
            '<div class="scroll"><table class="plain"><thead><tr>'
            '<th scope="col">Row</th><th scope="col">Runtime</th><th scope="col">Outcome</th>'
            '<th scope="col">What happened</th>'
            f'</tr></thead><tbody>{"".join(lines)}</tbody></table></div>')


def tiles(results: dict, runtimes: list[dict], names: dict[str, str]) -> str:
    out = []
    for runtime in runtimes:
        if runtime["role"] != "fino":
            continue
        measured = first = near = noise = 0
        worst = None
        for row in results["rows"]:
            cell = row["cells"].get(runtime["id"], {})
            if cell.get("status") != "ok" or "vs_first" not in cell:
                continue
            measured += 1
            if runtime["id"] in row["leaders"]:
                first += 1
            elif cell.get("within_5pct"):
                near += 1
            elif cell.get("within_noise_of_first"):
                noise += 1
            if worst is None or cell["vs_first"] > worst[0]:
                worst = (cell["vs_first"], row["title"])
        not_ok = sum(1 for row in results["rows"]
                     if row["cells"].get(runtime["id"], {}).get("status") in ("failed", "timeout", "unranked"))
        label = escape(names[runtime["id"]])
        out.append(f'<div class="tile"><small>{label}: first place</small><b>{first} of {measured}</b>'
                   f'<small>rows with a result</small></div>')
        out.append(f'<div class="tile"><small>{label}: not first, but close</small><b>{near + noise}</b>'
                   f'<small>{near} within 5% of first, {noise} more within noise</small></div>')
        if worst is not None:
            out.append(f'<div class="tile"><small>{label}: furthest from first</small><b>{number(worst[0])}×</b>'
                       f'<small>{escape(worst[1])}</small></div>')
        out.append(f'<div class="tile"><small>{label}: no result</small><b>{not_ok}</b>'
                   f'<small>rows that failed, timed out or are not ranked</small></div>')
    return f'<div class="tiles">{"".join(out)}</div>' if out else ""


def distance_table(results: dict, runtimes: list[dict], names: dict[str, str]) -> str:
    finos = [runtime for runtime in runtimes if runtime["role"] == "fino"]
    if not finos:
        return ""
    head = '<th scope="col">Row</th><th scope="col">First</th>' + "".join(
        f'<th scope="col" class="num">{escape(names[runtime["id"]])}</th>' for runtime in finos)
    lines = []
    for row in results["rows"]:
        leader = row["leader"]
        first = "no result"
        if leader is not None:
            holders = ", ".join(names[rid] for rid in row["leaders"])
            first = f"{holders}, {quantity(row['cells'][leader]['median'], row['unit'])}"
        cells = []
        for runtime in finos:
            cell = row["cells"].get(runtime["id"], {"status": "unsupported"})
            if cell["status"] == "ok":
                text = standing(row, runtime["id"], names) or quantity(cell["median"], row["unit"])
                if cell.get("within_noise_of_first"):
                    text += " (within noise)"
            elif cell["status"] == "unsupported":
                text = "n/a"
            elif cell["status"] == "unranked":
                text = f"{quantity(cell['median'], row['unit'])}, not ranked"
            else:
                text = outcome(cell) + (", not ranked" if cell["status"] in ("failed", "timeout") else "")
            cells.append(f'<td class="num">{escape(text)}</td>')
        lines.append(f'<tr><td>{escape(row["title"])}</td><td>{escape(first)}</td>{"".join(cells)}</tr>')
    return (f'<h2>Fino\'s distance from first</h2><div class="scroll"><table class="plain"><thead><tr>{head}</tr></thead>'
            f'<tbody>{"".join(lines)}</tbody></table></div>')


def luau_bench(results: dict, names: dict[str, str]) -> str:
    suite = results.get("luau_bench")
    if not suite:
        return ""
    ids = [runtime_id for runtime_id in suite["runtimes"] if runtime_id in names]
    left_out = {entry["program"] for entry in suite["not_compared"]}
    compared = suite["programs_compared"]
    out = ['<h2>Luau benchmark suite</h2>',
           f'<p>{suite["programs_found"]} programs from <code>bench/tests</code>, <code>bench/micro_tests</code> and'
           f' <code>bench/gc</code> of luau-lang/luau at tag {escape(suite["tag"])} were tried;'
           f' {suite["programs_standalone"]} run standalone'
           + (' under the stock <code>luau</code> CLI' if suite["reference"] else '')
           + f'. {compared} of them are compared: their {suite["benchmarks_in_mean"]} benchmarks enter the geometric'
           ' mean, and a runtime that fails or times out on any of them has no mean and is not ranked.'
           + (f' {len(left_out)} more are run and reported but left out of the mean for every runtime, because a'
              ' pinned runtime cannot run them; they are listed below.' if left_out else '')
           + f' {suite["held_back_files"]} upstream bench files are held back; they were never written to disk or'
           ' read.</p>']
    if left_out:
        removed = []
        for entry in suite["not_compared"]:
            for cause in entry["causes"]:
                removed.append(f'<tr><td><code>{escape(entry["program"])}</code></td>'
                               f'<td>{escape(names.get(cause["runtime"], cause["runtime"]))}</td>'
                               f'<td>{escape(cause["known"])}<br><small>{escape(cause["reason"][:240])}</small></td></tr>')
        out.append('<p class="muted">Left out of the mean. Only a failure of a pinned runtime that'
                   ' <code>manifest.json</code> lists, and that happened in this run with the listed message, takes a'
                   ' program out. A timeout never does, and neither does anything a Fino build does.</p>'
                   '<div class="scroll"><table class="plain"><thead><tr><th scope="col">Program</th>'
                   '<th scope="col">Runtime that cannot run it</th><th scope="col">Why</th></tr></thead>'
                   f'<tbody>{"".join(removed)}</tbody></table></div>')
    rows = []
    for runtime_id in ids:
        failed = suite["failed"].get(runtime_id, {})
        known = sum(1 for failure in failed.values() if "expected" in failure)
        timeouts = sum(1 for failure in failed.values() if failure["status"] == "timeout")
        missed = sum(1 for program in failed if program not in left_out)
        rows.append(f'<tr><td>{escape(names[runtime_id])}</td><td class="num">{suite["programs_standalone"] - len(failed)}</td>'
                    f'<td class="num">{len(failed)}</td><td class="num">{missed}</td><td class="num">{timeouts}</td>'
                    f'<td class="num">{known}</td></tr>')
    out.append('<div class="scroll"><table class="plain"><thead><tr><th scope="col">Runtime</th>'
               '<th scope="col" class="num">Programs completed</th><th scope="col" class="num">Not completed</th>'
               '<th scope="col" class="num">of which compared</th>'
               '<th scope="col" class="num">of which timeouts</th><th scope="col" class="num">of which known</th>'
               f'</tr></thead><tbody>{"".join(rows)}</tbody></table></div>')
    head = '<th scope="col">Program</th><th scope="col">Benchmark</th>' + "".join(
        f'<th scope="col" class="num">{escape(names[runtime_id])}</th>' for runtime_id in ids)
    lines = []
    for entry in suite["results"]:
        cells = []
        best = min((cell["median"] for cell in entry["cells"].values()), default=None)
        for runtime_id in ids:
            cell = entry["cells"].get(runtime_id)
            if cell is None:
                failure = suite["failed"].get(runtime_id, {}).get(entry["program"], {})
                cells.append(f'<td class="num" title="{escape(failure.get("reason", ""), quote=True)}">'
                             f'{escape(failure.get("status", "n/a"))}</td>')
            else:
                text = quantity(cell["median"], "s")
                cells.append(f'<td class="num">{"<b>" + text + "</b>" if cell["median"] == best else text}</td>')
        aside = "" if entry["compared"] else " <small>not in the mean</small>"
        lines.append(f'<tr><td><code>{escape(entry["program"])}</code>{aside}</td><td>{escape(entry["name"])}</td>'
                     f'{"".join(cells)}</tr>')
    out.append(f'<details><summary>All {len(suite["results"])} benchmarks (median time; fastest in bold)</summary>'
               f'<div class="scroll"><table class="plain"><thead><tr>{head}</tr></thead><tbody>{"".join(lines)}'
               '</tbody></table></div></details>')
    failures = []
    for runtime_id in ids:
        for program, failure in sorted(suite["failed"].get(runtime_id, {}).items()):
            reason = escape(failure["reason"][:240])
            if "expected" in failure:
                reason += f'<br><small>Known: {escape(failure["expected"])}</small>'
            elif "expected_differs" in failure:
                reason += ('<br><small>Not the failure the manifest lists, which is:'
                           f' {escape(failure["expected_differs"])}</small>')
            where = "" if program not in left_out else " <small>not in the mean</small>"
            failures.append(f'<tr><td>{escape(names[runtime_id])}</td><td><code>{escape(program)}</code>{where}</td>'
                            f'<td>{escape(outcome(failure))}</td><td>{reason}</td></tr>')
    if failures:
        out.append(f'<details><summary>{len(failures)} programs a runtime did not complete</summary><div class="scroll">'
                   '<table class="plain"><thead><tr><th scope="col">Runtime</th><th scope="col">Program</th>'
                   f'<th scope="col">Outcome</th><th scope="col">What happened</th></tr></thead><tbody>{"".join(failures)}'
                   '</tbody></table></div></details>')
    if suite["not_standalone"]:
        items = "".join(f'<li><code>{escape(program)}</code>: {escape(reason[:200])}</li>'
                        for program, reason in sorted(suite["not_standalone"].items()))
        out.append(f'<details><summary>{len(suite["not_standalone"])} programs that do not run standalone</summary>'
                   f'<ul>{items}</ul></details>')
    return "".join(out)


def runtime_table(results: dict) -> str:
    lines = []
    for runtime in results["runtimes"]:
        source = runtime["source"]
        where = f'<code>{escape(source.get("url") or source.get("path") or "")}</code>'
        if source.get("sha256"):
            where += f'<br><small>SHA-256 <code>{escape(source["sha256"])}</code></small>'
        elif runtime.get("binary_sha256"):
            where += f'<br><small>SHA-256 <code>{escape(runtime["binary_sha256"])}</code></small>'
        state = "present" if runtime["status"] == "present" else f'unavailable: {escape(runtime.get("reason", ""))}'
        name = f"Fino ({runtime['label']})" if runtime["role"] == "fino" else runtime["name"]
        version = runtime.get("version", "")
        reported = runtime.get("reported_version", "")
        embedded = runtime.get("embeds", "")
        lines.append(f'<tr><td>{escape(name)}</td><td>{escape(runtime["role"])}</td><td>{escape(version)}</td>'
                     f'<td>{escape(reported)}{"<br><small>" + escape(embedded) + "</small>" if embedded else ""}</td>'
                     f'<td>{where}</td><td>{state}</td></tr>')
    return ('<h2>Runtimes</h2><div class="scroll"><table class="plain"><thead><tr><th scope="col">Runtime</th>'
            '<th scope="col">Role</th><th scope="col">Pinned</th><th scope="col">Binary reports</th>'
            f'<th scope="col">Source</th><th scope="col">State</th></tr></thead><tbody>{"".join(lines)}</tbody></table></div>')


def method(results: dict) -> str:
    machine = results["machine"]
    settings = results["settings"]
    techempower = results["references"]["techempower"]
    load = ", ".join(f"{value:.2f}" for value in machine["load_average_at_start"])
    load_end = ", ".join(f"{value:.2f}" for value in machine["load_average_at_end"])
    memory = f', {machine["memory_bytes"] / 2**30:.0f} GiB memory' if "memory_bytes" in machine else ""
    others = machine["others_cores_max"]
    cores = lambda count: f"{count:g} core" + ("" if count == 1 else "s")
    busy = (f'The 1-minute load average was sampled before and after every measurement ({machine["load_samples"]:,}'
            f' samples); its highest value was {machine["load_average_max"]:.2f}. ')
    if others is None:
        busy += ('What other processes used is not known: no cell was measured for 0.2 s or more, or this system has'
                 ' no /proc/stat.')
    else:
        busy += (f'For each cell, the CPU time of the whole machine during its measurements, less that of the measured'
                 f' processes, is what other processes used: at most {others:.2f} cores for any cell. A cell is marked'
                 f' as measured on a busy machine above {cores(machine["busy_share"] * machine["cores"])}'
                 f' ({machine["busy_share"]:.0%} of the machine); {machine["busy_cells"]} cells are.')
    items = [
        f'Machine: {escape(machine.get("cpu", "unknown CPU"))}, {machine["cores"]} cores{memory}, Linux'
        f' {escape(machine["kernel"])}. Load average at start {load}; at end {load_end}.',
        busy,
        f'Tools: {escape(machine.get("hyperfine", "hyperfine not found"))}; {escape(machine.get("wrk", "wrk not found"))}.',
        'Within a row the runtimes take turns: every repetition runs each runtime once before the next repetition'
        ' starts, and the starting runtime rotates.',
        'Each cell shows the median. The spread is the interquartile range, or the full range below four samples.'
        ' <b>1st</b> is the best median among Fino and the contenders; reference columns are compared with it but do'
        ' not lead. “Within 5%” means the median is at most 1.05 times worse than first. “Within noise” means the'
        ' spread overlaps the leader\'s.',
        'A runtime that fails or times out in any run of a row has no result on that row and is not ranked there;'
        ' the runs it did complete are discarded. On the Luau benchmark suite that holds for every compared program.',
        'A cell is a time only if the program\'s answer was checked: the hello text, the numeric results, every HTTP'
        ' response, the JSON round trip against the input, the bytes on disk, the entry and process counts.',
        f'HTTP follows the TechEmpower FrameworkBenchmarks plaintext and JSON serialization requirements'
        f' (<code>{escape(techempower["repository"])}</code> at <code>{escape(techempower["commit"][:12])}</code>):'
        ' fixed body, Content-Type, Server and Date headers, Content-Length or Transfer-Encoding, and a JSON object'
        ' built per request. The load is wrk without pipelining, from the same machine. Every cell shows its'
        ' socket errors (failed connects, reads and writes, and timeouts) as a share of the requests of all its runs'
        f' together. A cell in which that share exceeds {results["http_error_limit"]:.0%} keeps its number, greyed,'
        ' and is not ranked; one run alone never decides.',
        f'Run counts (launches × runs): single-program rows {settings["reps"]}; start'
        f' {settings["start_rounds"]}×{settings["start_runs"]}; HTTP {settings["http_runs"]}×{settings["http_seconds"]} s;'
        f' tasks {settings["task_reps"]}, with a {settings["task_timeout"]:g} s limit; Luau suite'
        f' {settings["bench_launches"]}×{settings["bench_inner_runs"]}.',
    ]
    yields = results.get("task_yields") or {}
    if yields:
        names = {runtime["id"]: column_title(runtime) for runtime in results["runtimes"]}
        parts = []
        for runtime_id, choice in yields.items():
            caveat = f' ({escape(choice["note"])})' if choice["note"] else ""
            parts.append(f'{escape(names.get(runtime_id, runtime_id))} <code>{escape(choice["code"])}</code>{caveat}')
        items.append(f'In the tasks rows every task yields to the scheduler twice. Each runtime uses'
                     f' {escape(results["task_yield_rule"])}. Two probes decide which yields qualify, the same for'
                     ' every runtime: three traced tasks must take turns at each yield, and a 5 ms timer set before'
                     ' a task yields in a loop for 0.2 s must fire during the loop. <code>yield_candidates.py</code>'
                     ' measures every candidate, and the scoreboard repeats both probes for the chosen yield before'
                     ' it times a row. ' + "; ".join(parts) + '.')
    for name, strictness in (results.get("json_strictness") or {}).items():
        names = {runtime["id"]: column_title(runtime) for runtime in results["runtimes"]}
        accepts = ", ".join(escape(names.get(rid, rid)) for rid in strictness["accepts"]) or "none"
        rejects = "; ".join(f'{escape(names.get(rid, rid))} ({escape(reason.split(" stack traceback")[0][:160])})'
                            for rid, reason in strictness["rejects"].items()) or "none"
        items.append(f'<code>{escape(name)}</code> as published has {strictness["integers"]} integers above 2^53 − 1,'
                     ' which a double cannot hold exactly. The rows measure a copy in which those integers are cut'
                     f' to their first 15 digits, the same file for every runtime (SHA-256'
                     f' <code>{escape(strictness["measured_sha256"])}</code>). Strictness, not ranked: the published'
                     f' file is accepted by {accepts}; it is rejected by {rejects}.')
    baselines = [runtime for runtime in results["runtimes"] if runtime.get("baseline")]
    if baselines:
        items.append(f'{escape(column_title(baselines[0]))} was named as the baseline with <code>--baseline</code>: a'
                     ' reference build that is not under test. It alone among the Fino columns can have a known'
                     ' failure.')
    items.extend(escape(note) for note in results["notes"])
    return f'<h2>Method</h2><ul>{"".join(f"<li>{item}</li>" for item in items)}</ul>'


def render(results: dict) -> str:
    runtimes = ordered_runtimes(results)
    names = {runtime["id"]: column_title(runtime) for runtime in runtimes}
    banners = []
    if results["mode"] == "quick":
        banners.append('<div class="banner"><b>Smoke test.</b> This page comes from <code>--quick</code>: one short run per'
                       ' cell. It shows that every program works; the numbers are not measurements to quote.</div>')
    machine = results["machine"]
    if machine["busy"]:
        cores = lambda count: f"{count:g} core" + ("" if count == 1 else "s")
        parts = []
        if machine["busy_cells"]:
            cells = "1 cell was" if machine["busy_cells"] == 1 else f'{machine["busy_cells"]} cells were'
            parts.append(f'{cells} measured while other processes used more than'
                         f' {cores(machine["busy_share"] * machine["cores"])}, up to'
                         f' {machine["others_cores_max"]:.1f}; those cells are marked')
        if machine["load_average_max"] > machine["cores"]:
            parts.append(f'the 1-minute load average reached {machine["load_average_max"]:.2f} on'
                         f' {machine["cores"]} cores')
        banners.append(f'<div class="banner"><b>Busy machine.</b> During this run {" and ".join(parts)}.'
                       ' Treat the numbers as noisy.</div>')
    if results["unexpected_failures"]:
        items = "".join(f"<li>{escape(text[:400])}</li>" for text in results["unexpected_failures"])
        count = len(results["unexpected_failures"])
        what = "problem" if count == 1 else "problems"
        banners.append(f'<div class="banner bad"><b>{count} {what}.</b> The command exited non-zero: a failure or a'
                       ' timeout that <code>manifest.json</code> does not list for that runtime, a Fino cell that is'
                       f' not ranked, or a listed failure that did not happen.<ul>{items}</ul></div>')
    absent = [runtime for runtime in results["runtimes"] if runtime["status"] != "present"]
    if absent:
        items = "".join(f'<li>{escape(runtime["name"])} {escape(runtime.get("version", ""))}:'
                        f' {escape(runtime.get("reason", ""))}</li>' for runtime in absent)
        banners.append(f'<div class="banner"><b>Not in this run.</b><ul>{items}</ul></div>')
    return f"""<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Luau runtime scoreboard</title>
<style>{STYLE}</style>
</head>
<body>
<main>
<header>
<div>
<h1>Luau runtime scoreboard</h1>
<p class="muted">Fino against the other standalone Luau runtimes, with Bun, Node.js, LuaJIT and the stock
<code>luau</code> CLI as reference columns. Generated {escape(results["generated_at"][:16].replace("T", " "))} UTC in
{results["duration_seconds"] // 60} min {results["duration_seconds"] % 60} s.</p>
</div>
<button id="theme" type="button">Dark theme</button>
</header>
{"".join(banners)}
{tiles(results, runtimes, names)}
<h2>Scoreboard</h2>
<p class="muted">Median per cell; the bar is the cell's share of the leader's result. Hover a cell for its spread.</p>
{main_table(results, runtimes, names)}
{failure_list(results, runtimes, names)}
{distance_table(results, runtimes, names)}
{luau_bench(results, names)}
{runtime_table(results)}
{method(results)}
</main>
<script>{SCRIPT}</script>
</body>
</html>
"""
