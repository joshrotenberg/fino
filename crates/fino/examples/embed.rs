use std::path::Path;

use mlua::{Function, Lua, Table};

fn main() -> mlua::Result<()> {
    let lua = Lua::new();
    let entry = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/line-total/main.luau");
    let module = fino::load_module(&lua, &entry)?;
    let refresh: Function = module.get("refresh")?;

    let row = lua.create_table()?;
    row.set("label", "tea")?;
    row.set("price", 5)?;
    row.set("quantity", 4)?;
    row.set("total", 0)?;

    let priced: Table = refresh.call(&row)?;
    assert_eq!(priced.to_pointer(), row.to_pointer());
    println!("tea {:.2}", priced.get::<f64>("total")?);

    row.set("quantity", 6)?;
    let updated: Table = refresh.call(&row)?;
    assert_eq!(updated.to_pointer(), row.to_pointer());
    println!("tea {:.2}", updated.get::<f64>("total")?);
    Ok(())
}
