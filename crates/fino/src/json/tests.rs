//! Differential checks of the direct codec against the serde_json reference.
//!
//! The direct paths may decline, but when they answer, the answer has to be
//! the reference's. Set `FINO_JSON_CORPUS` to directories or files separated
//! by `:` to add external documents, such as JSONTestSuite's `test_parsing`
//! and the nativejson-benchmark data, to the built-in corpus.
use std::{
    fmt::Write as _,
    fs,
    path::{Path, PathBuf},
};

use mlua::{Function, Lua, Table, Value};

use super::*;

/// Every observable property of a value: types, number bits, string bytes,
/// array marks and the order in which each table yields its fields.
fn describe(value: &Value, out: &mut String) {
    match value {
        Value::Nil => out.push_str("nil"),
        Value::Boolean(flag) => write!(out, "{flag}").unwrap(),
        Value::LightUserData(pointer) => write!(out, "light:{:?}", pointer.0).unwrap(),
        Value::Integer(integer) => write!(out, "n{:016x}", (*integer as f64).to_bits()).unwrap(),
        Value::Number(number) => write!(out, "n{:016x}", number.to_bits()).unwrap(),
        Value::String(text) => write!(out, "s{:?}", text.as_bytes().as_ref()).unwrap(),
        Value::Table(table) => {
            let marked = marks::contains(table);
            assert!(table.metatable().is_none());
            write!(out, "t{marked}(").unwrap();
            for pair in table.pairs::<Value, Value>() {
                let (key, value) = pair.unwrap();
                describe(&key, out);
                out.push('=');
                describe(&value, out);
                out.push(',');
            }
            out.push(')');
        }
        other => write!(out, "{}", other.type_name()).unwrap(),
    }
}

fn direct_outcome(lua: &Lua, text: &[u8]) -> decode::Outcome {
    decode::decode(lua, text).unwrap()
}

fn direct_decode(lua: &Lua, text: &[u8]) -> Option<Value> {
    match direct_outcome(lua, text) {
        decode::Outcome::Decoded(value) => Some(value),
        decode::Outcome::Declined(_) => None,
    }
}

fn direct_encode(lua: &Lua, value: &Value) -> Option<Vec<u8>> {
    encode::encode(lua, value).unwrap()
}

#[derive(Default)]
struct Tally {
    /// Inputs given to both paths.
    compared: usize,
    /// Both paths produced the same result.
    identical: usize,
    /// The direct path declined and the reference raised an error.
    rejected: usize,
    /// Of those, the errors found from where the direct path stopped.
    resumed: usize,
    /// The bytes of those documents, and the bytes the reference parser read.
    resumed_bytes: (usize, usize),
    /// The direct path declined a document the reference accepts.
    declined: Vec<String>,
    /// The direct path answered differently from the reference.
    differed: Vec<String>,
    /// Inputs the module rejects before either path runs.
    not_utf8: usize,
}

impl Tally {
    fn assert_agreement(&self, what: &str) {
        println!(
            "{what}: {} compared, {} identical, {} rejected by both ({} from where the direct \
             path stopped, reading {} of {} bytes again), {} declined to the reference, {} \
             differed, {} not UTF-8",
            self.compared,
            self.identical,
            self.rejected,
            self.resumed,
            self.resumed_bytes.1,
            self.resumed_bytes.0,
            self.declined.len(),
            self.differed.len(),
            self.not_utf8,
        );
        assert!(self.differed.is_empty(), "{what}: {:#?}", self.differed);
    }
}

struct Harness {
    lua: Lua,
    decode: Function,
    encode: Function,
}

impl Harness {
    fn new() -> Self {
        let lua = Lua::new();
        let exports = module(&lua).unwrap();
        Self {
            decode: exports.raw_get("decode").unwrap(),
            encode: exports.raw_get("encode").unwrap(),
            lua,
        }
    }

    fn described(&self, value: &Value) -> String {
        let mut out = String::new();
        describe(value, &mut out);
        out
    }

    /// Compare both decoders on one document, then both encoders on its value.
    fn document(&self, name: &str, bytes: &[u8], decoding: &mut Tally, encoding: &mut Tally) {
        let Ok(text) = std::str::from_utf8(bytes) else {
            decoding.not_utf8 += 1;
            return;
        };
        decoding.compared += 1;
        let reference = reference_decode(&self.lua, text);
        let direct = match direct_outcome(&self.lua, bytes) {
            decode::Outcome::Decoded(value) => Some(value),
            decode::Outcome::Declined(resume) => {
                // An error found from the resume point is the reference's own.
                let resumed = resume.and_then(|resume| {
                    let read = resume.opening.len() + text.len() - resume.at;
                    resumed_error(text, &resume).map(|message| (message, read))
                });
                match (resumed, &reference) {
                    (Some((message, read)), Err(reference)) => {
                        if Error::runtime(&*message).to_string() == reference.to_string() {
                            decoding.resumed += 1;
                            decoding.resumed_bytes.0 += text.len();
                            decoding.resumed_bytes.1 += read;
                        } else {
                            decoding
                                .differed
                                .push(format!("{name}: resumed {message} != {reference}"));
                        }
                    }
                    (Some((message, _)), Ok(_)) => decoding
                        .differed
                        .push(format!("{name}: resumed {message} in a valid document")),
                    (None, _) => {}
                }
                None
            }
        };
        // The public function must behave as the reference alone would.
        let public = self
            .decode
            .call::<Value>(self.lua.create_string(bytes).unwrap());
        match (&reference, &public) {
            (Ok(reference), Ok(public)) => {
                if self.described(reference) != self.described(public) {
                    decoding.differed.push(format!("{name}: public value"));
                }
            }
            (Err(reference), Err(public)) => {
                if !public.to_string().starts_with(&reference.to_string()) {
                    decoding
                        .differed
                        .push(format!("{name}: {public} != {reference}"));
                }
            }
            _ => decoding.differed.push(format!("{name}: public outcome")),
        }
        match (direct, reference) {
            (Some(direct), Ok(reference)) => {
                if self.described(&direct) == self.described(&reference) {
                    decoding.identical += 1;
                } else {
                    decoding.differed.push(format!("{name}: value"));
                }
                self.value(name, &reference, encoding);
            }
            (Some(_), Err(error)) => decoding.differed.push(format!("{name}: accepted, {error}")),
            (None, Ok(reference)) => {
                decoding.declined.push(name.to_owned());
                self.value(name, &reference, encoding);
            }
            (None, Err(_)) => decoding.rejected += 1,
        }
    }

