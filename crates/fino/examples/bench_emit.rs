use std::{
    env, fs,
    hint::black_box,
    path::{Path, PathBuf},
    time::Instant,
};

const WARMUP: usize = 16;
const SAMPLES: usize = 9;
const EMISSIONS_PER_SAMPLE: usize = 256;

fn main() -> Result<(), String> {
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples");
    let mut paths: Vec<PathBuf> = env::args_os().skip(1).map(PathBuf::from).collect();
    if paths.is_empty() {
        paths = [
            examples.join("line-total/main.clj"),
            examples.join("file-summary/main.clj"),
        ]
        .into();
    }

    println!("{WARMUP} warmups, {SAMPLES} samples of {EMISSIONS_PER_SAMPLE} emissions per file");
    for path in paths {
        measure(&path, &examples)?;
    }
    Ok(())
}

fn measure(path: &Path, examples: &Path) -> Result<(), String> {
    let input_bytes = fs::metadata(path)
        .map_err(|error| format!("{}: {error}", path.display()))?
        .len();
    let expected = fino::emit_file(path)?;
    for _ in 0..WARMUP {
        black_box(fino::emit_file(path)?);
    }

    let mut samples = [0.0; SAMPLES];
    for sample in &mut samples {
        let mut output = String::new();
        let start = Instant::now();
        for _ in 0..EMISSIONS_PER_SAMPLE {
            output = black_box(fino::emit_file(path)?);
        }
        let elapsed = start.elapsed();
        if output != expected {
            return Err(format!(
                "{}: emitted source changed between samples",
                path.display()
            ));
        }
        *sample = elapsed.as_secs_f64() * 1_000_000.0 / EMISSIONS_PER_SAMPLE as f64;
    }
    samples.sort_by(f64::total_cmp);

    let label = path.strip_prefix(examples).unwrap_or(path);
    println!(
        "{}: {input_bytes} B source, {} B Luau, {:.2} µs median [{:.2}, {:.2}]",
        label.display(),
        expected.len(),
        samples[SAMPLES / 2],
        samples[0],
        samples[SAMPLES - 1],
    );
    Ok(())
}
