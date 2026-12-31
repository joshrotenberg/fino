use std::{fs, io, path::Path, process::Command};

use fino::mlua::{Function, Lua, Table, Value};

#[cfg(any(
    all(target_os = "macos", target_arch = "aarch64"),
    all(target_os = "linux", target_pointer_width = "64"),
    windows,
))]
#[path = "support/relocation.rs"]
mod relocation;

/// `print` in a file run writes CRLF on Windows, like Luau's native print
/// (#213). Compare against LF there. `-i` and `-e` runs write LF everywhere,
/// so compare their output exactly.
fn lf(stdout: &[u8]) -> Vec<u8> {
    if cfg!(windows) {
        String::from_utf8_lossy(stdout)
            .replace("\r\n", "\n")
            .into_bytes()
    } else {
        stdout.to_vec()
    }
}

const SCRIPT: &str = r#"--!strict
local json = require("@fino/json")
return {
    json = json,
    main = function()
        print(json.encode(json.array()))
        print(json.encode(json.decode("{}")))
        print(json.encode(json.decode("[null,{},[],false]")))
    end,
}
"#;

const STDOUT: &[u8] = b"[]\n{}\n[null,{},[],false]\n";

fn app(dir: &Path, args: &[&str]) -> io::Result<std::process::Output> {
    Command::new(env!("CARGO_BIN_EXE_fino"))
        .current_dir(dir)
        .args(args)
        .output()
}

#[test]
fn the_checker_and_cli_resolve_json() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let entry = dir.path().join("entry.luau");
    fs::write(&entry, SCRIPT)?;
    let checked = app(dir.path(), &["check", "entry.luau"])?;
    assert!(checked.status.success(), "{checked:?}");
    assert!(checked.stderr.is_empty(), "{checked:?}");
    let output = app(dir.path(), &["entry.luau"])?;
    assert!(output.status.success(), "{output:?}");
    assert_eq!(lf(&output.stdout), STDOUT);

    fs::write(
        &entry,
        SCRIPT.replace(r#"json.decode("{}")"#, "json.decode(12)"),
    )?;
    let rejected = app(dir.path(), &["check", "entry.luau"])?;
    assert!(!rejected.status.success(), "{rejected:?}");
    let diagnostic = String::from_utf8_lossy(&rejected.stderr);
    assert!(
        diagnostic.contains("json.decode(12)") && diagnostic.contains("string"),
        "{diagnostic}"
    );
    Ok(())
}

