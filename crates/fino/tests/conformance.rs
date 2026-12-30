//! Run the data parsers against public conformance suites.
//!
//! The suites stay outside the repository. Fetch them at their pinned commits,
//! then name the directory:
//!
//! ```sh
//! fino scripts/parser-suites.luau target/parser-suites
//! FINO_PARSER_SUITES=$PWD/target/parser-suites cargo test --locked -p fino \
//!     --test conformance -- --include-ignored --nocapture
//! ```
//!
//! The limits that Fino sets on purpose are in `docs/guide/json.md`,
//! `docs/guide/toml-yaml.md` and `docs/guide/csv.md`.
//!
//! Every deviation has an entry with a reason in a `KNOWN_*` list. A deviation
//! that is not listed fails the test, and so does an entry that no longer
//! deviates.
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

use fino::mlua::{self, Function, IntoLua, Lua, LuaString, Table, Value};
use serde_json::{Map, Value as Json};

const MAX_SAFE_INTEGER: i128 = (1 << 53) - 1;

/// A case, the reason, and text that the deviation has to contain.
type Known = &'static [(&'static str, &'static str, &'static str)];

const WHOLE: &str = "a whole number beyond 2^53 - 1 is rejected, also with an exponent";
const UNSAFE: &str = "outside the safe JSON integer range";

const KNOWN_JSON: Known = &[
    ("y_number.json", WHOLE, UNSAFE),
    ("y_number_real_capital_e.json", WHOLE, UNSAFE),
    ("y_number_real_exponent.json", WHOLE, UNSAFE),
    ("y_number_real_fraction_exponent.json", WHOLE, UNSAFE),
    ("y_object_extreme_numbers.json", WHOLE, UNSAFE),
];

/// JSONTestSuite leaves these to the implementation. Fino accepts them and
/// rejects every other `i_` file.
const ACCEPTED_JSON: &[&str] = &[
    "i_number_double_huge_neg_exp.json",
    "i_number_real_underflow.json",
];

