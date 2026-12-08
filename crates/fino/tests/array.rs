use std::{fs, io, process::Command};

use fino::mlua::{Error, Function, Lua, Table, Value};

const SCRIPT: &str = r#"(let [array (require "@fino/array")
      price (fn [^{:price number} row] row.price)
      at-least-ten (fn [^{:price number} row] (>= row.price 10))]
  {:main (fn []
           (let [rows [{:price 5} {:price 12} {:price 20}]
                 selected (array.filter at-least-ten rows)
                 prices (array.map price selected)]
             (assert (rawequal (get rows 2) (get selected 1)))
             (print (+ (get prices 1) (get prices 2)))))
   :map array.map
   :filter array.filter})
"#;

#[test]
fn checker_infers_callback_and_result_types_and_cli_uses_the_shipped_module() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let entry = dir.path().join("entry.clj");
    fs::write(&entry, SCRIPT)?;
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_fino"))
            .current_dir(dir.path())
            .args(args)
            .output()
    };
    let checked = run(&["check", "entry.clj"])?;
    assert!(checked.status.success(), "{checked:?}");
    assert!(checked.stderr.is_empty(), "{checked:?}");

    let cli = run(&["entry.clj"])?;
    assert!(cli.status.success(), "{cli:?}");
    assert_eq!(cli.stdout, b"32\n");
    for (original, bad, evidence) in [
        (
            "(array.map price selected)",
            "(array.map price [\"wrong\"])",
            "{ price: number }",
        ),
        (
            "(+ (get prices 1) (get prices 2))",
            "(string.upper (get prices 1))",
            "number",
        ),
        (
            "(array.filter at-least-ten rows)",
            "(array.filter at-least-ten [false])",
            "boolean",
        ),
    ] {
        fs::write(&entry, SCRIPT.replace(original, bad))?;
        let rejected = run(&["check", "entry.clj"])?;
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
    let entry = dir.path().join("entry.clj");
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
    let nil = lua.create_function(|_, _: Value| Ok(Value::Nil))?;
    let error = map.call::<Table>((nil, &rows)).unwrap_err().to_string();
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
