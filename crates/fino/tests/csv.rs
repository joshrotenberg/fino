use std::fs;

use fino::mlua::{Function, Lua, LuaString, Table, Value};

fn load_csv(lua: &Lua) -> fino::mlua::Result<Table> {
    let dir = tempfile::tempdir()?;
    let entry = dir.path().join("api.luau");
    fs::write(&entry, "return require('@fino/csv')")?;
    fino::load_module(lua, &entry)
}

#[test]
fn csv_round_trips_byte_fields_and_keeps_the_first_record() -> fino::mlua::Result<()> {
    let lua = Lua::new();
    let csv = load_csv(&lua)?;
    let encode: Function = csv.raw_get("encode")?;
    let decode: Function = csv.raw_get("decode")?;
    let fields: &[&[u8]] = &[b"\xef\xbb\xbf\xff\0", b"one, two\"\r\nthree", b""];
    let first = lua.create_sequence_from(
        fields
            .iter()
            .map(|bytes| lua.create_string(bytes))
            .collect::<fino::mlua::Result<Vec<_>>>()?,
    )?;
    let second = lua.create_sequence_from([""])?;
    let rows = lua.create_sequence_from([first, second])?;
    let document: LuaString = encode.call(rows)?;
    assert_eq!(
        document.as_bytes().as_ref(),
        b"\"\xef\xbb\xbf\xff\0\",\"one, two\"\"\r\nthree\",\"\"\r\n\"\"\r\n"
    );

    let decoded: Table = decode.call(document)?;
    assert_eq!(decoded.raw_len(), 2);
    let first: Table = decoded.raw_get(1)?;
    assert_eq!(first.raw_len(), fields.len());
    for (index, field) in fields.iter().enumerate() {
        let actual: LuaString = first.raw_get(index + 1)?;
        assert_eq!(actual.as_bytes().as_ref(), *field);
    }
    let second: Table = decoded.raw_get(2)?;
    assert_eq!(second.raw_len(), 1);
    assert_eq!(second.raw_get::<String>(1)?, "");

    let lf: Table = decode.call("head,value\n\nleft,right\n")?;
    assert_eq!(lf.raw_len(), 2);
    assert_eq!(lf.raw_get::<Table>(1)?.raw_get::<String>(1)?, "head");
    assert_eq!(
        encode.call::<String>(lf)?,
        "\"head\",\"value\"\r\n\"left\",\"right\"\r\n"
    );
    assert_eq!(decode.call::<Table>("")?.raw_len(), 0);
    assert_eq!(encode.call::<String>(lua.create_table()?)?, "");
    Ok(())
}

#[test]
fn csv_keeps_an_unterminated_quoted_field_through_eof() -> fino::mlua::Result<()> {
    let lua = Lua::new();
    let csv = load_csv(&lua)?;
    let decode: Function = csv.raw_get("decode")?;

    let unterminated: Vec<Vec<String>> = decode.call("a,\"b\nc,d\n")?;
    assert_eq!(unterminated, [["a", "b\nc,d\n"]]);

    let closed: Vec<Vec<String>> = decode.call("a,\"b\"\nc,d\n")?;
    assert_eq!(closed, [["a", "b"], ["c", "d"]]);
    Ok(())
}

#[test]
fn csv_rejects_holes_extra_keys_and_non_string_fields() -> fino::mlua::Result<()> {
    let lua = Lua::new();
    let csv = load_csv(&lua)?;
    let encode: Function = csv.raw_get("encode")?;
    let decode: Function = csv.raw_get("decode")?;
    for (text, message) in [
        ("return { [2] = {'b'} }", "rows must be a dense array"),
        ("return { { [2] = 'b' } }", "row 1 must be a dense array"),
        ("return { {'a', key = 'b'} }", "row 1 must be a dense array"),
        ("return {{}}", "row 1 has no fields"),
        ("return {{10}}", "row 1 field 1 must be a string"),
    ] {
        let rows: Table = lua.load(text).eval()?;
        let error = encode.call::<LuaString>(rows).unwrap_err();
        assert!(error.to_string().contains(message), "{error}");
    }
    assert!(decode.call::<Value>(10).is_err());
    Ok(())
}
