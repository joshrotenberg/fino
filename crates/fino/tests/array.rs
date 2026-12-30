use std::{cell::Cell, fs, io, process::Command, rc::Rc};

use fino::mlua::{Error, Function, Lua, Table, Value};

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
local array = require("@fino/array")
local function price(row: {price: number}): number
    return row.price
end
local function atLeastTen(row: {price: number}): boolean
    return row.price >= 10
end
return {
    map = array.map,
    filter = array.filter,
    main = function()
        local rows = {{price = 5}, {price = 12}, {price = 20}}
        local selected = array.filter(atLeastTen, rows)
        local prices = array.map(price, selected)
        assert(rawequal(rows[2], selected[1]))
        print(prices[1] + prices[2])
    end,
}
"#;

#[test]
fn checker_infers_callback_and_result_types_and_cli_uses_the_shipped_module() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let entry = dir.path().join("entry.luau");
    fs::write(&entry, SCRIPT)?;
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_fino"))
            .current_dir(dir.path())
            .args(args)
            .output()
    };
    let checked = run(&["check", "entry.luau"])?;
    assert!(checked.status.success(), "{checked:?}");
    assert!(checked.stderr.is_empty(), "{checked:?}");

    let cli = run(&["entry.luau"])?;
    assert!(cli.status.success(), "{cli:?}");
    assert_eq!(lf(&cli.stdout), b"32\n");
    for (original, bad, evidence) in [
        (
            "array.map(price, selected)",
            "array.map(price, {\"wrong\"})",
            "{ price: number }",
        ),
        ("prices[1] + prices[2]", "string.upper(prices[1])", "number"),
        (
            "array.filter(atLeastTen, rows)",
            "array.filter(atLeastTen, {false})",
            "boolean",
        ),
        (
            "array.filter(atLeastTen, rows)",
            "array.filter(atLeastTen, \"abc\")",
            "string",
        ),
    ] {
        fs::write(&entry, SCRIPT.replace(original, bad))?;
        let rejected = run(&["check", "entry.luau"])?;
        assert!(!rejected.status.success(), "{rejected:?}");
        let diagnostic = String::from_utf8_lossy(&rejected.stderr);
        assert!(
            diagnostic.contains(bad) && diagnostic.contains(evidence),
            "{diagnostic}"
        );
    }
    Ok(())
}

