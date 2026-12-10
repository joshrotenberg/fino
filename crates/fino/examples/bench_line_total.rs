use std::{cell::Cell, fmt, path::Path, rc::Rc, time::Instant};

use fino::mlua::{Function, Lua, Table, VmState, chunk::Compiler, ffi};

const ROWS: usize = 4096;
const WARMUP_PASSES: usize = 32;
const SAMPLE_PASSES: usize = 512;
const SAMPLES: usize = 8;

#[derive(Clone, Copy)]
enum CallPath {
    RustPerRow,
    FinoBatch,
}

#[derive(Clone, Copy, Default)]
struct Execution {
    interpreted: bool,
    native: bool,
    has_native_code: bool,
}

impl fmt::Display for Execution {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let label = match (self.interpreted, self.native) {
            (true, true) => "mixed",
            (false, true) => "native",
            (true, false) if self.has_native_code => "interpreted (native code present)",
            (true, false) => "interpreted",
            (false, false) => "unobserved",
        };
        f.write_str(label)
    }
}

struct Row {
    table: Table,
    total: i64,
}

struct Trial {
    refresh: Function,
    refresh_batch: Function,
    batch: Table,
    rows: Vec<Row>,
    lua: Lua,
}

impl Trial {
    fn new(codegen: bool) -> mlua::Result<Self> {
        let lua = Lua::new();
        lua.enable_jit(codegen);
        lua.set_compiler(Compiler::new().set_type_info_level(1));
        let entry = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/line-total/batch.luau");
        let module = fino::load_module(&lua, &entry)?;
        let rows = (0..ROWS)
            .map(|index| {
                // Use integer cents and exact discounted totals for verification.
                let price = 100 + (index as i64 % 990) * 10;
                let quantity = 1 + (index as i64 * 17 % 41);
                let table = lua.create_table_from([
                    ("price", price),
                    ("quantity", quantity),
                    ("total", 0),
                ])?;
                table.raw_set("label", "item")?;
                Ok(Row {
                    table,
                    total: price * quantity * 9 / 10,
                })
            })
            .collect::<mlua::Result<Vec<_>>>()?;
        let batch = lua.create_sequence_from(rows.iter().map(|row| &row.table))?;
        let discount = fino::load_module(&lua, &entry.with_file_name("rows.luau"))?
            .raw_get::<Function>("discount")?;
        let trial = Self {
            refresh: module.raw_get("refresh")?,
            refresh_batch: module.raw_get("refresh-batch")?,
            batch,
            rows,
            lua,
        };
        trial.verify_execution(&discount, codegen)?;
        Ok(trial)
    }

    fn verify_execution(&self, discount: &Function, codegen: bool) -> mlua::Result<()> {
        let functions = [
            self.refresh_batch.to_pointer(),
            self.refresh.to_pointer(),
            discount.to_pointer(),
        ];
        let empty = [Execution::default(); 3];
        let observed = Rc::new(Cell::new(empty));
        let capture = observed.clone();
        self.lua.set_interrupt(move |lua| {
            let mut statuses = capture.get();
            // SAFETY: exec_raw supplies this VM's locked state with stack space.
            // The debug query pushes one function on success, which is popped here.
            unsafe {
                lua.exec_raw::<()>((), |state| {
                    let mut info = std::mem::zeroed::<ffi::lua_Debug>();
                    for level in 0.. {
                        if ffi::lua_getinfo(state, level, c"f".as_ptr(), &mut info) == 0 {
                            break;
                        }
                        let function = ffi::lua_topointer(state, -1);
                        ffi::lua_pop(state, 1);
                        if let Some(index) = functions.iter().position(|&ptr| ptr == function) {
                            let native = ffi::lua_incustomexecution(state, level) != 0;
                            statuses[index].native |= native;
                            statuses[index].interpreted |= !native;
                            statuses[index].has_native_code |=
                                ffi::lua_hascustomexecution(state, level) != 0;
                        }
                    }
                })?;
            }
            capture.set(statuses);
            Ok(VmState::Continue)
        });
        let result = (|| {
            self.refresh.call::<()>(&self.rows[0].table)?;
            let per_row = observed.replace(empty);
            self.refresh_batch.call::<()>(&self.batch)?;
            Ok::<_, mlua::Error>((per_row, observed.get()))
        })();
        self.lua.remove_interrupt();
        let ([_, row_refresh, row_discount], [batch, batch_refresh, batch_discount]) = result?;
        let mode = if codegen { "Codegen on" } else { "Interpreter" };
        println!("{mode} probes at VM interrupts");
        println!("  Rust per row: refresh={row_refresh}, discount={row_discount}");
        println!("  Fino batch: loop={batch}, refresh={batch_refresh}, discount={batch_discount}");
        Ok(())
    }