    /// Compare both encoders on one value.
    fn value(&self, name: &str, value: &Value, tally: &mut Tally) {
        tally.compared += 1;
        let reference = reference_encode(&self.lua, value.clone());
        let direct = direct_encode(&self.lua, value);
        let public = self.encode.call::<mlua::LuaString>(value);
        match (&reference, &public) {
            (Ok(reference), Ok(public)) => {
                if reference[..] != public.as_bytes()[..] {
                    tally.differed.push(format!("{name}: public text"));
                }
            }
            (Err(reference), Err(public)) => {
                if !public.to_string().starts_with(&reference.to_string()) {
                    tally
                        .differed
                        .push(format!("{name}: {public} != {reference}"));
                }
            }
            _ => tally.differed.push(format!("{name}: public outcome")),
        }
        match (direct, reference) {
            (Some(direct), Ok(reference)) => {
                if direct == reference {
                    tally.identical += 1;
                } else {
                    tally.differed.push(format!("{name}: text"));
                }
            }
            (Some(_), Err(error)) => tally.differed.push(format!("{name}: accepted, {error}")),
            (None, Ok(_)) => tally.declined.push(name.to_owned()),
            (None, Err(_)) => tally.rejected += 1,
        }
    }
}

/// A small deterministic generator, so that failures reproduce.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, bound: usize) -> usize {
        (self.next() % bound.max(1) as u64) as usize
    }

    /// A length from one up to a randomly chosen bound.
    fn length(&mut self, bounds: &[usize]) -> usize {
        let bound = bounds[self.below(bounds.len())];
        1 + self.below(bound)
    }

    fn pick<'a>(&mut self, choices: &[&'a str]) -> &'a str {
        choices[self.below(choices.len())]
    }
}