#[test]
fn embedded_arrays_preserve_order_and_row_identity() -> fino::mlua::Result<()> {
    let dir = tempfile::tempdir()?;
    let entry = dir.path().join("entry.luau");
    fs::write(&entry, SCRIPT)?;
    let lua = Lua::new();
    let exports = fino::load_module(&lua, &entry)?;
    let map: Function = exports.raw_get("map")?;
    let filter: Function = exports.raw_get("filter")?;
    let low = lua.create_table_from([("price", 5)])?;
    let medium = lua.create_table_from([("price", 12)])?;
    let high = lua.create_table_from([("price", 20)])?;
    let highest = lua.create_table_from([("price", 30)])?;
    let rows = lua.create_sequence_from([&low, &medium, &high, &highest])?;
    rows.set_metatable(Some(
        lua.load(r#"return {__len = function() error("unexpected __len") end}"#)
            .eval()?,
    ))?;
    rows.set_readonly(true);

    let visited = lua.create_table()?;
    let record = visited.clone();
    let identity = lua.create_function(move |_, row: Table| {
        record.raw_set(record.raw_len() + 1, row.raw_get::<u32>("price")?)?;
        Ok((row, "extra return"))
    })?;
    let mapped: Table = map.call((&identity, &rows))?;
    assert_ne!(mapped, rows);
    assert_eq!(mapped.raw_len(), 4);
    assert_eq!(
        visited
            .sequence_values::<u32>()
            .collect::<fino::mlua::Result<Vec<_>>>()?,
        [5, 12, 20, 30]
    );
    for (i, row) in [(1, &low), (2, &medium), (3, &high), (4, &highest)] {
        assert_eq!(&mapped.raw_get::<Table>(i)?, row);
    }

    let visited = lua.create_table()?;
    let record = visited.clone();
    let pred = lua.create_function(move |_, row: Table| {
        let price = row.raw_get::<u32>("price")?;
        record.raw_set(record.raw_len() + 1, price)?;
        // Only the first result counts, and 0 is truthy in Luau.
        Ok(match price {
            5 => (Value::Nil, true),
            12 => (Value::Integer(0), false),
            20 => (Value::Boolean(true), false),
            _ => (Value::Boolean(false), true),
        })
    })?;
    let filtered: Table = filter.call((&pred, &rows))?;
    assert_ne!(filtered, rows);
    assert_eq!(filtered.raw_len(), 2);
    assert_eq!(
        visited
            .sequence_values::<u32>()
            .collect::<fino::mlua::Result<Vec<_>>>()?,
        [5, 12, 20, 30]
    );
    assert_eq!(filtered.raw_get::<Table>(1)?, medium);
    assert_eq!(filtered.raw_get::<Table>(2)?, high);
    filtered.raw_get::<Table>(2)?.raw_set("price", 25)?;
    assert_eq!(rows.raw_get::<Table>(3)?.raw_get::<u32>("price")?, 25);

    let empty = lua.create_table()?;
    let mapped_empty: Table = map.call((&identity, &empty))?;
    let filtered_empty: Table = filter.call((&pred, &empty))?;
    assert_ne!(mapped_empty, empty);
    assert_ne!(filtered_empty, empty);
    assert_ne!(mapped_empty, filtered_empty);
    assert_eq!(mapped_empty.raw_len(), 0);
    assert_eq!(filtered_empty.raw_len(), 0);

    let map_false = lua.create_function(|_, _: Value| Ok(false))?;
    let false_values: Table = map.call((map_false, &rows))?;
    assert_eq!(false_values.raw_len(), 4);
    assert_eq!(false_values.raw_get::<Value>(1)?, Value::Boolean(false));

    let called = Rc::new(Cell::new(false));
    let record = called.clone();
    let nil = lua.create_function(move |_, _: Value| {
        record.set(true);
        Ok(Value::Nil)
    })?;
    let error = map.call::<Table>((&nil, "text")).unwrap_err().to_string();
    assert!(!called.get());
    assert!(
        error.contains("array.map second argument must be a table, got string"),
        "{error}"
    );

    let error = map.call::<Table>((nil, &rows)).unwrap_err().to_string();
    assert!(called.get());
    assert!(error.contains("array.map callback returned nil"), "{error}");

    let fail =
        lua.create_function(|_, _: Value| Err::<Value, _>(Error::runtime("callback error")))?;
    for helper in [&map, &filter] {
        let error = helper
            .call::<Table>((&fail, &rows))
            .unwrap_err()
            .to_string();
        assert!(error.contains("callback error"), "{error}");
    }
    Ok(())
}

const GROUP_AND_SORT: &str = r#"--!strict
local array = require("@fino/array")
type Row = {label: string, price: number}
local function label(row: Row): string
    return row.label
end
local function before(a: Row, b: Row): boolean
    return a.price < b.price
end
return {
    group_by = array.group_by,
    sort = array.sort,
    main = function()
        local rows = {{label = "tea", price = 7}, {label = "coffee", price = 4}, {label = "tea", price = 2}}
        local grouped = array.group_by(label, rows)
        local sorted = array.sort(before, rows)
        assert(rawequal(grouped.tea[2], sorted[1]))
        print(grouped.tea[1].price + sorted[1].price)
    end,
}
"#;

#[test]
fn checker_infers_group_keys_and_sort_element_types() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let entry = dir.path().join("entry.luau");
    fs::write(&entry, GROUP_AND_SORT)?;
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_fino"))
            .current_dir(dir.path())
            .args(args)
            .output()
    };
    let checked = run(&["check", "entry.luau"])?;
    assert!(checked.status.success(), "{checked:?}");
    assert!(checked.stderr.is_empty(), "{checked:?}");
    let cli = run(&["entry.luau"])?;
    assert!(cli.status.success(), "{cli:?}");
    assert_eq!(lf(&cli.stdout), b"9\n");

    for (original, bad, evidence) in [
        (
            "array.group_by(label, rows)",
            "array.group_by(label, {false})",
            "boolean",
        ),
        (
            "array.group_by(label, rows)",
            "array.group_by(label, \"abc\")",
            "string",
        ),
        (
            "array.sort(before, rows)",
            "array.sort(before, {1, 2})",
            "number",
        ),
        (
            "array.sort(before, rows)",
            "array.sort(before, \"abc\")",
            "string",
        ),
        ("sorted[1].price", "string.upper(sorted[1].price)", "string"),
    ] {
        fs::write(&entry, GROUP_AND_SORT.replace(original, bad))?;
        let rejected = run(&["check", "entry.luau"])?;
        assert!(!rejected.status.success(), "{rejected:?}");
        let diagnostic = String::from_utf8_lossy(&rejected.stderr);
        assert!(
            diagnostic.contains(bad) && diagnostic.contains(evidence),
            "{diagnostic}"
        );
    }
    Ok(())
}

