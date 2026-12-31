//! Feed the data parsers mutated documents and generated values.
//!
//! The default run is short and repeats exactly. For a long run with a new
//! seed, set the time for each test, and give the suites that
//! `scripts/parser-suites.luau` fetched as more documents to start from:
//!
//! ```sh
//! FINO_FUZZ_SECONDS=600 FINO_PARSER_SUITES=$PWD/target/parser-suites \
//!     cargo test --release --locked -p fino --test parser_fuzz -- --nocapture
//! ```
//!
//! A failure prints the document and the seed, which `FINO_FUZZ_SEED` takes. A
//! crash of the whole process cannot print, so a long run also keeps the
//! document it is working on in the file that it names at the start.
use std::{
    fs,
    io::{self, Write as _},
    panic::{self, AssertUnwindSafe},
    path::{Path, PathBuf},
    process,
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use fino::mlua::{Function, Lua, LuaString, Table, Value};

/// The documents that a default run tries in each test.
const DOCUMENTS: usize = 2_000;
const MAX_DOCUMENT: usize = 64 * 1024;
/// A document of `MAX_DOCUMENT` bytes takes milliseconds, also in a debug
/// build on a busy machine.
const TIME_LIMIT: Duration = Duration::from_secs(10);

/// SplitMix64.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        mixed ^ (mixed >> 31)
    }

    fn below(&mut self, limit: usize) -> usize {
        (self.next() % limit.max(1) as u64) as usize
    }

    fn one_in(&mut self, chances: usize) -> bool {
        self.below(chances) == 0
    }

    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len())]
    }
}

/// The document in hand and when it started.
type Current = Arc<Mutex<Option<(Instant, Vec<u8>)>>>;

/// Runs one test's documents, and stops the process when one takes too long.
struct Run {
    name: &'static str,
    seed: u64,
    until: Option<Instant>,
    keep: Option<PathBuf>,
    current: Current,
    documents: usize,
    decoded: usize,
}

impl Run {
    fn new(name: &'static str) -> (Self, Random) {
        let number = |name| {
            let text = std::env::var(name).ok()?;
            Some(
                text.parse::<u64>()
                    .unwrap_or_else(|_| panic!("{name} must be a number")),
            )
        };
        let seconds = number("FINO_FUZZ_SECONDS");
        let seed = number("FINO_FUZZ_SEED").unwrap_or_else(|| match seconds {
            Some(_) => SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos() as u64,
            None => 1,
        });
        let keep = seconds.map(|_| {
            let file = format!("fino-fuzz-{name}-{}", process::id());
            std::env::temp_dir().join(file)
        });
        println!("{name}: seed {seed}, current document in {keep:?}");
        let run = Self {
            name,
            seed,
            until: seconds.map(|seconds| Instant::now() + Duration::from_secs(seconds)),
            keep,
            current: Arc::default(),
            documents: 0,
            decoded: 0,
        };
        let current = Arc::clone(&run.current);
        thread::spawn(move || {
            loop {
                thread::sleep(TIME_LIMIT / 20);
                let current = current.lock().unwrap();
                if let Some((start, document)) = &*current
                    && start.elapsed() > TIME_LIMIT
                {
                    // The test harness captures `eprintln!`, and an abort
                    // discards what it captured.
                    let _ = writeln!(
                        io::stderr(),
                        "{name}: seed {seed}: over {TIME_LIMIT:?} on {}",
                        document.escape_ascii()
                    );
                    process::abort();
                }
            }
        });
        (run, Random(seed))
    }

    fn more(&self) -> bool {
        match self.until {
            Some(until) => Instant::now() < until,
            None => self.documents < DOCUMENTS,
        }
    }

    /// Check one document. The check returns whether the document decoded.
    fn document(&mut self, document: &[u8], check: impl FnOnce() -> Result<bool, String>) {
        self.documents += 1;
        if let Some(keep) = &self.keep {
            fs::write(keep, document).unwrap();
        }
        *self.current.lock().unwrap() = Some((Instant::now(), document.to_vec()));
        let outcome = panic::catch_unwind(AssertUnwindSafe(check))
            .unwrap_or_else(|_| Err("panicked, with the message above".into()));
        *self.current.lock().unwrap() = None;
        match outcome {
            Ok(decoded) => self.decoded += usize::from(decoded),
            Err(why) => panic!(
                "{}: seed {}: {why}\ndocument: {}",
                self.name,
                self.seed,
                document.escape_ascii()
            ),
        }
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        println!(
            "{}: {} documents, {} decoded",
            self.name, self.documents, self.decoded
        );
        if let Some(keep) = &self.keep
            && !thread::panicking()
        {
            let _ = fs::remove_file(keep);
        }
    }
}