const DOCUMENTS: &[&str] = &[
    // Scalars and whitespace.
    "null",
    "true",
    "false",
    " \t\r\n null \t\r\n ",
    "\"\"",
    "",
    " ",
    "nul",
    "nulll",
    "truefalse",
    "tru",
    "\u{feff}null",
    "\u{0}",
    "null\u{0}",
    "/* comment */ null",
    "NaN",
    "Infinity",
    "-Infinity",
    "'single'",
    // Containers.
    "{}",
    "[]",
    "[null,{},[],false]",
    "[[]]",
    "[{}]",
    "{\"a\":[]}",
    "{\"a\":{}}",
    "[1,]",
    "[,1]",
    "[1,,2]",
    "[1 2]",
    "[1",
    "[1,",
    "]",
    "}",
    "{",
    "{\"a\"",
    "{\"a\":",
    "{\"a\":1",
    "{\"a\":1,",
    "{\"a\":1,}",
    "{,}",
    "{\"a\" 1}",
    "{\"a\"::1}",
    "{a:1}",
    "{1:1}",
    "{\"a\":1 \"b\":2}",
    "[] []",
    "[] {}",
    "{} x",
    "[1]]",
    "{\"a\":1}}",
    "[\"a\":1]",
    "{\"a\",1}",
    // Field order, repeated keys and escaped keys.
    r#"{"b":1,"a":2,"c":3}"#,
    r#"{"z":1,"y":2,"x":3,"w":4,"v":5,"u":6,"t":7,"s":8,"r":9}"#,
    r#"{"value":0,"value":null}"#,
    r#"{"a":1,"b":2,"a":3}"#,
    r#"{"a":1,"\u0061":2}"#,
    r#"{"":1,"":2}"#,
    r#"{"a":{"a":1,"b":2},"b":{"a":1,"a":2}}"#,
    r#"{"\u0000":1,"\n":2,"\ud83d\ude00":3,"é":4}"#,
    // Integers around the exact range.
    "0",
    "-0",
    "1",
    "-1",
    "9007199254740991",
    "-9007199254740991",
    "9007199254740992",
    "-9007199254740992",
    "9007199254740993",
    "18446744073709551615",
    "18446744073709551616",
    "-9223372036854775808",
    "-9223372036854775809",
    "9999999999999999999",
    "10000000000000000000",
    "123456789012345678901234567890",
    "00",
    "01",
    "-01",
    "-",
    "+1",
    "0x10",
    "1_000",
    // Fractions and exponents.
    "0.0",
    "-0.0",
    "-0e0",
    "0e0",
    "0E+0",
    "0e-0",
    "1.5",
    "-1.5",
    "1.",
    ".5",
    "1.e5",
    "1e",
    "1e+",
    "1e-",
    "1ee5",
    "1e5.5",
    "1.2.3",
    "1e5",
    "1E5",
    "1e+5",
    "1e-5",
    "1e05",
    "1e005",
    "1e0005",
    "1e22",
    "1e23",
    "1e-22",
    "1e-23",
    "9007199254740992e-1",
    "90071992547409912e-1",
    "90071992547409920e-1",
    "9007199254740991.0",
    "9007199254740992.0",
    "9007199254740991.5",
    "9007199254740993.5",
    "9.007199254740991e15",
    "9.007199254740992e15",
    "900719925474099.1e1",
    "1e15",
    "1e16",
    "1e300",
    "1e308",
    "1.7976931348623157e308",
    "1.7976931348623158e308",
    "1.7976931348623159e308",
    "1.8e308",
    "1e309",
    "1e400",
    "1e999",
    "1e1000",
    "1e99999",
    "1e99999999999999999999",
    "-1e400",
    "1e-300",
    "1e-323",
    "4.9406564584124654e-324",
    "2.4703282292062327e-324",
    "2.4703282292062328e-324",
    "1e-324",
    "1e-400",
    "1e-999",
    "1e-1000",
    "1e-99999999999999999999",
    "0e999",
    "0e1000",
    "0e99999999999999999999",
    "-0e99999999999999999999",
    "0.0e-99999999999999999999",
    "2.2250738585072011e-308",
    "2.2250738585072012e-308",
    "2.2250738585072014e-308",
    "0.1",
    "0.2",
    "0.30000000000000004",
    "0.1e1",
    "0.10000000000000000000000000000000000000000000000000000000000000001",
    "0.00000000000000000000000000000000000000000000000000000000000000001",
    "1.00000000000000011102230246251565404236316680908203125",
    "1.00000000000000011102230246251565404236316680908203124",
    "1.00000000000000011102230246251565404236316680908203126",
    "9007199254740993.0",
    "9007199254740992.5",
    "12345678901234567890.5",
    "1234567890123456789.5",
    "123456789012345678.5",
    "17.999999999999996447286321199499070644378662109375",
    // Ties between neighbouring doubles, reached with at most 19 digits.
    "4503599627370496.5",
    "4503599627370497.5",
    "4503599627370498.5",
    "9007199254740989.5",
    "9007199254740990.5",
    "2251799813685248.25",
    "2251799813685248.75",
    "2251799813685249.25",
    "1125899906842624.125",
    "1125899906842624.375",
    "1125899906842624.1250000000000001",
    "562949953421312.0625",
    "562949953421312.06250000000000001",
    "562949953421312.1875",
    "45035996273704965e-1",
    "45035996273704975E-1",
    "225179981368524825e-2",
    "9007199254740993e0",
    "9007199254740993e1",
    "1234567890123456789e-18",
    "9999999999999999999e-18",
    "9999999999999999999e-19",
    "9007199254740993e-18",
    "18446744073709551615e-18",
    "0.9007199254740993",
    "0.9999999999999999999",
    "0.5000000000000000277",
    "0.50000000000000005551",
    "0.50000000000000005552",
    "8.5000000000000008881",
    "8.5000000000000008882",
    "-65.613616999999977",
    "43.420273000000009",
    "5e-324",
    "123456789e-9",
    "0.000001",
    "1000000.0",
    "100000000000000000000000",
    "1.0e2",
    "7.0e-10",
    "0.5e0",
    // Strings.
    r#""plain""#,
    r#""hé\u0000雪""#,
    r#""\"\\\/\b\f\n\r\t""#,
    r#""\u0041\u00e9\u96ea\uD83D\uDE00""#,
    r#""\ud83d\ude00""#,
    r#""\uD800""#,
    r#""\uDC00""#,
    r#""\uD800\uD800""#,
    r#""\uD800\u0041""#,
    r#""\uD800x""#,
    r#""\uD800\n""#,
    r#""\uDBFF\uDFFF""#,
    r#""\uD7FF\uE000""#,
    r#""\u00""#,
    r#""\u00G0""#,
    r#""\U0041""#,
    r#""\x41""#,
    r#""\a""#,
    r#""\""#,
    r#""\"#,
    "\"unterminated",
    "\"line\nbreak\"",
    "\"tab\tinside\"",
    "\"nul\u{0}inside\"",
    "\"del\u{7f}inside\"",
    "\"\u{80}\u{7ff}\u{800}\u{ffff}\u{10000}\u{10ffff}\"",
    "\"\u{2028}\u{2029}\"",
    r#"["\u0000","\u001f","\u0020","\u007f","\u0080"]"#,
    // Shapes that need the buffer to spill.
    "[[1,2],[3,[4,[5,[6]]]],{\"a\":[{\"b\":[null]}]}]",
];

const DECLINED: &[&str] = &[
    r#""{\"value\":0,\"value\":null}""#,
    r#""{\"a\":1,\"b\":2,\"a\":3}""#,
    r#""{\"a\":1,\"\\u0061\":2}""#,
    r#""{\"\":1,\"\":2}""#,
    r#""{\"a\":{\"a\":1,\"b\":2},\"b\":{\"a\":1,\"a\":2}}""#,
    r#""1e0005""#,
    r#""1e-1000""#,
    r#""1e-99999999999999999999""#,
    r#""0e1000""#,
    r#""0e99999999999999999999""#,
    r#""-0e99999999999999999999""#,
    r#""0.0e-99999999999999999999""#,
    r#""0.10000000000000000000000000000000000000000000000000000000000000001""#,
    r#""0.00000000000000000000000000000000000000000000000000000000000000001""#,
    "repeated in 1",
    "repeated in 127",
    "repeated in 128",
    "repeated in 129",
    "repeated in 255",
    "repeated in 256",
    "repeated in 257",
    "repeated in 511",
    "repeated in 512",
    "repeated in 513",
    "repeated in 1000",
    "repeated in 70000",
];