#[test]
fn embedded_groups_and_sort_copy_containers_and_share_rows() -> fino::mlua::Result<()> {
    let dir = tempfile::tempdir()?;
    let entry = dir.path().join("entry.luau");
    fs::write(&entry, GROUP_AND_SORT)?;
    let lua = Lua::new();
    let exports = fino::load_module(&lua, &entry)?;
    let group_by: Function = exports.raw_get("group_by")?;
    let sort: Function = exports.raw_get("sort")?;

    let high = lua.create_table_from([("price", 8)])?;
    let middle = lua.create_table_from([("price", 5)])?;
    let low = lua.create_table_from([("price", 1)])?;
    let tied = lua.create_table_from([("price", 5)])?;
    tied.raw_set("tied", true)?;
    let rows = lua.create_sequence_from([&high, &middle, &low, &tied])?;
    rows.set_metatable(Some(
        lua.load(r#"return {__len = function() error("unexpected __len") end}"#)
            .eval()?,
    ))?;
    rows.set_readonly(true);

    // Luau's equality metamethod applies to ==, but table keys use identity.
    let (key_a, key_b): (Table, Table) = lua
        .load(
            r#"local mt = {__eq = function() return true end}
           local a, b = setmetatable({}, mt), setmetatable({}, mt)
           assert(a == b)
           return a, b"#,
        )
        .eval()?;
    let (middle_key, tied_key) = (key_a.clone(), key_b.clone());
    let visits = lua.create_table()?;
    let record = visits.clone();
    let select_key = lua.create_function(move |_, row: Table| {
        let price = row.raw_get::<u32>("price")?;
        record.raw_set(record.raw_len() + 1, price)?;
        Ok((
            if price != 5 {
                Value::Boolean(false)
            } else if row.raw_get::<Value>("tied")? == Value::Boolean(true) {
                Value::Table(tied_key.clone())
            } else {
                Value::Table(middle_key.clone())
            },
            "ignored",
        ))
    })?;
    let grouped: Table = group_by.call((&select_key, &rows))?;
    let grouped_again: Table = group_by.call((&select_key, &rows))?;
    assert_ne!(grouped, rows);
    assert_ne!(grouped, grouped_again);
    assert_eq!(
        visits
            .sequence_values::<u32>()
            .collect::<fino::mlua::Result<Vec<_>>>()?,
        [8, 5, 1, 5, 8, 5, 1, 5]
    );
    let false_group: Table = grouped.raw_get(false)?;
    assert_ne!(false_group, rows);
    assert_ne!(false_group, grouped_again.raw_get::<Table>(false)?);
    assert_eq!(false_group.raw_len(), 2);
    assert_eq!(false_group.raw_get::<Table>(1)?, high);
    assert_eq!(false_group.raw_get::<Table>(2)?, low);
    for (key, expected_row) in [(&key_a, &middle), (&key_b, &tied)] {
        let single: Table = grouped.raw_get(key)?;
        assert_eq!(single.raw_len(), 1);
        assert_eq!(&single.raw_get::<Table>(1)?, expected_row);
    }

    let before = lua.create_function(|_, (left, right): (Table, Table)| {
        Ok(left.raw_get::<u32>("price")? < right.raw_get::<u32>("price")?)
    })?;
    let sorted: Table = sort.call((&before, &rows))?;
    assert_ne!(sorted, rows);
    assert!(sorted.metatable().is_none());
    assert_eq!(sorted.raw_len(), 4);
    assert_eq!(sorted.raw_get::<Table>(1)?, low);
    let first_tie = sorted.raw_get::<Table>(2)?;
    let second_tie = sorted.raw_get::<Table>(3)?;
    assert!(
        (first_tie == middle && second_tie == tied) || (first_tie == tied && second_tie == middle)
    );
    assert_eq!(sorted.raw_get::<Table>(4)?, high);
    assert_eq!(rows.raw_get::<Table>(1)?, high);
    assert_eq!(rows.raw_get::<Table>(3)?, low);
    sorted.raw_get::<Table>(1)?.raw_set("price", 2)?;
    assert_eq!(false_group.raw_get::<Table>(2)?.raw_get::<u32>("price")?, 2);

    let empty = lua.create_table()?;
    let grouped_empty: Table = group_by.call((&select_key, &empty))?;
    let sorted_empty: Table = sort.call((&before, &empty))?;
    assert_ne!(grouped_empty, empty);
    assert_ne!(sorted_empty, empty);
    assert!(grouped_empty.is_empty());
    assert!(sorted_empty.is_empty());
    let nil = lua.create_function(|_, _: Value| Ok((Value::Nil, true)))?;
    let error = group_by
        .call::<Table>((nil, &rows))
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("array.group_by callback returned nil"),
        "{error}"
    );
    let fail = lua.create_function(|_, _: fino::mlua::MultiValue| {
        Err::<Value, _>(Error::runtime("callback error"))
    })?;
    for helper in [&group_by, &sort] {
        let error = helper
            .call::<Table>((&fail, &rows))
            .unwrap_err()
            .to_string();
        assert!(error.contains("callback error"), "{error}");
    }
    assert_eq!(rows.raw_get::<Table>(1)?, high);
    Ok(())
}