struct Module {
    lua: Lua,
    exports: Table,
}

impl Module {
    fn load(lua: &Lua, name: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let entry = dir.path().join("module.luau");
        fs::write(&entry, format!("return require('@fino/{name}')")).unwrap();
        Self {
            lua: lua.clone(),
            exports: fino::load_module(lua, &entry).unwrap(),
        }
    }

    fn decode(&self, source: &[u8]) -> Result<Value, String> {
        let decode: Function = self.exports.raw_get("decode").unwrap();
        decode
            .call(self.lua.create_string(source).unwrap())
            .map_err(|error| error.to_string())
    }

    fn encode(&self, value: &Value) -> Result<Vec<u8>, String> {
        let encode: Function = self.exports.raw_get("encode").unwrap();
        encode
            .call::<LuaString>(value)
            .map(|text| text.as_bytes().to_vec())
            .map_err(|error| error.to_string())
    }
}

/// How to tell whether two values hold the same data.
struct Same<'a> {
    /// What stands for null in each module.
    nulls: &'a [Value],
    /// Whether a zero has to keep its sign.
    sign: bool,
    /// Whether an empty table is an array, where a module tells the two apart.
    array: Option<&'a dyn Fn(&Table) -> bool>,
}

impl Same<'_> {
    fn values(&self, left: &Value, right: &Value) -> bool {
        let null = |value| self.nulls.contains(value);
        match (left, right) {
            _ if null(left) || null(right) => null(left) && null(right),
            (Value::Number(left), Value::Number(right)) => {
                left.is_nan() && right.is_nan()
                    || left == right
                        && (!self.sign || left.is_sign_negative() == right.is_sign_negative())
            }
            (Value::Table(left), Value::Table(right)) => self.tables(left, right),
            _ => left == right,
        }
    }

    fn tables(&self, left: &Table, right: &Table) -> bool {
        // mlua gives 0 as an integer and -0 as a number, and has them equal.
        let field = |table: &Table, key: &Value| match table.raw_get(key).unwrap() {
            Value::Integer(_) => Value::Number(table.raw_get(key).unwrap()),
            value => value,
        };
        let count = |table: &Table| table.pairs::<Value, Value>().count();
        let fields = count(left);
        fields == count(right)
            && (fields > 0 || self.array.is_none_or(|array| array(left) == array(right)))
            && left.pairs::<Value, Value>().all(|pair| {
                let (key, _) = pair.unwrap();
                self.values(&field(left, &key), &field(right, &key))
            })
    }
}

/// Decode a document, encode the value and decode that. The value must not
/// change.
fn round_trip(module: &Module, document: &[u8], same: &Same) -> Result<bool, String> {
    let Ok(value) = module.decode(document) else {
        return Ok(false);
    };
    let text = module
        .encode(&value)
        .map_err(|error| format!("decoded, then failed to encode: {error}"))?;
    let again = module.decode(&text).map_err(|error| {
        let text = text.escape_ascii();
        format!("decoded, encoded as {text}, then failed to decode: {error}")
    })?;
    if same.values(&value, &again) {
        Ok(true)
    } else {
        Err(format!("changed when encoded as {}", text.escape_ascii()))
    }
}