/// Tokens that land mutations near the codec's boundaries.
const SNIPPETS: &[&str] = &[
    "{",
    "}",
    "[",
    "]",
    ",",
    ":",
    "\"",
    "\\",
    " ",
    "\n",
    "0",
    "1",
    "9",
    "-",
    "+",
    ".",
    "e",
    "E",
    "null",
    "true",
    "false",
    "\\u",
    "\\ud800",
    "\\udc00",
    "\\u0000",
    "\\n",
    "1e999",
    "1e-999",
    "-0",
    "0.5",
    "9007199254740991",
    "9007199254740992",
    "[]",
    "{}",
    "\"a\":",
    "\"a\"",
    "\u{0}",
    "é",
    "雪",
    "\u{1f600}",
    "\u{7f}",
    "\t",
];

fn mutate(random: &mut Random, seed: &[u8]) -> Vec<u8> {
    let mut bytes = seed.to_vec();
    for _ in 0..1 + random.below(3) {
        let at = random.below(bytes.len() + 1);
        match random.below(6) {
            0 if !bytes.is_empty() => {
                let end = (at + 1 + random.below(4)).min(bytes.len());
                bytes.drain(at.min(end)..end);
            }
            1 => bytes.truncate(at),
            2 if !bytes.is_empty() => {
                let end = (at + 1 + random.below(24)).min(bytes.len());
                let copy = bytes[at.min(end)..end].to_vec();
                let to = random.below(bytes.len() + 1);
                bytes.splice(to..to, copy);
            }
            3 if !bytes.is_empty() => {
                let at = at.min(bytes.len() - 1);
                bytes[at] = random.pick(SNIPPETS).as_bytes()[0];
            }
            _ => {
                let snippet = random.pick(SNIPPETS);
                bytes.splice(at..at, snippet.bytes());
            }
        }
    }
    bytes
}

fn number_token(random: &mut Random) -> String {
    let mut token = String::new();
    if random.below(3) == 0 {
        token.push('-');
    }
    let digits = |random: &mut Random, token: &mut String, count: usize, leading: bool| {
        for index in 0..count {
            let low = usize::from(leading && index == 0 && count > 1);
            // Runs of zeros and nines sit next to rounding boundaries.
            let digit = match random.below(4) {
                0 => low,
                1 => 9,
                _ => low + random.below(10 - low),
            };
            token.push(char::from(b'0' + digit as u8));
        }
    };
    let whole = random.length(&[1, 1, 2, 5, 15, 16, 17, 19, 20, 25]);
    digits(random, &mut token, whole, true);
    if random.below(3) != 0 {
        token.push('.');
        let fraction = random.length(&[1, 2, 6, 15, 17, 20, 40, 70]);
        digits(random, &mut token, fraction, false);
    }
    if random.below(3) == 0 {
        token.push(if random.below(2) == 0 { 'e' } else { 'E' });
        token.push_str(random.pick(&["", "+", "-"]));
        let exponent = random.length(&[1, 1, 2, 2, 3, 4]);
        digits(random, &mut token, exponent, false);
    }
    token
}

fn workspace_documents() -> Vec<(String, Vec<u8>)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut found = Vec::new();
    collect(&root, &mut found);
    assert!(
        !found.is_empty(),
        "expected JSON files of the repository under {root:?}"
    );
    found
}

fn collect(path: &Path, found: &mut Vec<(String, Vec<u8>)>) {
    if path.is_dir() {
        let name = path.file_name().and_then(|name| name.to_str());
        if matches!(name, Some("target" | ".git")) {
            return;
        }
        let mut entries: Vec<PathBuf> = fs::read_dir(path)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        entries.sort();
        for entry in entries {
            collect(&entry, found);
        }
    } else if path
        .extension()
        .is_some_and(|extension| extension == "json")
    {
        found.push((path.display().to_string(), fs::read(path).unwrap()));
    }
}