    fn run(&self, path: CallPath, passes: usize) -> mlua::Result<()> {
        match path {
            CallPath::RustPerRow => {
                for _ in 0..passes {
                    for row in &self.rows {
                        self.refresh.call::<()>(&row.table)?;
                    }
                }
            }
            CallPath::FinoBatch => {
                for _ in 0..passes {
                    self.refresh_batch.call::<()>(&self.batch)?;
                }
            }
        }
        Ok(())
    }

    fn sample(&self, path: CallPath) -> mlua::Result<f64> {
        for row in &self.rows {
            row.table.raw_set("total", 0)?;
        }
        let start = Instant::now();
        self.run(path, SAMPLE_PASSES)?;
        let elapsed = start.elapsed();
        for (index, row) in self.rows.iter().enumerate() {
            let total: f64 = row.table.raw_get("total")?;
            assert_eq!(total, row.total as f64, "row {index}");
        }
        Ok((ROWS * SAMPLE_PASSES) as f64 / elapsed.as_secs_f64() / 1_000_000.0)
    }
}

fn main() -> mlua::Result<()> {
    // SAFETY: this host capability query takes no VM pointers.
    if unsafe { ffi::luau_codegen_supported() } == 0 {
        return Err(mlua::Error::runtime(
            "Luau native codegen is unavailable on this host",
        ));
    }
    let trials = [Trial::new(false)?, Trial::new(true)?];
    println!(
        "{ROWS} preallocated rows, {WARMUP_PASSES} warmup passes, \
         {SAMPLES} samples of {SAMPLE_PASSES} passes per mode and workload"
    );
    let paths = [
        ("Rust per row", CallPath::RustPerRow),
        ("Fino batch", CallPath::FinoBatch),
    ];
    for (_, path) in paths {
        for trial in &trials {
            trial.run(path, WARMUP_PASSES)?;
        }
    }
    let mut rates = [[[0.0; 2]; 2]; SAMPLES];
    for (sample, rates) in rates.iter_mut().enumerate() {
        // Balance the order of both the call paths and the codegen modes.
        let first_path = (sample / 2) % 2;
        let first_mode = sample % 2;
        for path in [first_path, 1 - first_path] {
            for mode in [first_mode, 1 - first_mode] {
                rates[path][mode] = trials[mode].sample(paths[path].1)?;
            }
        }
    }
    for (path, (label, _)) in paths.into_iter().enumerate() {
        println!("\n{label} (million rows/s)");
        let interpreted = report("Interpreter", rates.map(|sample| sample[path][0]));
        let native = report("Codegen on", rates.map(|sample| sample[path][1]));
        println!("  Codegen / interpreter {:.2}x", native / interpreted);
    }
    Ok(())
}

fn report(mode: &str, mut rates: [f64; SAMPLES]) -> f64 {
    rates.sort_by(f64::total_cmp);
    let median = (rates[SAMPLES / 2 - 1] + rates[SAMPLES / 2]) / 2.0;
    println!(
        "  {mode:<12} {median:>6.2} median  [{:.2}, {:.2}]",
        rates[0],
        rates[SAMPLES - 1],
    );
    median
}