/// The built-in documents, and the suite's when it is there.
fn corpus(built_in: &[&str], suite: &str, extension: &str) -> Vec<Vec<u8>> {
    fn visit(dir: &Path, extension: &str, found: &mut Vec<Vec<u8>>) {
        let mut entries = fs::read_dir(dir)
            .unwrap()
            .map(Result::unwrap)
            .collect::<Vec<_>>();
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            let kind = entry.file_type().unwrap();
            let path = entry.path();
            if kind.is_dir() {
                visit(&path, extension, found);
            } else if kind.is_file() && path.extension().is_some_and(|found| found == extension) {
                found.push(fs::read(path).unwrap());
            }
        }
    }
    let mut found = built_in
        .iter()
        .map(|text| text.as_bytes().to_vec())
        .collect::<Vec<_>>();
    if let Some(root) = std::env::var_os("FINO_PARSER_SUITES") {
        visit(&Path::new(&root).join(suite), extension, &mut found);
    }
    found.retain(|document| document.len() <= MAX_DOCUMENT);
    found
}

/// Change a document in one to eight places, most often in few.
fn mutate(random: &mut Random, corpus: &[Vec<u8>], tokens: &[&str]) -> Vec<u8> {
    let mut document = random.pick(corpus).clone();
    let most = 1 + random.below(8);
    for _ in 0..=random.below(most) {
        let at = random.below(document.len() + 1);
        let end = at + random.below((document.len() - at).min(32) + 1);
        match random.below(8) {
            0 => drop(document.drain(at..end)),
            1 => {
                let copy = document[at..end].to_vec();
                document.splice(at..at, copy);
            }
            2 => {
                let other = random.pick(corpus);
                let from = random.below(other.len() + 1);
                let to = from + random.below((other.len() - from).min(256) + 1);
                document.splice(at..end, other[from..to].iter().copied());
            }
            3 if at < document.len() => document[at] = random.next() as u8,
            4 if at < document.len() => document[at] ^= 1 << random.below(8),
            5 => document.truncate(at),
            6 if random.one_in(8) => {
                let token = random.pick(tokens).as_bytes();
                let times = 1 << random.below(12);
                document.splice(at..at, token.repeat(times));
            }
            _ => {
                let token = random.pick(tokens).as_bytes();
                document.splice(at..end, token.iter().copied());
            }
        }
    }
    document.truncate(MAX_DOCUMENT);
    document
}