#[test]
fn the_direct_codec_agrees_with_the_reference_on_the_built_in_corpus() {
    let harness = Harness::new();
    let (mut decoding, mut encoding) = (Tally::default(), Tally::default());
    let mut seeds: Vec<(String, Vec<u8>)> = DOCUMENTS
        .iter()
        .map(|document| (format!("{document:?}"), document.as_bytes().to_vec()))
        .collect();
    seeds.extend(workspace_documents());
    for (name, bytes) in &seeds {
        harness.document(name, bytes, &mut decoding, &mut encoding);
    }

    // Containers at, below and beyond every limit the codec has.
    for depth in [1, 2, 126, 127, 128, 129, 200] {
        for (open, close) in [("[", "]"), ("{\"a\":", "}")] {
            let document = format!("{}1{}", open.repeat(depth), close.repeat(depth));
            let name = format!("{open} nested {depth} levels");
            harness.document(&name, document.as_bytes(), &mut decoding, &mut encoding);
        }
        let open = "[".repeat(depth);
        harness.document("unclosed", open.as_bytes(), &mut decoding, &mut encoding);
    }
    for length in [
        0, 1, 127, 128, 129, 255, 256, 257, 511, 512, 513, 1000, 70_000,
    ] {
        let numbers: Vec<String> = (0..length).map(|index| index.to_string()).collect();
        let array = format!("[{}]", numbers.join(","));
        harness.document(
            &format!("array of {length}"),
            array.as_bytes(),
            &mut decoding,
            &mut encoding,
        );
        let nested = format!("[[{0}],{{\"k\":[{0}]}}]", numbers.join(","));
        harness.document(
            &format!("nested array of {length}"),
            nested.as_bytes(),
            &mut decoding,
            &mut encoding,
        );
        let fields: Vec<String> = (0..length)
            .map(|index| format!("\"k{index}\":{index}"))
            .collect();
        let object = format!("{{{}}}", fields.join(","));
        harness.document(
            &format!("object of {length}"),
            object.as_bytes(),
            &mut decoding,
            &mut encoding,
        );
        let repeated = format!("{{{},\"k0\":null}}", fields.join(","));
        harness.document(
            &format!("repeated in {length}"),
            repeated.as_bytes(),
            &mut decoding,
            &mut encoding,
        );
    }

    // Valid documents the direct decoder leaves to the reference: repeated
    // keys, and numbers too unusual to be worth proving equivalent.
    let declined: Vec<&str> = decoding.declined.iter().map(String::as_str).collect();
    assert_eq!(declined, DECLINED);

    let mut random = Random(0x9e37_79b9_7f4a_7c15);
    for _ in 0..20_000 {
        let token = number_token(&mut random);
        harness.document(&token, token.as_bytes(), &mut decoding, &mut encoding);
    }
    for round in 0..40_000 {
        let (name, seed) = &seeds[round % seeds.len()];
        // Mutating a small window keeps most of a large fixture well formed.
        let window = 400.min(seed.len());
        let start = random.below(seed.len() - window + 1);
        let mut bytes = seed[..start].to_vec();
        bytes.extend(mutate(&mut random, &seed[start..start + window]));
        bytes.extend_from_slice(&seed[start + window..]);
        harness.document(
            &format!("mutation {round} of {name}"),
            &bytes,
            &mut decoding,
            &mut encoding,
        );
    }

    // Every prefix of documents with line feeds, nesting and each kind of
    // token: the reference names a different line and column for most.
    for (name, seed) in &seeds {
        if seed.len() > 1_500 || !seed.contains(&b'\n') {
            continue;
        }
        for length in 0..seed.len() {
            harness.document(
                &format!("{length} bytes of {name}"),
                &seed[..length],
                &mut decoding,
                &mut encoding,
            );
        }
    }

    decoding.assert_agreement("decode");
    encoding.assert_agreement("encode");
    assert!(decoding.identical > 20_000, "{}", decoding.identical);
    assert!(decoding.rejected > 5_000, "{}", decoding.rejected);
    // The rest fail in the document's first token or are left whole to the
    // reference parser.
    assert!(decoding.resumed > 15_000, "{}", decoding.resumed);
    assert!(encoding.declined.is_empty(), "{:?}", encoding.declined);
}

#[test]
fn the_direct_codec_agrees_with_the_reference_on_external_documents() {
    let Some(corpus) = std::env::var_os("FINO_JSON_CORPUS") else {
        println!("FINO_JSON_CORPUS is not set: no external documents compared");
        return;
    };
    let harness = Harness::new();
    let (mut decoding, mut encoding) = (Tally::default(), Tally::default());
    let mut found = Vec::new();
    for path in std::env::split_paths(&corpus) {
        collect(&path, &mut found);
    }
    assert!(!found.is_empty(), "FINO_JSON_CORPUS names no .json files");
    for (name, bytes) in &found {
        harness.document(name, bytes, &mut decoding, &mut encoding);
    }
    println!("external documents: {} files", found.len());
    for name in &decoding.declined {
        println!("declined to the reference: {name}");
    }
    decoding.assert_agreement("decode");
    encoding.assert_agreement("encode");
}

#[test]
fn a_document_that_fails_at_its_end_is_not_parsed_twice() {
    let harness = Harness::new();
    let row =
        "{\"id\": 7, \"tags\": [\"a\", [], {}],\n \"name\": \"n\\u00e9\", \"score\": 1.5e3},\n";
    let rows = row.repeat(20_000);
    // What follows the rows, and how many bytes the reference parser may read
    // to name the error: the opening that stands in for the rows, then the
    // item that fails.
    for (ending, bound) in [
        ("{}}", 16),
        ("{}", 16),
        ("{\"last\": [1, 2, {\"deep\": tru}]}]", 48),
        ("[[[[\"unterminated]]]]]", 48),
        ("1] trailing", 16),
        ("\"\\ud800\"]", 24),
        ("01]", 16),
        ("", 16),
    ] {
        let document = format!("[\n{rows}{ending}");
        let decode::Outcome::Declined(Some(resume)) =
            direct_outcome(&harness.lua, document.as_bytes())
        else {
            panic!("{ending:?}: expected a resume point");
        };
        let read = resume.opening.len() + document.len() - resume.at;
        assert!(
            read <= bound,
            "{ending:?}: the reference parser reads {read} bytes"
        );
        let reference = reference_decode(&harness.lua, &document).unwrap_err();
        let resumed = resumed_error(&document, &resume).expect(ending);
        assert_eq!(
            Error::runtime(resumed).to_string(),
            reference.to_string(),
            "{ending:?}"
        );
        let public = harness
            .decode
            .call::<Value>(document.as_str())
            .unwrap_err()
            .to_string();
        assert!(
            public.starts_with(&reference.to_string()),
            "{ending:?}: {public}"
        );
        assert!(reference.to_string().contains(" at line 40"), "{reference}");
    }

    // A valid document that the direct path leaves to the reference parser
    // has no resume point, so nothing of it is parsed a third time.
    for document in [
        "[1, {\"a\": 1, \"a\": 2}]",
        "[1, 1e1000]",
        "[1, 12345678901234567890]",
    ] {
        assert!(matches!(
            direct_outcome(&harness.lua, document.as_bytes()),
            decode::Outcome::Declined(None)
        ));
    }
}