#[test]
fn an_embedded_vm_round_trips_json_shapes_without_host_setup() -> fino::mlua::Result<()> {
    let dir = tempfile::tempdir()?;
    let entry = dir.path().join("entry.luau");
    fs::write(&entry, SCRIPT)?;
    let lua = Lua::new();
    let exports = fino::load_module(&lua, &entry)?;
    let json: Table = exports.raw_get("json")?;
    let encode: Function = json.raw_get("encode")?;
    let decode: Function = json.raw_get("decode")?;
    let array: Function = json.raw_get("array")?;
    let null: Value = json.raw_get("null")?;
    assert!(null.is_null());
    assert_ne!(null, Value::Nil);

    for source in [
        "{}",
        "[]",
        "[null,{},[],false]",
        "null",
        "false",
        r#""hé\u0000雪""#,
        "9007199254740991",
        "-9007199254740991",
    ] {
        let decoded: Value = decode.call(source)?;
        let encoded: String = encode.call(decoded)?;
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&encoded).unwrap(),
            serde_json::from_str::<serde_json::Value>(source).unwrap(),
        );
    }

    // Converting the significand to f64 before applying the exponent would
    // round this to 9007199254740992 and incorrectly reject it.
    let rounded: Value = decode.call("90071992547409912e-1")?;
    assert_eq!(encode.call::<String>(rounded)?, "9007199254740991");

    let empty: Table = decode.call("[]")?;
    assert!(empty.metatable().is_none());
    empty.raw_set(1, null.clone())?;
    assert_eq!(encode.call::<String>(&empty)?, "[null]");
    empty.raw_set(1, Value::Nil)?;
    assert_eq!(encode.call::<String>(&empty)?, "[]");

    let original = lua.create_table()?;
    let row = lua.create_table_from([("name", "tea")])?;
    original.raw_set(1, &row)?;
    let copy: Table = array.call(&original)?;
    assert_ne!(copy, original);
    assert_eq!(copy.raw_get::<Table>(1)?, row);
    copy.raw_set(1, Value::Nil)?;
    assert_eq!(original.raw_len(), 1);
    assert_eq!(encode.call::<String>(copy)?, "[]");

    let object: Table = decode.call(r#"{"value":0,"value":null}"#)?;
    assert_eq!(object.raw_get::<Value>("value")?, null);
    assert_eq!(encode.call::<String>(object)?, r#"{"value":null}"#);
    Ok(())
}

#[test]
fn malformed_or_unsupported_values_are_reported() -> fino::mlua::Result<()> {
    let dir = tempfile::tempdir()?;
    let entry = dir.path().join("entry.luau");
    fs::write(&entry, SCRIPT)?;
    let lua = Lua::new();
    let json: Table = fino::load_module(&lua, &entry)?.raw_get("json")?;
    let encode: Function = json.raw_get("encode")?;
    let decode: Function = json.raw_get("decode")?;
    let array: Function = json.raw_get("array")?;

    for source in [
        "9007199254740992",
        "-9007199254740992",
        "9223372036854775808",
        "-9223372036854775809",
        "18446744073709551615",
        "18446744073709551616",
        "[1e20, 100000000000000000000]",
        r#"{"1e20":"\\\"","a":-100000000000000000000}"#,
    ] {
        let error = decode.call::<Value>(source).unwrap_err().to_string();
        assert!(
            error.contains("json.decode: integer exceeds the safe Luau range"),
            "{source}: {error}"
        );
    }

    for invalid in ["[] {}", "[1,]", r#""\ud800""#, "1e400"] {
        assert!(decode.call::<Value>(invalid).is_err(), "{invalid}");
    }
    assert!(decode.call::<Value>(lua.create_string([0xff])?).is_err());
    for invalid in [
        Value::Nil,
        Value::Number(f64::NAN),
        Value::Number(f64::INFINITY),
        Value::Function(lua.create_function(|_, ()| Ok(()))?),
        Value::String(lua.create_string([0xff])?),
    ] {
        assert!(encode.call::<Value>(invalid).is_err());
    }

    let table = lua.create_table()?;
    table.raw_set(2, "two")?;
    assert!(encode.call::<Value>(&table).is_err(), "hole");
    assert!(array.call::<Value>(&table).is_err(), "hole");
    table.raw_set(1, "one")?;
    table.raw_set("extra", true)?;
    assert!(encode.call::<Value>(&table).is_err(), "mixed keys");

    let marked: Table = array.call(())?;
    marked.raw_set("extra", true)?;
    assert!(
        encode.call::<Value>(&marked).is_err(),
        "marked array with string key"
    );
    let cyclic = lua.create_table()?;
    cyclic.raw_set("self", &cyclic)?;
    let error = encode.call::<Value>(&cyclic).unwrap_err().to_string();
    assert!(error.contains("cyclic table"), "{error}");

    let ordinary: Table = lua
        .load(
            r#"local t = {41}
           return setmetatable(t, {__len = error, __index = error, __iter = error})"#,
        )
        .eval()?;
    assert_eq!(encode.call::<String>(&ordinary)?, "[41]");
    let shared = lua.create_sequence_from([&ordinary, &ordinary])?;
    assert_eq!(encode.call::<String>(shared)?, "[[41],[41]]");

    let text = lua.create_string(vec![b'x'; 2 * 1024 * 1024])?;
    let too_large = lua.create_sequence_from((0..9).map(|_| text.clone()))?;
    let error = encode.call::<Value>(too_large).unwrap_err().to_string();
    assert!(error.contains("16 MiB"), "{error}");
    let deep = format!("{}null{}", "[".repeat(127), "]".repeat(127));
    assert_eq!(
        encode.call::<String>(decode.call::<Value>(deep.as_str())?)?,
        deep
    );
    assert!(decode.call::<Value>(format!("[{deep}]")).is_err());
    Ok(())
}

/// A decoded document re-encoded, or the first line of the error.
fn round_trip(
    lua: &Lua,
    decode: &Function,
    encode: &Function,
    source: &[u8],
) -> Result<String, String> {
    let text = lua.create_string(source).unwrap();
    decode
        .call::<Value>(text)
        .and_then(|value| encode.call::<String>(value))
        .map_err(|error| {
            error
                .to_string()
                .lines()
                .next()
                .unwrap_or_default()
                .to_owned()
        })
}

#[test]
fn decoding_keeps_its_results_and_messages_for_edge_documents() -> fino::mlua::Result<()> {
    let dir = tempfile::tempdir()?;
    let entry = dir.path().join("entry.luau");
    fs::write(&entry, SCRIPT)?;
    let lua = Lua::new();
    let json: Table = fino::load_module(&lua, &entry)?.raw_get("json")?;
    let encode: Function = json.raw_get("encode")?;
    let decode: Function = json.raw_get("decode")?;

    let deep_arrays = |depth| format!("{}{}", "[".repeat(depth), "]".repeat(depth));
    let deep_objects = |depth| format!("{}1{}", r#"{"a":"#.repeat(depth), "}".repeat(depth));
    for (source, encoded) in [
        // Numbers.
        ("-0", "0"),
        ("-0.0", "0"),
        ("1E+2", "100"),
        ("1.0", "1"),
        ("5e-324", "5e-324"),
        ("2.2250738585072014e-308", "2.2250738585072014e-308"),
        ("1e-400", "0"),
        ("0.30000000000000004", "0.30000000000000004"),
        ("0.000001", "1e-6"),
        ("123456789012345.6", "123456789012345.6"),
        ("9007199254740991.0", "9007199254740991"),
        ("9007199254740992e-1", "900719925474099.2"),
        ("100000000000000000000e-5", "1000000000000000"),
        // Text.
        (r#""\ud83d\ude00""#, "\"\u{1f600}\""),
        (
            r#""\u00e9\u0000\/\b\f\n\r\t\"\\""#,
            "\"\u{e9}\\u0000/\\b\\f\\n\\r\\t\\\"\\\\\"",
        ),
        ("[\"\u{7f}\", \"\u{2028}\"]", "[\"\u{7f}\",\"\u{2028}\"]"),
        // Whole numbers beyond 2^53 - 1, written as doubles.
        ("1.5e300", "1.5e+300"),
        ("1e21", "1e+21"),
        ("-123E+45", "-1.23e+47"),
        ("9007199254740993.0", "9007199254740992.0"),
        ("[1e19,1.0e20]", "[1e+19,1e+20]"),
        (
            r#"["100000000000000000000",1e20]"#,
            r#"["100000000000000000000",1e+20]"#,
        ),
        // Nesting.
        (deep_arrays(127).as_str(), deep_arrays(127).as_str()),
        (deep_objects(127).as_str(), deep_objects(127).as_str()),
    ] {
        let result = round_trip(&lua, &decode, &encode, source.as_bytes());
        assert_eq!(result.as_deref(), Ok(encoded), "{source}");
    }

    let unsafe_integer = "integer exceeds the safe Luau range";
    for (source, message) in [
        ("123456789012345678", unsafe_integer),
        ("123456789012345678901234567890", unsafe_integer),
        ("1e400", "number out of range at line 1 column 5"),
        ("-1e400", "number out of range at line 1 column 6"),
        ("01", "invalid number at line 1 column 2"),
        ("1.", "EOF while parsing a value at line 1 column 2"),
        (".5", "expected value at line 1 column 1"),
        ("+1", "expected value at line 1 column 1"),
        ("NaN", "expected value at line 1 column 1"),
        ("", "EOF while parsing a value at line 1 column 0"),
        ("[1,]", "trailing comma at line 1 column 4"),
        ("[1 2]", "expected `,` or `]` at line 1 column 4"),
        (r#"{"a" 1}"#, "expected `:` at line 1 column 6"),
        (r#"{"a":1,}"#, "trailing comma at line 1 column 8"),
        ("{1:2}", "key must be a string at line 1 column 2"),
        ("[", "EOF while parsing a list at line 1 column 1"),
        (r#"{"a""#, "EOF while parsing an object at line 1 column 4"),
        (r#""abc"#, "EOF while parsing a string at line 1 column 4"),
        (r#""\x""#, "invalid escape at line 1 column 3"),
        (
            r#""\ud800""#,
            "unexpected end of hex escape at line 1 column 8",
        ),
        (
            r#""\udc00""#,
            "lone leading surrogate in hex escape at line 1 column 7",
        ),
        (
            r#""\ud800\u0041""#,
            "lone leading surrogate in hex escape at line 1 column 13",
        ),
        (
            "\"a\tb\"",
            "control character (\\u0000-\\u001F) found while parsing a string at line 1 column 3",
        ),
        (
            "[\n\"a\nb\"]",
            "control character (\\u0000-\\u001F) found while parsing a string at line 3 column 0",
        ),
        ("[] {}", "trailing characters at line 1 column 4"),
        ("\u{feff}[]", "expected value at line 1 column 1"),
        (
            deep_arrays(128).as_str(),
            "recursion limit exceeded at line 1 column 128",
        ),
        (
            deep_objects(128).as_str(),
            "recursion limit exceeded at line 1 column 636",
        ),
    ] {
        let result = round_trip(&lua, &decode, &encode, source.as_bytes());
        let expected = format!("runtime error: json.decode: {message}");
        assert_eq!(result, Err(expected), "{source}");
    }

    // Ill-formed UTF-8: a stray byte, an encoded surrogate, an overlong
    // form and a code point past U+10FFFF.
    for source in [
        &b"\xff"[..],
        b"\"\xed\xa0\x80\"",
        b"\"\xc0\x80\"",
        b"[\"\xf4\x90\x80\x80\"]",
    ] {
        assert_eq!(
            round_trip(&lua, &decode, &encode, source),
            Err("runtime error: json.decode: document must be valid UTF-8".to_owned()),
            "{source:?}"
        );
    }

    let first: Table = decode.call(r#"{"b":1,"a":2,"b":3}"#)?;
    assert_eq!(first.raw_get::<i64>("b")?, 3);
    assert_eq!(first.pairs::<String, i64>().count(), 2);
    Ok(())
}

#[test]
fn encoding_keeps_its_results_and_messages_for_edge_values() -> fino::mlua::Result<()> {
    let dir = tempfile::tempdir()?;
    let entry = dir.path().join("entry.luau");
    fs::write(&entry, SCRIPT)?;
    let lua = Lua::new();
    let json: Table = fino::load_module(&lua, &entry)?.raw_get("json")?;
    let outcome: Function = lua
        .load(
            r#"local json, source = ...
            local value = loadstring("local json = ...; return " .. source)(json)
            local ok, result = pcall(json.encode, value)
            return if ok then result else "error: " .. string.match(tostring(result), "[^\n]*")"#,
        )
        .into_function()?;
    let nested = |depth: usize| format!("{}{{}}{}", "{".repeat(depth), "}".repeat(depth));
    for (source, expected) in [
        ("2^53 - 1", "9007199254740991"),
        ("-(2^53 - 1)", "-9007199254740991"),
        ("-0", "0"),
        ("1e15 + 0.5", "1000000000000000.5"),
        ("1e-7", "1e-7"),
        ("5e-324", "5e-324"),
        ("0.1 + 0.2", "0.30000000000000004"),
        (
            r#""\0\1\31 \"\\/\127\226\128\168""#,
            "\"\\u0000\\u0001\\u001f \\\"\\\\/\u{7f}\u{2028}\"",
        ),
        ("{{}, json.array(), json.null}", "[{},[],null]"),
        ("{[1] = 1, [2] = 2, [3] = 3}", "[1,2,3]"),
        (
            nested(126).as_str(),
            nested(126)
                .replace('{', "[")
                .replace('}', "]")
                .replacen("[]", "{}", 1)
                .as_str(),
        ),
        ("2^53", "9007199254740992.0"),
        ("-2^63", "-9.223372036854776e+18"),
        (
            "0/0",
            "error: runtime error: json.encode: numbers must be finite",
        ),
        (
            "-math.huge",
            "error: runtime error: json.encode: numbers must be finite",
        ),
        (
            "print",
            "error: runtime error: json.encode: cannot encode function",
        ),
        (
            "{1, nil, 3}",
            "error: runtime error: json.encode: expected a dense array without extra fields",
        ),
        (
            "{1, a = 2}",
            "error: runtime error: json.encode: expected a dense array without extra fields",
        ),
        (
            "{[1.5] = 1}",
            "error: runtime error: json.encode: expected a string key or positive array index",
        ),
        (
            "{[true] = 1}",
            "error: runtime error: json.encode: expected a string key or positive array index",
        ),
        (
            nested(127).as_str(),
            "error: runtime error: json.encode: JSON nesting exceeds 127 levels",
        ),
    ] {
        assert_eq!(
            outcome.call::<String>((&json, source))?,
            expected,
            "{source}"
        );
    }
    Ok(())
}

#[test]
fn encoding_sorts_object_keys_by_their_bytes() -> fino::mlua::Result<()> {
    let dir = tempfile::tempdir()?;
    let entry = dir.path().join("entry.luau");
    fs::write(&entry, SCRIPT)?;
    let lua = Lua::new();
    let json: Table = fino::load_module(&lua, &entry)?.raw_get("json")?;
    let encode: Function = json.raw_get("encode")?;
    for (source, expected) in [
        (
            "{seat = 'a', state = 'held', last_seen = '1m ago', host = 'x', owes = {}}",
            r#"{"host":"x","last_seen":"1m ago","owes":{},"seat":"a","state":"held"}"#,
        ),
        (
            "{b = {{d = 1, c = 2}, {f = {h = 1, g = 2}, e = 3}}, a = 4}",
            r#"{"a":4,"b":[{"c":2,"d":1},{"e":3,"f":{"g":2,"h":1}}]}"#,
        ),
        (
            "{item2 = 1, item10 = 2, item1 = 3, Item = 4, item = 5, [''] = 6}",
            r#"{"":6,"Item":4,"item":5,"item1":3,"item10":2,"item2":1}"#,
        ),
        (
            "{long_prefix_b = 1, long_prefix_a = 2, long_prefix_ = 3}",
            r#"{"long_prefix_":3,"long_prefix_a":2,"long_prefix_b":1}"#,
        ),
        // The bytes of the key count, not those of its escaped text, where
        // the line feed would follow the space as a backslash.
        (
            r"{[' '] = 1, ['\n'] = 2, ['a\0'] = 3, a = 4}",
            r#"{"\n":2," ":1,"a":4,"a\u0000":3}"#,
        ),
        // UTF-16 would put the emoji, a surrogate pair, before U+FF5E.
        (
            "{['\u{1f600}'] = 1, ['\u{ff5e}'] = 2, ['\u{e9}'] = 3, z = 4}",
            "{\"z\":4,\"\u{e9}\":3,\"\u{ff5e}\":2,\"\u{1f600}\":1}",
        ),
    ] {
        let value: Value = lua.load(format!("return {source}")).eval()?;
        assert_eq!(encode.call::<String>(&value)?, expected, "{source}");
        assert_eq!(
            fino::encode_json(&lua, value)?,
            expected.as_bytes(),
            "{source}"
        );
    }

    // Luau's own sort agrees, and the way a table was filled does not matter.
    lua.load(
        r#"local json = ...
        local keys, up, down = {}, {}, {}
        for index = 1, 5000 do
            keys[index] = "key" .. index
            up[keys[index]] = index
        end
        for index = 5000, 1, -1 do down[keys[index]] = index end
        for index = 1, 5000 do down["gone" .. index] = true end
        for index = 1, 5000 do down["gone" .. index] = nil end
        table.sort(keys)
        local parts = {}
        for index, key in keys do parts[index] = `"{key}":{up[key]}` end
        local expected = `\{{table.concat(parts, ",")}}`
        assert(json.encode(up) == expected)
        assert(json.encode(down) == expected)"#,
    )
    .call(&json)
}

#[test]
fn encoding_a_document_again_keeps_no_second_copy() -> fino::mlua::Result<()> {
    const FIELDS: usize = 20;
    const FIELD: usize = 32 * 1024;

    let dir = tempfile::tempdir()?;
    let entry = dir.path().join("entry.luau");
    fs::write(&entry, SCRIPT)?;
    let lua = Lua::new();
    let json: Table = fino::load_module(&lua, &entry)?.raw_get("json")?;
    // A new document in the order that `json.encode` writes.
    let document = lua.create_function(|lua, round: usize| {
        let fields: Vec<_> = (0..FIELDS)
            .map(|field| {
                format!(
                    "\"f{field:02}\":\"{round:04}{field:04}{}\"",
                    "x".repeat(FIELD)
                )
            })
            .collect();
        lua.create_string(format!("{{{}}}", fields.join(",")))
    })?;
    let live = lua.create_function(|lua, ()| {
        lua.gc_collect()?;
        lua.gc_collect()?;
        Ok(lua.used_memory())
    })?;
    let grown: usize = lua
        .load(
            r#"local json, document, live = ...
            local before, highest = live(), 0
            for round = 1, 8 do
                local text = document(round)
                local value = json.decode(text)
                local encoded = json.encode(value)
                assert(encoded == text)
                highest = math.max(highest, live())
            end
            return highest - before"#,
        )
        .call((&json, document, live))?;
    // The document and its fields, and nothing from the rounds before. A copy
    // of the text or an object that stays reachable adds as much as either.
    let expected = 2 * FIELDS * FIELD;
    assert!(grown < expected + FIELD, "{grown} for {expected}");
    Ok(())
}

#[test]
fn documents_may_fill_the_size_limit_and_no_more() -> fino::mlua::Result<()> {
    const LIMIT: usize = 16 * 1024 * 1024;

    let dir = tempfile::tempdir()?;
    let entry = dir.path().join("entry.luau");
    fs::write(&entry, SCRIPT)?;
    let lua = Lua::new();
    let json: Table = fino::load_module(&lua, &entry)?.raw_get("json")?;
    let encode: Function = json.raw_get("encode")?;
    let decode: Function = json.raw_get("decode")?;

    let quoted = |length: usize| {
        let mut text = vec![b'x'; length];
        text[0] = b'"';
        text[length - 1] = b'"';
        lua.create_string(text)
    };
    let text: fino::mlua::LuaString = decode.call(quoted(LIMIT)?)?;
    assert_eq!(text.as_bytes().len(), LIMIT - 2);
    let encoded: fino::mlua::LuaString = encode.call(&text)?;
    assert_eq!(encoded.as_bytes().len(), LIMIT);
    drop((text, encoded));

    let error = decode.call::<Value>(quoted(LIMIT + 1)?).unwrap_err();
    assert!(
        error
            .to_string()
            .starts_with("runtime error: json.decode: document exceeds 16 MiB"),
        "{error}"
    );
    let longer = lua.create_string(vec![b'x'; LIMIT - 1])?;
    let error = encode.call::<Value>(longer).unwrap_err();
    assert!(
        error
            .to_string()
            .starts_with("runtime error: json.encode: encoded document exceeds 16 MiB"),
        "{error}"
    );

    // Escapes count at their encoded length, and so does whitespace.
    let escaped = lua.create_string(vec![b'\n'; LIMIT / 2])?;
    assert!(encode.call::<Value>(escaped).is_err());
    let mut padded = vec![b' '; LIMIT];
    padded[LIMIT - 2..].copy_from_slice(b"[]");
    let empty: Table = decode.call(lua.create_string(&padded)?)?;
    assert_eq!(encode.call::<String>(empty)?, "[]");
    padded.push(b' ');
    assert!(decode.call::<Value>(lua.create_string(&padded)?).is_err());
    Ok(())
}

#[test]
fn arrays_keep_their_shape_while_other_arrays_are_collected() -> fino::mlua::Result<()> {
    let dir = tempfile::tempdir()?;
    let entry = dir.path().join("entry.luau");
    fs::write(&entry, SCRIPT)?;
    let lua = Lua::new();
    let json: Table = fino::load_module(&lua, &entry)?.raw_get("json")?;
    // Each round decodes a thousand arrays and keeps ten of them, emptied.
    let (round, check): (Function, Function) = lua
        .load(
            r#"local json = ...
            local document = "[" .. string.rep("[1],", 999) .. "[1]]"
            local kept, rounds = {}, 0
            local function round()
                rounds += 1
                for index, row in json.decode(document) do
                    if index % 100 == 0 then
                        row[1] = nil
                        table.insert(kept, row)
                    end
                end
                table.insert(kept, json.array())
            end
            -- New tables reuse the memory of the collected arrays.
            local function check()
                local plain = table.create(2000)
                for index = 1, 2000 do
                    plain[index] = {}
                end
                for _, value in plain do
                    assert(json.encode(value) == "{}" and not json.is_array(value))
                end
                assert(#kept == rounds * 11)
                for _, array in kept do
                    assert(json.encode(array) == "[]" and json.is_array(array))
                end
                local named = kept[#kept - 1]
                named.name = true
                assert(not pcall(json.encode, named))
                named.name = nil
            end
            return round, check"#,
        )
        .call(&json)?;
    for _ in 0..60 {
        round.call::<()>(())?;
        lua.gc_collect()?;
        check.call::<()>(())?;
    }
    Ok(())
}

#[test]
fn json_encode_shape_errors_have_one_runtime_prefix() -> fino::mlua::Result<()> {
    let source = r#"local json = require("@fino/json")
local marked = json.array()
marked[2] = "two"
return json.encode(marked)"#;
    let lua = Lua::new();
    let encode = fino::load_inline(&lua, fino::InlineLanguage::Luau, source)?;
    let (ok, caught, rendered): (bool, Value, String) = lua
        .load("local ok, err = pcall(...); return ok, err, tostring(err)")
        .call(&encode)?;
    assert!(!ok);
    assert!(matches!(caught, Value::Error(_)), "{caught:?}");

    let output = app(Path::new("."), &["-e", source])?;
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    for message in [rendered.as_str(), stderr.as_ref()] {
        assert_eq!(
            message.lines().next(),
            Some("runtime error: json.encode: expected a dense array without extra fields"),
            "{message}"
        );
        assert!(message.contains("stack traceback:"), "{message}");
        assert!(message.contains("<eval>.luau:4:"), "{message}");
    }
    Ok(())
}

#[test]
fn embedded_json_preserves_cancellation_before_validating_input() -> fino::mlua::Result<()> {
    use fino::{InterruptHandle, Interrupted};

    let dir = tempfile::tempdir()?;
    let entry = dir.path().join("entry.luau");
    fs::write(&entry, SCRIPT)?;
    let lua = Lua::new();
    let json: Table = fino::load_module(&lua, &entry)?.raw_get("json")?;
    let interrupt = InterruptHandle::default();
    for (name, invalid) in [
        ("decode", Value::String(lua.create_string([0xff])?)),
        ("decode", Value::Integer(7)),
        ("encode", Value::Table(lua.create_table_from([(2, "two")])?)),
        ("array", Value::Integer(7)),
    ] {
        let function: Function = json.raw_get(name)?;
        let result = interrupt.run(|| {
            assert!(interrupt.request());
            function.call::<Value>(invalid)
        });
        let error = result.unwrap_err();
        assert!(error.downcast_ref::<Interrupted>().is_some(), "{error}");
    }
    Ok(())
}

#[cfg(any(
    all(target_os = "macos", target_arch = "aarch64"),
    all(target_os = "linux", target_pointer_width = "64"),
    windows,
))]
#[test]
fn relocated_bundles_load_json_without_a_companion_module() -> io::Result<()> {
    let build = tempfile::tempdir()?;
    let install = tempfile::tempdir()?;
    let suffix = std::env::consts::EXE_SUFFIX;
    let runner = build.path().join(format!("fino{suffix}"));
    relocation::copy_runner(&runner)?;
    fs::write(build.path().join("entry.luau"), SCRIPT)?;
    let mut apps = Vec::new();
    for (name, options) in [("source", &[][..]), ("bytecode", &["--bytecode"][..])] {
        let name = format!("{name}{suffix}");
        let packed = Command::new(&runner)
            .current_dir(build.path())
            .env("PATH", "")
            .arg("build")
            .args(options)
            .args(["entry.luau", "-o", &name])
            .output()?;
        assert!(packed.status.success(), "{packed:?}");
        let app = install.path().join(&name);
        fs::rename(build.path().join(&name), &app)?;
        apps.push(app);
    }
    build.close()?;
    for app in apps {
        let output = Command::new(app)
            .current_dir(install.path())
            .env("PATH", "")
            .output()?;
        assert!(output.status.success(), "{output:?}");
        assert!(output.stderr.is_empty(), "{output:?}");
        assert_eq!(lf(&output.stdout), STDOUT);
    }
    Ok(())
}

#[test]
fn rust_callers_get_the_same_limits_on_integers() -> fino::mlua::Result<()> {
    let lua = Lua::new();
    let unsafe_integer = "integer exceeds the safe Luau range";
    // Parsed JSON without its text no longer tells 1e20 from an integer.
    for source in ["9007199254740992", "100000000000000000000", "1e20", "1e300"] {
        let parsed = serde_json::from_str(source).unwrap();
        let error = fino::json_to_luau(&lua, parsed).unwrap_err().to_string();
        assert!(error.contains(unsafe_integer), "{source}: {error}");
    }
    for source in ["9007199254740991", "1e18"] {
        let parsed: serde_json::Value = serde_json::from_str(source).unwrap();
        let expected = parsed.as_f64();
        let value = fino::json_to_luau(&lua, parsed)?;
        assert_eq!(value.as_f64(), expected, "{source}");
    }
    let error = fino::encode_json(&lua, Value::Integer((1 << 53) + 1)).unwrap_err();
    assert!(error.to_string().contains(unsafe_integer), "{error}");
    assert_eq!(
        fino::encode_json(&lua, Value::Integer(1 << 53))?,
        b"9007199254740992.0"
    );
    Ok(())
}