/// JSONTestSuite's `test_transform` files and what they encode as after
/// decoding. `None` is a rejected document. The order of keys is unspecified.
const TRANSFORMED_JSON: &[(&str, Option<&str>)] = &[
    ("number_-9223372036854775808.json", None),
    ("number_-9223372036854775809.json", None),
    ("number_1.0.json", Some("[1]")),
    ("number_1.000000000000000005.json", Some("[1]")),
    ("number_1000000000000000.json", Some("[1000000000000000]")),
    ("number_10000000000000000999.json", None),
    ("number_1e-999.json", Some("[0]")),
    ("number_1e6.json", Some("[1000000]")),
    ("number_9223372036854775807.json", None),
    ("number_9223372036854775808.json", None),
    ("object_key_nfc_nfd.json", Some(NFC_AND_NFD)),
    ("object_key_nfd_nfc.json", Some(NFC_AND_NFD)),
    ("object_same_key_different_values.json", Some(r#"{"a":2}"#)),
    ("object_same_key_same_value.json", Some(r#"{"a":1}"#)),
    ("object_same_key_unclear_values.json", Some(r#"{"a":0}"#)),
    ("string_1_escaped_invalid_codepoint.json", None),
    ("string_1_invalid_codepoint.json", None),
    ("string_2_escaped_invalid_codepoints.json", None),
    ("string_2_invalid_codepoints.json", None),
    ("string_3_escaped_invalid_codepoints.json", None),
    ("string_3_invalid_codepoints.json", None),
    ("string_with_escaped_NULL.json", Some(r#"["A\u0000B"]"#)),
];
const NFC_AND_NFD: &str = r#"{"\u00e9":"NFC","e\u0301":"NFD"}"#;

const KNOWN_TOML: Known = &[];

const KNOWN_YAML: Known = &[(
    "2JQS",
    "two empty keys in one mapping, and duplicate keys are rejected",
    "duplicate mapping key",
)];

const KNOWN_CSV: Known = &[(
    "location_coordinates.csv",
    "the suite's JSON has another phone number than its CSV",
    "2095257564",
)];

struct Module {
    lua: Lua,
    exports: Table,
}

impl Module {
    fn load(name: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let entry = dir.path().join("module.luau");
        fs::write(&entry, format!("return require('@fino/{name}')")).unwrap();
        let lua = Lua::new();
        let exports = fino::load_module(&lua, &entry).unwrap();
        Self { lua, exports }
    }

    fn function(&self, name: &str) -> Function {
        self.exports.raw_get(name).unwrap()
    }

    fn decode(&self, source: &[u8]) -> mlua::Result<Value> {
        self.function("decode")
            .call(self.lua.create_string(source)?)
    }

    fn encode(&self, value: Value) -> mlua::Result<LuaString> {
        self.function("encode").call(value)
    }
}

/// The outcome of one suite.
#[derive(Default)]
struct Report {
    passed: usize,
    /// Documents that use something the guide excludes, and are rejected.
    excluded: usize,
    deviations: BTreeMap<String, String>,
}

impl Report {
    fn record(&mut self, case: &str, outcome: Result<(), String>) {
        match outcome {
            Ok(()) => self.passed += 1,
            Err(why) => {
                self.deviations.insert(case.to_owned(), why);
            }
        }
    }

    fn finish(self, suite: &str, known: Known) {
        let cases = self.passed + self.excluded + self.deviations.len();
        println!(
            "{suite}: {cases} cases, {} pass, {} rejected as documented, {} known failures",
            self.passed,
            self.excluded,
            self.deviations.len(),
        );
        assert!(cases > 0, "{suite}: no cases found");
        let listed = |case: &str, why: &str| {
            known
                .iter()
                .any(|(known, _, text)| *known == case && why.contains(text))
        };
        let new = self
            .deviations
            .iter()
            .filter(|(case, why)| !listed(case, why))
            .map(|(case, why)| format!("{case}: {why}"))
            .collect::<Vec<_>>();
        let fixed = known
            .iter()
            .map(|(case, ..)| case)
            .filter(|case| !self.deviations.contains_key(**case))
            .collect::<Vec<_>>();
        assert!(
            new.is_empty() && fixed.is_empty(),
            "{suite}\nnew failures:\n{}\nlisted, but these pass now: {fixed:?}",
            new.join("\n"),
        );
    }
}

fn suite(name: &str) -> PathBuf {
    let root = std::env::var_os("FINO_PARSER_SUITES")
        .expect("set FINO_PARSER_SUITES to the directory that scripts/parser-suites.luau filled");
    let path = Path::new(&root).join(name);
    assert!(path.is_dir(), "{} is missing", path.display());
    path
}

/// The files below `root` with this extension, as names relative to `root`
/// with `/` separators, in order. Links are left out.
fn files(root: &Path, extension: &str) -> Vec<String> {
    fn visit(root: &Path, dir: &Path, extension: &str, found: &mut Vec<String>) {
        for entry in fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let kind = entry.file_type().unwrap();
            let path = entry.path();
            if kind.is_dir() {
                visit(root, &path, extension, found);
            } else if kind.is_file() && path.extension().is_some_and(|found| found == extension) {
                let name = path.strip_prefix(root).unwrap().to_str().unwrap();
                found.push(name.replace('\\', "/"));
            }
        }
    }
    let mut found = Vec::new();
    visit(root, root, extension, &mut found);
    found.sort();
    found
}

fn accepted(result: mlua::Result<Value>) -> Result<Value, String> {
    result.map_err(|error| format!("rejected a valid document: {}", first_line(&error)))
}

fn rejected(result: mlua::Result<Value>) -> Result<(), String> {
    match result {
        Ok(value) => Err(format!("accepted an invalid document as {value:?}")),
        Err(_) => Ok(()),
    }
}

fn first_line(error: &mlua::Error) -> String {
    error
        .to_string()
        .lines()
        .next()
        .unwrap_or_default()
        .to_owned()
}

/// Compare a decoded value with plain JSON. `null` decides what stands for
/// null in the module under test.
fn same(expected: &Json, actual: &Value, null: &dyn Fn(&Value) -> bool) -> Result<(), String> {
    let differs = || Err(format!("expected {expected}, got {actual:?}"));
    match (expected, actual) {
        (Json::Null, value) if null(value) => Ok(()),
        (Json::Bool(expected), Value::Boolean(actual)) if expected == actual => Ok(()),
        (Json::Number(expected), Value::Number(actual))
            if expected.as_f64().map(f64::to_bits) == Some(actual.to_bits()) =>
        {
            Ok(())
        }
        // The document itself is a number. See `field`.
        (Json::Number(expected), Value::Integer(actual))
            if expected.as_f64() == Some(*actual as f64) =>
        {
            Ok(())
        }
        (Json::String(expected), Value::String(actual))
            if actual.as_bytes().as_ref() == expected.as_bytes() =>
        {
            Ok(())
        }
        (Json::Array(items), Value::Table(table)) if !null(actual) => {
            if table.raw_len() != items.len() || fields(table) != items.len() {
                return differs();
            }
            for (index, item) in items.iter().enumerate() {
                same(item, &field(table, index + 1), null)
                    .map_err(|why| format!("[{}]: {why}", index + 1))?;
            }
            Ok(())
        }
        (Json::Object(items), Value::Table(table)) if !null(actual) => {
            if fields(table) != items.len() {
                return differs();
            }
            for (key, item) in items {
                same(item, &field(table, key.as_str()), null)
                    .map_err(|why| format!("{key:?}: {why}"))?;
            }
            Ok(())
        }
        _ => differs(),
    }
}

/// The field, with a number always as a number. mlua gives 0 as an integer and
/// -0 as a number, and has the two equal.
fn field(table: &Table, key: impl IntoLua + Clone) -> Value {
    match table.raw_get(key.clone()).unwrap() {
        Value::Integer(_) => Value::Number(table.raw_get(key).unwrap()),
        value => value,
    }
}

fn fields(table: &Table) -> usize {
    table.pairs::<Value, Value>().count()
}

#[test]
#[ignore = "needs FINO_PARSER_SUITES"]
fn json_test_suite() {
    let root = suite("json/test_parsing");
    let json = Module::load("json");
    let mut report = Report::default();
    let mut optional = Vec::new();
    for name in files(&root, "json") {
        let source = fs::read(root.join(&name)).unwrap();
        let result = json.decode(&source);
        let outcome = match name.as_bytes()[0] {
            b'y' => accepted(result).and_then(|value| {
                let expected = serde_json::from_slice(&source).unwrap();
                same(&expected, &value, &Value::is_null)?;
                let encoded = json.encode(value).map_err(|error| first_line(&error))?;
                let again: Json = serde_json::from_slice(&encoded.as_bytes())
                    .map_err(|error| format!("encoded as invalid JSON: {error}"))?;
                // The encoder writes -0 as 0, which compares as equal here.
                (as_f64(&again) == as_f64(&expected))
                    .then_some(())
                    .ok_or_else(|| format!("encoded as {again}"))
            }),
            b'n' => rejected(result),
            _ => {
                if result.is_ok() {
                    optional.push(name);
                }
                continue;
            }
        };
        report.record(&name, outcome);
    }
    report.finish("JSONTestSuite", KNOWN_JSON);
    assert_eq!(optional, ACCEPTED_JSON, "accepted i_ files");
}

/// `serde_json` tells `1.0` from `1`. Luau does not.
fn as_f64(value: &Json) -> Json {
    match value {
        Json::Number(number) => Json::from(number.as_f64()),
        Json::Array(items) => items.iter().map(as_f64).collect(),
        Json::Object(items) => items
            .iter()
            .map(|(key, item)| (key.clone(), as_f64(item)))
            .collect::<Map<_, _>>()
            .into(),
        other => other.clone(),
    }
}

#[test]
#[ignore = "needs FINO_PARSER_SUITES"]
fn json_transformations() {
    let root = suite("json/test_transform");
    let json = Module::load("json");
    let parse = |text: &[u8]| serde_json::from_slice::<Json>(text).unwrap();
    let actual = files(&root, "json").into_iter().map(|name| {
        let source = fs::read(root.join(&name)).unwrap();
        let value = json.decode(&source).ok();
        let encoded = value.map(|value| parse(&json.encode(value).unwrap().as_bytes()));
        (name, encoded)
    });
    let expected = TRANSFORMED_JSON
        .iter()
        .map(|(name, text)| (name.to_string(), text.map(|text| parse(text.as_bytes()))));
    assert_eq!(
        actual.collect::<Vec<_>>(),
        expected.collect::<Vec<_>>(),
        "left is what Fino produced"
    );
}

#[test]
#[ignore = "needs FINO_PARSER_SUITES"]
fn toml_test() {
    let root = suite("toml/tests");
    let toml = Module::load("toml");
    let list = fs::read_to_string(root.join("files-toml-1.1.0")).unwrap();
    let mut report = Report::default();
    let mut limits = 0;
    for name in list.lines().filter(|name| name.ends_with(".toml")) {
        let source = fs::read(root.join(name)).unwrap();
        let result = toml.decode(&source);
        if name.starts_with("invalid/") {
            limits += usize::from(result.as_ref().is_err_and(is_unsafe_integer));
            report.record(name, rejected(result));
            continue;
        }
        let expected = fs::read(root.join(name).with_extension("json")).unwrap();
        let expected: Json = serde_json::from_slice(&expected).unwrap();
        // The guide limits integers to those a Luau number holds exactly.
        if holds_unsafe_integer(&expected) {
            match result {
                Err(error) if is_unsafe_integer(&error) => report.excluded += 1,
                other => report.record(name, Err(format!("unsafe integer gave {other:?}"))),
            }
            continue;
        }
        let outcome = accepted(result).and_then(|value| {
            same_toml(&expected, &value)?;
            // Encode the value, and a document that also has the suite's dates.
            let input = toml_input(&toml, &expected).map_err(|error| first_line(&error))?;
            for value in [value, input] {
                let encoded = toml.encode(value).map_err(|error| first_line(&error))?;
                let text = String::from_utf8_lossy(&encoded.as_bytes()).into_owned();
                let fails = |why| format!("encoded as {text:?}: {why}");
                let again = toml
                    .decode(text.as_bytes())
                    .map_err(|error| fails(first_line(&error)))?;
                same_toml(&expected, &again).map_err(fails)?;
                let parsed = text
                    .parse::<::toml::Table>()
                    .map_err(|error| fails(error.to_string()))?;
                if !same_shape(&expected, &parsed.into()) {
                    return Err(fails("an array became a table, or the reverse".into()));
                }
            }
            Ok(())
        });
        report.record(name, outcome);
    }
    println!("toml-test: {limits} invalid cases are rejected for the size of an integer");
    report.finish("toml-test, TOML 1.1.0", KNOWN_TOML);
}

/// toml-test writes a scalar as `{"type": ..., "value": ...}`.
fn tagged(value: &Json) -> Option<(&str, &str)> {
    let object = value.as_object().filter(|object| object.len() == 2)?;
    Some((
        object.get("type")?.as_str()?,
        object.get("value")?.as_str()?,
    ))
}

fn holds_unsafe_integer(value: &Json) -> bool {
    match (tagged(value), value) {
        (Some((kind, text)), _) => {
            kind == "integer" && text.parse::<i128>().unwrap().abs() > MAX_SAFE_INTEGER
        }
        (None, Json::Array(items)) => items.iter().any(holds_unsafe_integer),
        (None, Json::Object(items)) => items.values().any(holds_unsafe_integer),
        _ => unreachable!("untagged scalar"),
    }
}

fn same_toml(expected: &Json, actual: &Value) -> Result<(), String> {
    let differs = || Err(format!("expected {expected}, got {actual:?}"));
    let same = match (tagged(expected), expected, actual) {
        (Some(("string", text)), _, Value::String(actual)) => {
            actual.as_bytes().as_ref() == text.as_bytes()
        }
        (Some(("bool", text)), _, Value::Boolean(actual)) => text == actual.to_string(),
        (Some(("integer" | "float", text)), _, Value::Number(actual)) => {
            let expected = text.parse::<f64>().unwrap();
            // Every zero that is an integer is positive.
            expected == *actual && expected.is_sign_negative() == actual.is_sign_negative()
                || expected.is_nan() && actual.is_nan()
        }
        (Some((_, text)), _, Value::String(actual)) => {
            datetime(&String::from_utf8_lossy(&actual.as_bytes())) == datetime(text)
        }
        (Some(_), ..) => false,
        (None, Json::Array(items), Value::Table(table)) => {
            if table.raw_len() != items.len() || fields(table) != items.len() {
                return differs();
            }
            for (index, item) in items.iter().enumerate() {
                same_toml(item, &field(table, index + 1))
                    .map_err(|why| format!("[{}]: {why}", index + 1))?;
            }
            true
        }
        (None, Json::Object(items), Value::Table(table)) => {
            if fields(table) != items.len() {
                return differs();
            }
            for (key, item) in items {
                same_toml(item, &field(table, key.as_str()))
                    .map_err(|why| format!("{key:?}: {why}"))?;
            }
            true
        }
        _ => false,
    };
    if same { Ok(()) } else { differs() }
}

/// Luau has one empty table, so the encoded text tells `[]` from `{}`.
fn same_shape(expected: &Json, actual: &::toml::Value) -> bool {
    use ::toml::Value::{Array, Table};
    match (tagged(expected), expected, actual) {
        (Some(_), _, actual) => !matches!(actual, Array(_) | Table(_)),
        (None, Json::Array(items), Array(found)) => {
            items.len() == found.len()
                && items
                    .iter()
                    .zip(found)
                    .all(|(item, found)| same_shape(item, found))
        }
        (None, Json::Object(items), Table(found)) => {
            items.len() == found.len()
                && items
                    .iter()
                    .all(|(key, item)| found.get(key).is_some_and(|found| same_shape(item, found)))
        }
        _ => false,
    }
}

fn is_unsafe_integer(error: &mlua::Error) -> bool {
    error.to_string().contains("safe Luau range")
}

/// One spelling for a date or time. Fino keeps the spelling of the source, and
/// the suite writes a `T`, a `Z`, the seconds and a shortened fraction.
fn datetime(text: &str) -> String {
    let text = text.to_uppercase().replace(' ', "T");
    let (date, time) = match text.split_once('T') {
        Some((date, time)) => (format!("{date}T"), time),
        None if text.contains(':') => (String::new(), text.as_str()),
        None => return text,
    };
    let zone = time.find(['Z', '+', '-']).unwrap_or(time.len());
    let (clock, zone) = time.split_at(zone);
    let mut clock = clock.to_owned();
    if clock.matches(':').count() == 1 {
        clock.push_str(":00");
    }
    if clock.contains('.') {
        clock.truncate(clock.trim_end_matches('0').trim_end_matches('.').len());
    }
    let zone = zone.replace("+00:00", "Z");
    format!("{date}{clock}{zone}")
}

fn toml_input(toml: &Module, value: &Json) -> mlua::Result<Value> {
    let lua = &toml.lua;
    Ok(match (tagged(value), value) {
        (Some(("string", text)), _) => Value::String(lua.create_string(text)?),
        (Some(("bool", text)), _) => Value::Boolean(text == "true"),
        (Some(("integer" | "float", text)), _) => Value::Number(text.parse().unwrap()),
        (Some((_, text)), _) => toml.function("datetime").call(text)?,
        (None, Json::Array(items)) => {
            let items = items
                .iter()
                .map(|item| toml_input(toml, item))
                .collect::<mlua::Result<Vec<_>>>()?;
            toml.function("array")
                .call(lua.create_sequence_from(items)?)?
        }
        (None, Json::Object(items)) => {
            let table = lua.create_table()?;
            for (key, item) in items {
                table.raw_set(key.as_str(), toml_input(toml, item)?)?;
            }
            Value::Table(table)
        }
        _ => unreachable!("untagged scalar"),
    })
}

#[test]
#[ignore = "needs FINO_PARSER_SUITES"]
fn yaml_test_suite() {
    let root = suite("yaml");
    let yaml = Module::load("yaml");
    let null: Table = yaml.exports.raw_get("null").unwrap();
    let is_null = |value: &Value| *value == Value::Table(null.clone());
    let mut report = Report::default();
    let (mut unchecked, mut limits) = (0, 0);
    for name in files(&root, "yaml") {
        let Some(case) = name.strip_suffix("/in.yaml") else {
            continue;
        };
        let dir = root.join(case);
        let result = yaml.decode(&fs::read(dir.join("in.yaml")).unwrap());
        if dir.join("error").exists() {
            if let Err(error) = &result {
                let error = error.to_string();
                limits += usize::from(LIMITS.iter().any(|limit| error.contains(limit)));
            }
            report.record(case, rejected(result));
            continue;
        }
        let events = fs::read_to_string(dir.join("test.event")).unwrap();
        if let Some(why) = outside_the_profile(&events) {
            match result {
                Err(error) if error.to_string().contains(why) => report.excluded += 1,
                Err(error) => {
                    let error = first_line(&error);
                    report.record(case, Err(format!("expected {why:?}, got {error}")));
                }
                Ok(value) => {
                    let why = format!("accepted, expected {why:?}: {value:?}");
                    report.record(case, Err(why));
                }
            }
            continue;
        }
        let outcome = accepted(result).and_then(|value| {
            let Ok(expected) = fs::read(dir.join("in.json")) else {
                unchecked += 1;
                return Ok(());
            };
            same(
                &serde_json::from_slice(&expected).unwrap(),
                &value,
                &is_null,
            )
        });
        report.record(case, outcome);
    }
    println!(
        "yaml-test-suite: {unchecked} accepted cases have no expected value, \
         {limits} invalid cases reach something the guide excludes first"
    );
    report.finish("yaml-test-suite", KNOWN_YAML);
}

const NODE: &str = "anchors, aliases and explicit tags are unsupported";
const KEY: &str = "mapping keys must be untagged scalar text without anchors";
const DOCUMENTS: &str = "multiple YAML documents are unsupported";
const LIMITS: &[&str] = &[NODE, KEY, DOCUMENTS];

/// The error for a valid document that uses something the guide excludes.
fn outside_the_profile(events: &str) -> Option<&'static str> {
    let mut documents = 0;
    // Whether each open collection is a mapping, and how many nodes it has.
    let mut open: Vec<(bool, usize)> = Vec::new();
    for line in events.lines() {
        let (event, rest) = line.split_at(line.len().min(4));
        match event {
            "+DOC" => {
                documents += 1;
                if documents > 1 {
                    return Some(DOCUMENTS);
                }
                continue;
            }
            "-MAP" | "-SEQ" => {
                open.pop();
                continue;
            }
            "+MAP" | "+SEQ" | "=VAL" | "=ALI" => {}
            _ => continue,
        }
        let key = open.last_mut().is_some_and(|(mapping, nodes)| {
            *nodes += 1;
            *mapping && *nodes % 2 == 1
        });
        let rest = rest.trim_start_matches(" {}").trim_start_matches(" []");
        let marked = event == "=ALI" || rest.starts_with(" &") || rest.starts_with(" <");
        if key && (marked || event != "=VAL") {
            return Some(KEY);
        }
        if marked {
            return Some(NODE);
        }
        if event != "=VAL" {
            open.push((event == "+MAP", 0));
        }
    }
    (documents == 0).then_some("expected one YAML document")
}

#[test]
#[ignore = "needs FINO_PARSER_SUITES"]
fn csv_spectrum() {
    let root = suite("csv");
    let csv = Module::load("csv");
    let mut report = Report::default();
    for name in files(&root.join("csvs"), "csv") {
        let source = fs::read(root.join("csvs").join(&name)).unwrap();
        let expected = fs::read(root.join("json").join(&name).with_extension("json")).unwrap();
        let expected = match serde_json::from_slice(&expected).unwrap() {
            Json::Array(records) => records,
            record => vec![record],
        };
        let outcome = decode_csv(&csv, &source).and_then(|rows| {
            let records = records(&rows)?;
            if records != expected {
                return Err(format!("expected {expected:?}, got {records:?}"));
            }
            let encoded = csv.encode(csv_rows(&csv, &rows)).unwrap();
            let again = decode_csv(&csv, &encoded.as_bytes())?;
            (again == rows)
                .then_some(())
                .ok_or_else(|| format!("decoded as {again:?} after encoding"))
        });
        report.record(&name, outcome);
    }
    report.finish("csv-spectrum", KNOWN_CSV);
}

type Rows = Vec<Vec<Vec<u8>>>;

fn decode_csv(csv: &Module, source: &[u8]) -> Result<Rows, String> {
    let rows = accepted(csv.decode(source))?;
    let rows = rows.as_table().ok_or("expected a table")?;
    Ok(rows
        .sequence_values::<Table>()
        .map(|row| {
            row.unwrap()
                .sequence_values::<Value>()
                .map(|field| match field.unwrap() {
                    Value::String(field) => field.as_bytes().to_vec(),
                    other => panic!("a field is {other:?}"),
                })
                .collect()
        })
        .collect())
}

fn csv_rows(csv: &Module, rows: &Rows) -> Value {
    let lua = &csv.lua;
    let rows = rows.iter().map(|row| {
        lua.create_sequence_from(row.iter().map(|field| lua.create_string(field).unwrap()))
            .unwrap()
    });
    Value::Table(lua.create_sequence_from(rows).unwrap())
}

/// Name the fields of each row after the first row, as the suite does.
fn records(rows: &Rows) -> Result<Vec<Json>, String> {
    let text = |field: &Vec<u8>| String::from_utf8_lossy(field).into_owned();
    let (header, rows) = rows.split_first().ok_or("no header row")?;
    rows.iter()
        .map(|row| {
            if row.len() != header.len() {
                return Err(format!("{} fields under {} names", row.len(), header.len()));
            }
            Ok(header
                .iter()
                .zip(row)
                .map(|(name, field)| (text(name), text(field).into()))
                .collect::<Map<_, _>>()
                .into())
        })
        .collect()
}

/// csv-spectrum is small, so these cover the rules of RFC 4180, section 2, one
/// by one, and then what Fino does where the RFC gives no answer.
#[test]
fn csv_follows_rfc_4180() {
    let csv = Module::load("csv");
    for (rule, source, expected) in [
        ("1", "a,b\r\nc,d\r\n", vec![vec!["a", "b"], vec!["c", "d"]]),
        (
            "2, no final break",
            "a,b\r\nc,d",
            vec![vec!["a", "b"], vec!["c", "d"]],
        ),
        (
            "3, a header is a row",
            "name\r\nx\r\n",
            vec![vec!["name"], vec!["x"]],
        ),
        ("4, spaces are data", " a , b\r\n", vec![vec![" a ", " b"]]),
        (
            "4, empty fields",
            ",\r\n,,\r\n",
            vec![vec!["", ""], vec!["", "", ""]],
        ),
        ("5", "\"a\",b\r\n", vec![vec!["a", "b"]]),
        (
            "6",
            "\"a\r\nb\",\"c,d\",\"e\"\"f\"\r\n",
            vec![vec!["a\r\nb", "c,d", "e\"f"]],
        ),
        ("7", "\"\"\"\",\"\"\r\n", vec![vec!["\"", ""]]),
        // Outside the RFC.
        ("LF", "a\nb\n", vec![vec!["a"], vec!["b"]]),
        ("lone CR", "a\rb", vec![vec!["a"], vec!["b"]]),
        ("blank lines", "a\r\n\r\n\r\nb", vec![vec!["a"], vec!["b"]]),
        (
            "quote inside a bare field",
            "a\"b\",c",
            vec![vec!["a\"b\"", "c"]],
        ),
        (
            "text after a closing quote",
            "\"a\"b,c",
            vec![vec!["ab", "c"]],
        ),
        ("byte order mark", "\u{feff}a,b", vec![vec!["a", "b"]]),
    ] {
        let expected: Rows = expected
            .iter()
            .map(|row| row.iter().map(|field| field.as_bytes().to_vec()).collect())
            .collect();
        assert_eq!(
            decode_csv(&csv, source.as_bytes()),
            Ok(expected),
            "{rule}: {source:?}"
        );
    }
}