/// Luau expressions whose values exercise the encoder beyond what a decoded
/// document can contain.
const VALUES: &[&str] = &[
    "nil",
    "true",
    "false",
    "json.null",
    "0",
    "-0",
    "1",
    "-1",
    "0.5",
    "-0.5",
    "1e15",
    "1e16",
    "1e21",
    "1e22",
    "123456789012",
    "9007199254740991",
    "-9007199254740991",
    "9007199254740992",
    "-9007199254740992",
    "9007199254740991.5",
    "4503599627370496.5",
    "2^53",
    "2^63",
    "2^64",
    "-2^63",
    "1e300",
    "1e-300",
    "5e-324",
    "1.7976931348623157e308",
    "0.1",
    "0.2",
    "0.1 + 0.2",
    "1/3",
    "100 / 3",
    "1e-7",
    "1.5e-7",
    "123456.789e3",
    "0/0",
    "1/0",
    "-1/0",
    "math.pi",
    "''",
    "'plain'",
    "'quote\" backslash\\\\ slash/'",
    "'\\0\\1\\2\\3\\4\\5\\6\\7\\8\\9\\10\\11\\12\\13\\14\\15\\16\\17\\18\\19\\20\\21\\22\\23\\24\\25\\26\\27\\28\\29\\30\\31 \\127'",
    "'h\\u{e9}\\u{96ea}\\u{1f600}\\u{2028}\\u{2029}'",
    "'\\xff'",
    "'ok\\xc3'",
    "'\\xed\\xa0\\x80'",
    "'\\xf4\\x90\\x80\\x80'",
    "'\\xc0\\x80'",
    "string.rep('a', 1000)",
    "string.rep('\\n', 1000)",
    "{}",
    "json.array()",
    "json.array({})",
    "json.array({1, 2, 3})",
    "{1, 2, 3}",
    "{'a', 'b'}",
    "{json.null, json.null}",
    "{1, nil, 3}",
    "{nil, 2}",
    "{[1] = 1, [3] = 3}",
    "{[0] = 0}",
    "{[0] = 0, 1}",
    "{[-1] = 1}",
    "{[1.5] = 1}",
    "{[2] = 2}",
    "{[2^53] = 1}",
    "{[2^63] = 1}",
    "{[1e300] = 1}",
    "{[1/0] = 1}",
    "{[true] = 1}",
    "{[json.null] = 1}",
    "{[{}] = 1}",
    "{a = 1}",
    "{a = 1, b = 2, c = 3}",
    "{a = 1, 2}",
    "{1, a = 2}",
    "{1, 2, a = 3}",
    "{['\\xff'] = 1}",
    "{a = '\\xff'}",
    "{['1'] = 1}",
    "{['1'] = 1, 2}",
    "{[''] = 1}",
    "{['k\\n\"\\0'] = {['\\u{e9}'] = json.null}}",
    "{a = {}, b = json.array(), c = {1}, d = {x = {y = {z = {}}}}}",
    "{{}, {{}}, {{{}}}}",
    "{print}",
    "{a = print}",
    "print",
    "coroutine.create(print)",
    "vector.create(1, 2, 3)",
    "buffer.create(4)",
    "newproxy(true)",
    "{0/0}",
    "{a = 1/0}",
    "{1, 2, 2^53}",
    "(function() local t = {} t[3] = 3 t[2] = 2 t[1] = 1 return t end)()",
    "(function() local t = {} t[2] = 2 t[1] = 1 t[4] = 4 return t end)()",
    "(function() local t = {} t[2] = 'b' t.a = 1 return t end)()",
    "(function() local t = {} for i = 300, 1, -1 do t[i] = i end return t end)()",
    "(function() local t = {} for i = 1, 300 do t[i] = i end t[150] = nil return t end)()",
    "(function() local t = {} for i = 1, 300 do t[i] = i end t[300] = nil t[299] = nil return t end)()",
    "(function() local t = {} for i = 1, 300 do t[i] = i end t.extra = 1 return t end)()",
    "(function() local t = table.create(8) t[1] = 1 return t end)()",
    "(function() local t = table.create(8) t[2] = 1 return t end)()",
    "(function() local t = {1, 2, 3} t[1] = nil return t end)()",
    "(function() local t = {1, 2, 3} t[3] = nil return t end)()",
    "(function() local t = {1, 2, 3} t[1] = nil t[2] = nil t[3] = nil return t end)()",
    "(function() local t = {a = 1} t.a = nil return t end)()",
    "(function() local t = json.array({1}) t[1] = nil return t end)()",
    "(function() local t = json.array() t.a = 1 return t end)()",
    "(function() local t = json.array({1}) t.a = 1 return t end)()",
    "(function() local t = json.array() t[2] = 1 return t end)()",
    "(function() local t = json.decode('[]') t[1] = 'x' return t end)()",
    "(function() local t = json.decode('[1,2]') t[1] = nil t[2] = nil return {t, t} end)()",
    "(function() local t = {} t.self = t return t end)()",
    "(function() local t = {} t[1] = t return t end)()",
    "(function() local a, b = {}, {} a.b = b b.a = a return a end)()",
    "(function() local shared = {1, 2} return {shared, shared, a = nil} end)()",
    "(function() local shared = {x = 1} return {a = shared, b = shared} end)()",
    "(function() local t = setmetatable({1, 2}, {__index = function() return 9 end}) return t end)()",
    "(function() local t = setmetatable({}, {__index = {a = 1}, __len = function() return 5 end}) return t end)()",
    "(function() local t = setmetatable({a = 1}, {__iter = function() return next, {b = 2} end}) return t end)()",
    // The order of the keys: prefixes, ties in the first eight bytes, zero
    // bytes, escapes, text beyond ASCII and nested objects.
    "{b = 1, a = 2, B = 3, [''] = 4, ab = 5, aa = 6, ['10'] = 7, ['9'] = 8}",
    "{prefix_9 = 1, prefix_10 = 2, prefix_ = 3, prefix = 4, ['prefix_1\\0'] = 5, prefix_1 = 6}",
    "{['a\\0'] = 1, a = 2, ['a\\0\\0'] = 3, ['\\0'] = 4, [''] = 5}",
    "{['\\n'] = 1, [' '] = 2, ['\"'] = 3, ['#'] = 4, ['\\\\'] = 5, [']'] = 6}",
    "{['\\u{e9}'] = 1, z = 2, ['\\u{ff5e}'] = 3, ['\\u{1f600}'] = 4}",
    "{z = {b = {d = 1, c = 2}, a = {{y = 1, x = 2}}}, y = {}}",
    "(function() local t = {a = 1, b = 2, c = 3} t.b = nil t.d = 4 return t end)()",
    // More fields than stay on the stack, above and below other levels.
    "(function() local function object(depth) local t = {} for i = 1, 40 do t['f' .. i] = i end if depth > 0 then t.f0 = {{object(depth - 1)}} t.f99 = t.f0 end return t end return object(5) end)()",
    "(function() local t = nest(80) for _ = 1, 40 do t = {b = 1, a = t, c = 2, d = 3, e = 4, f = 5, g = 6, h = 7, i = 8} end return t end)()",
    "(function() local t = {} for i = 1, 16 do t['f' .. i] = {[3] = i, [2] = {}, [1] = {b = i, a = i}} end return t end)()",
    "(function() local t = {} for i = 1, 100000 do t['key' .. i] = i end t.a = t return t end)()",
    "nest(1)",
    "nest(126)",
    "nest(127)",
    "nest(128)",
    "nest(500)",
    "nest_object(126)",
    "nest_object(127)",
    "nest_object(128)",
    "(function() local t = nest(127) local leaf = t for _ = 1, 126 do leaf = leaf[1] end leaf[1] = print return t end)()",
    "(function() local t = table.create(70000) for i = 1, 70000 do t[i] = i % 7 == 0 and json.null or i / 4 end return t end)()",
    "(function() local t = {} for i = 1, 5000 do t['key' .. i] = {i, tostring(i), i % 2 == 0} end return t end)()",
];