const JSON: &[&str] = &[
    r#"{"name": "tea", "tags": ["a", null, true, false], "price": -12.50e-1}"#,
    r#"[[], {}, [{}], "", "\u00e9\ud83d\ude00\\\"\/\b\f\n\r\t", 0, -0, 1e2, 9007199254740991]"#,
    "\"h\u{e9} \u{96ea} \u{1f600}\"",
    r#"{"a": 1, "a": 2, "": {"": ""}}"#,
];
const JSON_TOKENS: &[&str] = &[
    "[",
    "]",
    "{",
    "}",
    ",",
    ":",
    "\"",
    "\\",
    "\\u",
    "\\ud800",
    "\\udc00",
    "\\u0000",
    "null",
    "true",
    "false",
    "-",
    "0",
    "1",
    "9",
    ".",
    "e",
    "E+",
    "1e308",
    "1e-400",
    "9007199254740992",
    "{\"a\":",
    " ",
    "\n",
    "\r",
    "\t",
    "\u{feff}",
    "\u{1f600}",
    "\u{7f}",
    "\0",
];
const TOML: &[&str] = &[
    "title = \"tea\"\n[owner]\nname = 'x'\ndob = 1979-05-27T07:32:00.5-08:00\n[a.\"b.c\"]\nx = 0xff\n",
    "[[jobs]]\nid = 1\nsteps = [1, 2.5, [\"a\"], {b = 1, c.d = true}]\n[[jobs]]\nid = 1_000\n",
    "s = \"\"\"\na \\\n  b\\u00e9\\U0001F600\\e\\x41\"\"\"\nl = '''\nraw \\ text'''\n# end",
    "t = 07:32:00\nd = 1979-05-27\nl = 1979-05-27 07:32\ni = -inf\nn = nan\nf = 6.626e-34\nz = -0.0\n",
];
const TOML_TOKENS: &[&str] = &[
    "[",
    "]",
    "[[",
    "]]",
    "{",
    "}",
    "=",
    ".",
    ",",
    "\"",
    "\"\"\"",
    "'",
    "'''",
    "\\",
    "\\u",
    "\\U",
    "\\x",
    "\\e",
    "#",
    "\n",
    "\r\n",
    "\r",
    "\t",
    " ",
    "a.",
    "a = 1\n",
    "[a]\n",
    "[[a]]\n",
    "true",
    "inf",
    "nan",
    "+",
    "-",
    "_",
    "0x",
    "0o7",
    "0b1",
    "1e9",
    "1979-05-27",
    "T07:32:00",
    "Z",
    "9007199254740992",
    "\u{feff}",
    "\u{1f600}",
    "\u{7f}",
    "\0",
];
const YAML: &[&str] = &[
    "name: tea\ntags: [a, 'b', \"c\\n\"]\nnested:\n  - x: 1\n    y: ~\n  - |\n    text\n     more\n  - >-\n    folded\n    text\n",
    "%YAML 1.2\n--- # start\n? key\n: value\n\"q\\u00e9\\U0001F600\": {a: 1, b: [], c: {}}\n...\n",
    "- - 1\n  - 0x1F\n- 0o17\n- -1.5e3\n- true\n- 'it''s'\n- plain # comment\n-\n",
    "a: &x [1]\nb: *x\nc: !!str 1\n<<: {d: e}\n",
];
const YAML_TOKENS: &[&str] = &[
    "- ",
    "-",
    "? ",
    ": ",
    ":",
    ", ",
    "[",
    "]",
    "{",
    "}",
    "|",
    ">",
    "|2-",
    ">+",
    "'",
    "\"",
    "\\",
    "\\x",
    "\\u",
    "\\U",
    "&a ",
    "*a",
    "!",
    "!!str ",
    "!<x> ",
    "%",
    "%TAG ! x\n",
    "---",
    "---\n",
    "...",
    "...\n",
    "#",
    " #",
    "\n",
    "\n\n",
    "\r\n",
    "\r",
    "\t",
    " ",
    "  ",
    "a: ",
    "a:\n ",
    "~",
    "null",
    "true",
    ".inf",
    "0x",
    "1e999",
    "@",
    "`",
    "\u{85}",
    "\u{2028}",
    "\u{feff}",
    "\u{1f600}",
];
const CSV: &[&str] = &[
    "name,price\r\ntea,2\r\n\"a, b\",\"c \"\"d\"\"\"\r\n",
    "a\n\n\nb,,\n\"\",\"x\r\ny\"\n",
    "\u{feff}h\u{e9},\u{96ea}\r1,2",
];
const CSV_TOKENS: &[&str] = &[
    ",", "\"", "\"\"", "\n", "\r", "\r\n", "\n\n", ",,", "\",\"", "a", " ", "\t", ";", "\\",
    "\u{feff}", "\0",
];

const PLAIN: Same = Same {
    nulls: &[],
    sign: true,
    array: None,
};

fn is_toml_array(toml: &Module, table: &Table) -> bool {
    let document = toml.lua.create_table_from([("v", table)]).unwrap();
    toml.encode(&Value::Table(document)).unwrap() == b"v = []\n"
}

fn is_yaml_array(yaml: &Module, table: &Table) -> bool {
    yaml.encode(&Value::Table(table.clone())).unwrap() == b"[]\n"
}

#[test]
fn json_survives_mutated_documents() {
    let lua = Lua::new();
    let json = Module::load(&lua, "json");
    let is_array: Function = json.exports.raw_get("is_array").unwrap();
    let same = Same {
        nulls: &[Value::NULL],
        // The encoder writes -0 as 0.
        sign: false,
        array: Some(&|table| is_array.call(table).unwrap()),
    };
    let corpus = corpus(JSON, "json/test_parsing", "json");
    let (mut run, mut random) = Run::new("json");
    while run.more() {
        let document = mutate(&mut random, &corpus, JSON_TOKENS);
        run.document(&document, || {
            let decoded = round_trip(&json, &document, &same)?;
            // serde_json reads the same grammar and does not limit integers.
            match serde_json::from_slice::<serde_json::Value>(&document) {
                Err(error) if decoded => Err(format!("accepted, and serde_json says: {error}")),
                _ => Ok(decoded),
            }
        });
    }
}