#[test]
fn cli_rejects_non_table_array_values() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let entry = dir.path().join("entry.luau");
    let rejects = |call: &str, helper: &str, actual_type: &str| -> io::Result<()> {
        fs::write(
            &entry,
            format!(
                "--!nonstrict\nlocal array = require(\"@fino/array\")\n\
                 local function callback() error(\"unexpected callback\") end\n{call}\n"
            ),
        )?;
        let result = Command::new(env!("CARGO_BIN_EXE_fino"))
            .current_dir(dir.path())
            .arg("entry.luau")
            .output()?;
        let diagnostic = String::from_utf8_lossy(&result.stderr);
        let expected = format!(
            "entry.luau:4: array.{helper} second argument must be a table, got {actual_type}"
        );
        assert!(!result.status.success(), "{call}: {result:?}");
        assert!(diagnostic.contains(&expected), "{call}: {diagnostic}");
        Ok(())
    };

    for helper in ["filter", "group_by", "sort"] {
        for (value, actual_type) in [
            ("\"abc\"", "string"),
            ("42", "number"),
            ("false", "boolean"),
            ("nil", "nil"),
        ] {
            rejects(
                &format!("array.{helper}(callback, {value})"),
                helper,
                actual_type,
            )?;
        }
    }
    rejects("array.sort(\"abc\")", "sort", "nil")
}