const PRELUDE: &str = r#"
local json = ...
local function nest(depth)
    local value = {}
    for _ = 2, depth do value = {value} end
    return value
end
local function nest_object(depth)
    local value = {}
    for _ = 2, depth do value = {a = value} end
    return value
end
"#;

#[test]
fn the_direct_encoder_agrees_with_the_reference_on_luau_values() {
    let harness = Harness::new();
    let mut tally = Tally::default();
    let exports = module(&harness.lua).unwrap();
    for expression in VALUES {
        let value: Value = harness
            .lua
            .load(format!("{PRELUDE} return {expression}"))
            .call(&exports)
            .unwrap();
        harness.value(expression, &value, &mut tally);
    }
    tally.assert_agreement("encode");
    // The encoder handles every value the reference accepts.
    assert!(tally.declined.is_empty(), "{:?}", tally.declined);
    assert!(tally.identical > 60, "{}", tally.identical);
    assert!(tally.rejected > 40, "{}", tally.rejected);
}

#[test]
fn the_reference_encoder_bounds_the_keys_it_copies() {
    let harness = Harness::new();
    let encode = |source: String| {
        let value: Value = harness.lua.load(source).eval().unwrap();
        reference_encode(&harness.lua, value)
    };
    // Every level has a key of 15 MiB that sorts after the one that leads
    // down. Copying the keys of all levels would reach the function.
    let error = encode(
        "local key = string.rep('k', 15 * 1024 * 1024)
        local value = {a = print}
        for _ = 1, 100 do value = {a = value, [key] = 1} end
        return value"
            .to_owned(),
    )
    .unwrap_err();
    assert_eq!(
        error.to_string(),
        "runtime error: json.encode: encoded document exceeds 16 MiB"
    );

    // The bound rejects nothing that fits: `{"k":1}` with a longer key.
    let full = |length: usize| format!("return {{[string.rep('k', {length})] = 1}}");
    assert_eq!(encode(full(MAX_BYTES - 6)).unwrap().len(), MAX_BYTES);
    assert!(encode(full(MAX_BYTES - 5)).is_err());
}