#[test]
fn toml_survives_mutated_documents() {
    let lua = Lua::new();
    let toml = Module::load(&lua, "toml");
    let array = |table: &Table| is_toml_array(&toml, table);
    let same = Same {
        nulls: &[],
        sign: true,
        array: Some(&array),
    };
    let corpus = corpus(TOML, "toml/tests", "toml");
    let (mut run, mut random) = Run::new("toml");
    while run.more() {
        let document = mutate(&mut random, &corpus, TOML_TOKENS);
        run.document(&document, || round_trip(&toml, &document, &same));
    }
}

#[test]
fn yaml_survives_mutated_documents() {
    let lua = Lua::new();
    let yaml = Module::load(&lua, "yaml");
    let json = Module::load(&lua, "json");
    let nulls = [Value::NULL, yaml.exports.raw_get("null").unwrap()];
    let same = Same {
        nulls: &nulls,
        // YAML reads -0 as an integer, and JSON keeps its sign.
        sign: false,
        array: None,
    };
    let array = |table: &Table| is_yaml_array(&yaml, table);
    let kept = Same {
        nulls: &nulls,
        sign: true,
        array: Some(&array),
    };
    let mut corpus = corpus(YAML, "yaml", "yaml");
    corpus.extend(JSON.iter().map(|text| text.as_bytes().to_vec()));
    let (mut run, mut random) = Run::new("yaml");
    while run.more() {
        let document = mutate(&mut random, &corpus, YAML_TOKENS);
        run.document(&document, || {
            let Ok(value) = yaml.decode(&document) else {
                return Ok(false);
            };
            round_trip(&yaml, &document, &kept)?;
            // A document that is also JSON means the same.
            match json.decode(&document) {
                Ok(other) if !same.values(&value, &other) => {
                    Err(format!("{value:#?} is {other:#?} as JSON"))
                }
                _ => Ok(true),
            }
        });
    }
}

#[test]
fn csv_survives_mutated_documents() {
    let lua = Lua::new();
    let csv = Module::load(&lua, "csv");
    let corpus = corpus(CSV, "csv/csvs", "csv");
    let (mut run, mut random) = Run::new("csv");
    while run.more() {
        let document = mutate(&mut random, &corpus, CSV_TOKENS);
        run.document(&document, || round_trip(&csv, &document, &PLAIN));
    }
}

/// Text that is hard to quote.
fn text(random: &mut Random) -> String {
    const PIECES: &[&str] = &[
        "a", "b", "é", "雪", "😀", " ", "  ", "\n", "\r", "\r\n", "\t", "\"", "'", "\\", ",", ":",
        ": ", "#", " #", "-", "- ", "?", "[", "]", "{", "}", "|", ">", "%", "@", "&", "*", "!",
        "=", ".", "~", "null", "true", "1", "0x1", "1e3", "---", "...", "\\u0041", "\u{85}",
        "\u{a0}", "\u{2028}", "\u{feff}",
    ];
    const CONTROL: &[&str] = &["\0", "\u{1}", "\u{8}", "\u{b}", "\u{c}", "\u{1b}", "\u{1f}"];
    let mut text = String::new();
    for _ in 0..random.below(6) {
        text.push_str(if random.one_in(4) {
            random.pick(CONTROL)
        } else {
            random.pick(PIECES)
        });
    }
    text
}

fn number(random: &mut Random) -> f64 {
    loop {
        let number = match random.below(4) {
            0 => random.below(200) as f64 - 100.0,
            1 => (random.next() >> 11) as f64,
            2 => (random.next() >> 11) as f64 / (1u64 << random.below(60)) as f64,
            _ => f64::from_bits(random.next()),
        };
        if number.is_finite() {
            return number;
        }
    }
}

/// A value of scalars, arrays and tables with text keys. `array` makes an
/// array, so that an empty one stays an array.
fn value(random: &mut Random, lua: &Lua, array: &Function, null: bool, depth: usize) -> Value {
    match random.below(if depth == 0 { 5 } else { 7 }) {
        0 if null => Value::NULL,
        0 | 1 => Value::Boolean(random.one_in(2)),
        2 => Value::Number(number(random)),
        3 | 4 => {
            let text = text(random);
            Value::String(lua.create_string(text).unwrap())
        }
        5 => {
            let items = (0..random.below(5))
                .map(|_| value(random, lua, array, null, depth - 1))
                .collect::<Vec<_>>();
            array
                .call(lua.create_sequence_from(items).unwrap())
                .unwrap()
        }
        _ => Value::Table(table(random, lua, array, null, depth)),
    }
}

