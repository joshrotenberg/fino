--!strict
-- The records the harness passes around and writes to results.json (schema 4).

export type Role = "fino" | "contender" | "reference"

-- A failure the manifest lists as known, for one row (or suite program) and runtime.
export type Expectation = {row: string, runtime: string, status: string, match: string?, reason: string}

export type Asset = {url: string, sha256: string, archive: string, binary: string, build: {string}?}

export type RuntimeSpec = {
    name: string,
    version: string,
    role: Role,
    family: string,
    homepage: string?,
    asset: Asset?,
    unavailable: string?,
    same_binary_as: string?,
    command: {string},
    version_command: {string}?,
    version_contains: string?,
    programs: {string}?,
    env: {[string]: string}?,
    aliases: {[string]: string}?,
}

export type DataSpec = {url: string, sha256: string, safe_integers: {cut: number, sha256: string}?}

export type HeldBackRule = {prefix: string, threshold: number}

export type Manifest = {
    runtimes: {[string]: RuntimeSpec},
    data: {[string]: DataSpec},
    references: {[string]: any},
    held_back: HeldBackRule,
    expected_failures: {Expectation}?,
}

-- One column as results.json describes it, present or not.
export type RuntimeInfo = {
    id: string,
    name: string,
    label: string?,
    version: string?,
    role: Role,
    family: string,
    homepage: string?,
    source: {path: string?, url: string?, sha256: string?},
    status: string?,
    reason: string?,
    reported_version: string?,
    binary_bytes: number?,
    binary_sha256: string?,
    baseline: boolean?,
    aliases: {[string]: string}?,
    embeds: string?,
}

-- A column that can be measured.
export type Runtime = {
    id: string,
    name: string,
    version: string,
    role: Role,
    family: string, -- "luau", "js" or "lua"
    binary: string,
    command: {string},
    programs: {string}, -- file stems looked up under programs/<row>/, in order
    env: {[string]: string},
    info: RuntimeInfo,
    baseline: boolean, -- the column `--baseline` names: a reference build, not the one under test
}

export type CellLoad = {load_average_max: number, others_cores: number?, busy: boolean}

export type Cell = {
    status: string, -- "ok", "unranked", "failed", "timeout", "skipped" or "unsupported"
    reason: string?,
    n: number?,
    median: number?,
    low: number?,
    high: number?,
    min: number?,
    max: number?,
    samples: {number}?,
    note: string?,
    load: CellLoad?,
    -- the place in the row
    vs_first: number?,
    within_5pct: boolean?,
    within_noise_of_first: boolean?,
    -- the manifest's word on a failure
    expected: string?,
    expected_differs: string?,
    stale_expectation: string?,
    -- HTTP
    p50_seconds: number?,
    p99_seconds: number?,
    server_rss_bytes: number?,
    socket_errors: number?,
    responses: number?,
    socket_error_rate: number?,
    -- the Luau benchmark suite
    programs_compared: number?,
    programs_missed: number?,
    programs_passed: number?,
    programs_failed: number?,
    missed: {string}?,
}

export type Row = {
    id: string,
    group: string,
    title: string,
    unit: string,
    better: string, -- "lower" or "higher"
    detail: string,
    cells: {[string]: Cell},
    leader: string?,
    leaders: {string},
    leader_overall: string?,
    within_noise: boolean?,
}

export type SuiteFailure = {status: string, reason: string, expected: string?, expected_differs: string?}

-- A set of samples: its median, and how far apart they are.
export type Spread = {n: number, median: number, min: number, max: number, low: number, high: number}

export type SuiteBenchmark = {program: string, name: string, compared: boolean, cells: {[string]: Spread}}

export type SuiteCause = {runtime: string, known: string, reason: string}

export type Suite = {
    tag: string,
    source: string,
    directories: {string},
    held_back_files: number,
    programs_found: number,
    programs_standalone: number,
    programs_compared: number,
    not_compared: {{program: string, causes: {SuiteCause}}},
    benchmarks: number,
    benchmarks_in_mean: number,
    launches: number,
    inner_runs: number,
    reference: string?,
    runtimes: {string},
    not_standalone: {[string]: string},
    failed: {[string]: {[string]: SuiteFailure}},
    results: {SuiteBenchmark},
}

export type YieldChoice = {name: string, code: string, note: string, zero_delay: boolean?, lone_yield_seconds: number?}

export type Strictness = {integers: number, measured_sha256: string, accepts: {string}, rejects: {[string]: string}}

export type Settings = {
    quick: boolean,
    reps: number, -- launches per (row, runtime) for single-program rows
    start_rounds: number, -- hyperfine is run this many times per runtime, interleaved
    start_runs: number, -- --runs per round
    start_warmup: number,
    rss_runs: number,
    http_seconds: number,
    http_warmup_seconds: number,
    http_runs: number,
    http_connections: {number},
    http_threads: number,
    task_reps: number,
    task_timeout: number,
    timeout: number,
    bench_launches: number, -- launches of each upstream program per runtime
    bench_inner_runs: number, -- calls of the benchmark body per launch
    bench_timeout: number,
    json_iterations: number,
}

export type Machine = {
    kernel: string,
    system: string?,
    architecture: string?,
    cores: number,
    cpu: string?,
    memory_bytes: number?,
    fino: string?, -- the version that ran the harness
    hyperfine: string?,
    wrk: string?,
    load_average_at_start: {number},
    load_average_at_end: {number},
    load_average_max: number,
    load_samples: number,
    others_cores_max: number?,
    busy_cells: number,
    busy_share: number,
    busy: boolean,
}

export type ProblemCell = {row: string, runtime: string, status: string, problem: string}

export type Results = {
    schema: number,
    generated_at: string,
    duration_seconds: number,
    mode: string,
    settings: Settings,
    groups_run: {string},
    machine: Machine,
    runtimes: {RuntimeInfo},
    groups: {{id: string, title: string, about: string}},
    rows: {Row},
    luau_bench: Suite?,
    references: {[string]: any},
    held_back_rule: HeldBackRule,
    notes: {string},
    task_yields: {[string]: YieldChoice},
    task_yield_rule: string,
    json_strictness: {[string]: Strictness},
    http_error_limit: number,
    unexpected_failures: {string},
    problem_cells: {ProblemCell},
}

return {}