#[test]
fn decoded_tables_use_the_memory_the_reference_tables_use() {
    let numbers: Vec<String> = (0..5000).map(|index| format!("{index}.5")).collect();
    let fields: Vec<String> = (0..700)
        .map(|index| format!("\"k{index}\":[{index},\"v\"]"))
        .collect();
    let document = format!(
        "{{\"n\":[{}],\"o\":{{{}}}}}",
        numbers.join(","),
        fields.join(",")
    );
    let measure = |direct: bool| {
        let lua = Lua::new();
        let value = if direct {
            direct_decode(&lua, document.as_bytes()).unwrap()
        } else {
            reference_decode(&lua, &document).unwrap()
        };
        lua.gc_collect().unwrap();
        lua.gc_collect().unwrap();
        let used = lua.used_memory();
        drop(value);
        used
    };
    // The direct path leaves the Luau stack a few kilobytes larger. An array
    // kept at a doubled capacity would cost tens of kilobytes here.
    let (direct, reference) = (measure(true), measure(false));
    assert!(direct.abs_diff(reference) < 4096, "{direct} != {reference}");
}

#[test]
fn a_quotient_from_a_reciprocal_is_the_correctly_rounded_one() {
    let mut random = Random(0x1234_5678_9abc_def0);
    let (mut settled, mut open) = (0, 0);
    let mut check = |mantissa: u64, power: usize| {
        let expected: f64 = format!("{mantissa}e-{power}").parse().unwrap();
        match decode::quotient(mantissa, power) {
            Some(quotient) => {
                assert_eq!(
                    quotient.to_bits(),
                    expected.to_bits(),
                    "{mantissa}e-{power}"
                );
                settled += 1;
            }
            None => open += 1,
        }
    };
    const LEAST: u64 = (1 << 53) + 1;
    const MOST: u64 = 9_999_999_999_999_999_999;
    for power in 1..=18 {
        for step in 0..1000 {
            check(LEAST + step, power);
            check(MOST - step, power);
        }
        for _ in 0..10_000 {
            check(LEAST + random.next() % (MOST - LEAST), power);
        }
        // Mantissas next to a value halfway between two doubles.
        for _ in 0..10_000 {
            let double = (LEAST + random.next() % (MOST - LEAST)) as f64 / 10f64.powi(power as i32);
            let (bits, exponent) = (
                double.to_bits() & ((1 << 52) - 1) | 1 << 52,
                double.to_bits() >> 52,
            );
            let halfway = u128::from(2 * bits + 1) * 10u128.pow(power as u32);
            let shift = 1023 + 53 - exponent as i32;
            let near = if shift >= 0 {
                halfway >> shift
            } else {
                continue;
            };
            for mantissa in near.saturating_sub(1)..=near + 2 {
                if let Ok(mantissa) = u64::try_from(mantissa)
                    && (LEAST..=MOST).contains(&mantissa)
                {
                    check(mantissa, power);
                }
            }
        }
    }
    // Most values next to a halfway point stay open, and few others do.
    assert!(settled > 300_000 && open > 100_000, "{settled}, {open}");
}

#[test]
fn a_mark_stays_with_its_table_and_with_no_other() {
    let lua = Lua::new();
    let exports = module(&lua).unwrap();
    let check: Function = lua
        .load(
            r#"
            local json = ...
            local kept = json.decode("[[], [1], {}]")
            local made = json.array()
            kept[2][1] = nil
            for round = 1, 200 do
                -- Marked tables die, and plain ones take their place.
                json.decode("[" .. string.rep("[1],", 500) .. "[]]")
                for _ = 1, 500 do
                    assert(json.encode({}) == "{}")
                end
                if round % 20 == 0 then
                    collectgarbage("collect")
                end
                assert(json.encode(kept) == "[[],[],{}]")
                assert(json.encode(made) == "[]")
            end
            assert(json.is_array(made) and not json.is_array({}))
            assert(json.encode(table.clone(made)) == "{}")
            table.freeze(made)
            assert(json.is_array(made))
            "#,
        )
        .into_function()
        .unwrap();
    check.call::<()>(exports).unwrap();
}

#[test]
fn running_out_of_memory_part_of_the_way_keeps_earlier_marks() {
    let lua = Lua::new();
    let exports = module(&lua).unwrap();
    let decode: Function = exports.raw_get("decode").unwrap();
    let encode: Function = exports.raw_get("encode").unwrap();
    let document = format!("[{}[]]", "[1],".repeat(20_000));
    let kept: Table = decode.call(document.as_str()).unwrap();
    let emptied = |row: Table| {
        row.raw_set(1, Value::Nil).unwrap();
        encode.call::<String>(row).unwrap()
    };
    assert_eq!(emptied(kept.raw_get(1).unwrap()), "[]");

    // Each limit stops the decoder somewhere else, or not at all.
    let mut failures = 0;
    for headroom in (0..40).map(|step| step * 48 * 1024) {
        lua.gc_collect().unwrap();
        lua.set_memory_limit(lua.used_memory() + headroom).unwrap();
        let result = decode.call::<Table>(document.as_str());
        lua.set_memory_limit(0).unwrap();
        match result {
            Ok(rows) => assert_eq!(emptied(rows.raw_get(20_000).unwrap()), "[]"),
            Err(error) => {
                assert!(error.to_string().contains("not enough memory"), "{error}");
                failures += 1;
            }
        }
        let index = 2 + headroom / 1024;
        assert_eq!(emptied(kept.raw_get(index).unwrap()), "[]", "{headroom}");
        assert_eq!(
            encode.call::<String>(lua.create_table().unwrap()).unwrap(),
            "{}"
        );
    }
    assert!(failures > 10, "{failures}");
    assert_eq!(
        encode
            .call::<String>(kept.raw_get::<Table>(20_001).unwrap())
            .unwrap(),
        "[]"
    );
    let rows: Table = decode.call(document.as_str()).unwrap();
    assert_eq!(rows.raw_len(), 20_001);
}