fn table(random: &mut Random, lua: &Lua, array: &Function, null: bool, depth: usize) -> Table {
    let table = lua.create_table().unwrap();
    for _ in 0..random.below(5) {
        let key = text(random);
        let item = value(random, lua, array, null, depth - 1);
        table.raw_set(key, item).unwrap();
    }
    table
}

#[test]
fn encoded_json_reads_back_as_json_and_yaml() {
    let lua = Lua::new();
    let json = Module::load(&lua, "json");
    let yaml = Module::load(&lua, "yaml");
    let nulls = [Value::NULL, yaml.exports.raw_get("null").unwrap()];
    let array: Function = json.exports.raw_get("array").unwrap();
    let check: Function = json.exports.raw_get("is_array").unwrap();
    let is_array: &dyn Fn(&Table) -> bool = &|table| check.call(table).unwrap();
    let (mut run, mut random) = Run::new("json-values");
    while run.more() {
        let value = value(&mut random, &lua, &array, true, 5);
        run.document(format!("{value:#?}").as_bytes(), || {
            let encoded = json.encode(&value)?;
            for (module, array) in [(&json, Some(is_array)), (&yaml, None)] {
                let same = Same {
                    nulls: &nulls,
                    // The encoder writes -0 as 0.
                    sign: false,
                    array,
                };
                let again = module.decode(&encoded)?;
                if !same.values(&value, &again) {
                    return Err(format!("{value:#?} decoded as {again:#?}"));
                }
            }
            Ok(true)
        });
    }
}

#[test]
fn encoded_toml_reads_back() {
    let lua = Lua::new();
    let toml = Module::load(&lua, "toml");
    let array: Function = toml.exports.raw_get("array").unwrap();
    let is_array = |table: &Table| is_toml_array(&toml, table);
    let same = Same {
        nulls: &[],
        sign: true,
        array: Some(&is_array),
    };
    let (mut run, mut random) = Run::new("toml-values");
    while run.more() {
        let value = Value::Table(table(&mut random, &lua, &array, false, 5));
        run.document(format!("{value:#?}").as_bytes(), || {
            let again = toml.decode(&toml.encode(&value)?)?;
            if same.values(&value, &again) {
                Ok(true)
            } else {
                Err(format!("{value:#?} decoded as {again:#?}"))
            }
        });
    }
}

#[test]
fn encoded_yaml_reads_back() {
    let lua = Lua::new();
    let yaml = Module::load(&lua, "yaml");
    let array: Function = yaml.exports.raw_get("array").unwrap();
    let is_array = |table: &Table| is_yaml_array(&yaml, table);
    let same = Same {
        nulls: &[],
        sign: true,
        array: Some(&is_array),
    };
    let (mut run, mut random) = Run::new("yaml-values");
    while run.more() {
        let value = value(&mut random, &lua, &array, false, 5);
        run.document(format!("{value:#?}").as_bytes(), || {
            let text = yaml.encode(&value)?;
            let again = yaml.decode(&text)?;
            if same.values(&value, &again) {
                Ok(true)
            } else {
                Err(format!("encoded as {}", text.escape_ascii()))
            }
        });
    }
}

#[test]
fn encoded_csv_reads_back() {
    let lua = Lua::new();
    let csv = Module::load(&lua, "csv");
    let (mut run, mut random) = Run::new("csv-values");
    while run.more() {
        let rows = (0..random.below(5)).map(|_| {
            let fields = (0..=random.below(4)).map(|_| {
                let field = text(&mut random);
                lua.create_string(field).unwrap()
            });
            lua.create_sequence_from(fields.collect::<Vec<_>>())
                .unwrap()
        });
        let rows = rows.collect::<Vec<_>>();
        let rows = Value::Table(lua.create_sequence_from(rows).unwrap());
        run.document(format!("{rows:#?}").as_bytes(), || {
            let again = csv.decode(&csv.encode(&rows)?)?;
            if PLAIN.values(&rows, &again) {
                Ok(true)
            } else {
                Err(format!("decoded as {again:#?}"))
            }
        });
    }
}
