//! Store the bundle as a native executable resource. On Apple Silicon the
//! writer also computes the new ad-hoc code signature before publication.
use std::{
    env,
    error::Error,
    fs::{self, File},
    io,
    path::{Path, PathBuf},
};

#[cfg(any(
    all(target_os = "macos", target_arch = "aarch64"),
    all(target_os = "linux", target_pointer_width = "64"),
    windows,
))]
mod native {
    use super::*;

    const SECTION: &str = "fino_bundle";

    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    fn validate_macho(runner: &[u8]) -> Result<(), Box<dyn Error>> {
        use object::macho::{MH_EXECUTE, Section64, SegmentCommand64};
        use object::read::macho::{MachHeader, MachOFile64};
        use object::{Architecture, LittleEndian, Object, ObjectSection, ObjectSegment};

        let image = MachOFile64::<LittleEndian>::parse(runner)
            .map_err(|_| "bundling on macOS requires a thin arm64 Fino executable")?;
        let header = image.macho_header();
        if image.architecture() != Architecture::Aarch64
            || header.filetype(LittleEndian) != MH_EXECUTE
        {
            return Err("bundling on macOS requires a thin arm64 Fino executable".into());
        }

        // libsui expands the load commands into existing header padding. Zero
        // bytes in an occupied section (including __text) are not padding.
        let commands_end = size_of_val(header) + header.sizeofcmds(LittleEndian) as usize;
        let required =
            size_of::<SegmentCommand64<LittleEndian>>() + size_of::<Section64<LittleEndian>>();
        let first_data = image
            .sections()
            .filter_map(|section| section.file_range())
            .chain(
                image
                    .segments()
                    .map(|segment| segment.file_range())
                    .filter(|(offset, _)| *offset != 0),
            )
            .filter(|(_, size)| *size != 0)
            .map(|(offset, _)| offset)
            .min()
            .ok_or("Fino Mach-O has no file-backed data after the header")?;
        if (commands_end + required) as u64 > first_data
            || !runner
                .get(commands_end..commands_end + required)
                .is_some_and(|pad| pad.iter().all(|&byte| byte == 0))
        {
            return Err(format!("Fino Mach-O needs {required} bytes of unused load-command padding (link the runner with -headerpad 1000)").into());
        }
        Ok(())
    }

    #[cfg(all(test, target_os = "macos", target_arch = "aarch64"))]
    #[test]
    fn refuses_to_consume_a_section_even_if_its_contents_are_zero() {
        use object::macho::MachHeader64;
        use object::read::macho::MachOFile64;
        use object::{LittleEndian, Object, ObjectSection};

        let mut bytes = std::fs::read(std::env::current_exe().unwrap()).unwrap();
        let image = MachOFile64::<LittleEndian>::parse(bytes.as_slice()).unwrap();
        let (text_offset, _) = image
            .section_by_name("__text")
            .unwrap()
            .file_range()
            .unwrap();
        // Reproduce the original release layout with only 112 bytes between
        // the declared load commands and __text. An all-zero content check
        // alone would let the writer overwrite 40 bytes of the section.
        let header_size = size_of::<MachHeader64<LittleEndian>>();
        let commands_end = text_offset as usize - 112;
        let field = std::mem::offset_of!(MachHeader64<LittleEndian>, sizeofcmds);
        bytes[field..field + 4]
            .copy_from_slice(&((commands_end - header_size) as u32).to_le_bytes());
        bytes[commands_end..commands_end + 152].fill(0);
        let error = validate_macho(&bytes).unwrap_err();
        assert!(
            error.to_string().contains("unused load-command padding"),
            "{error}"
        );
    }

    pub(crate) fn payload() -> Result<Option<&'static [u8]>, Box<dyn Error>> {
        Ok(libsui::find_section(SECTION)?)
    }

    pub(super) fn embed(
        runner: Vec<u8>,
        bundle: &[u8],
        out: &mut File,
    ) -> Result<(), Box<dyn Error>> {
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        {
            validate_macho(&runner)?;
            libsui::Macho::from(runner)?
                .write_section(SECTION, bundle.to_vec())?
                .build_and_sign(out)?;
            Ok(())
        }

        #[cfg(all(target_os = "linux", target_pointer_width = "64"))]
        {
            libsui::Elf::new(&runner).append(SECTION, bundle, out)?;
            Ok(())
        }

        #[cfg(windows)]
        {
            libsui::PortableExecutable::from(&runner)?
                .write_resource(SECTION, bundle.to_vec())?
                .build(out)?;
            Ok(())
        }
    }
}

#[cfg(not(any(
    all(target_os = "macos", target_arch = "aarch64"),
    all(target_os = "linux", target_pointer_width = "64"),
    windows,
)))]
mod native {
    use super::*;

    pub(crate) fn payload() -> Result<Option<&'static [u8]>, Box<dyn Error>> {
        Ok(None)
    }

    pub(super) fn embed(_: Vec<u8>, _: &[u8], _: &mut File) -> Result<(), Box<dyn Error>> {
        Err("prebuilt bundles support Apple Silicon, 64-bit Linux and Windows".into())
    }
}

pub(super) use native::payload;

/// Build in a private directory on the destination filesystem so a failed
/// build preserves the previous executable, including while it is in use.
pub(super) fn write(
    output: &Path,
    payload: &[u8],
    inputs: &[PathBuf],
) -> Result<(), Box<dyn Error>> {
    // Path::file_name normalizes away trailing separators and `/.`. Those
    // spellings require a directory and must never replace a regular file.
    let leaf = output
        .as_os_str()
        .as_encoded_bytes()
        .rsplit(|&b| std::path::is_separator(char::from(b)))
        .next()
        .unwrap_or_default();
    if matches!(leaf, b"" | b"." | b"..") {
        return Err(format!("{}: output must name a file", output.display()).into());
    }
    let name = output.file_name().ok_or("output must name a file")?;
    let parent = output
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
        .canonicalize()
        .map_err(|error| format!("{}: {error}", output.display()))?;
    let destination = parent.join(name);
    let staging = tempfile::TempDir::new_in(&parent)?;
    let staged = staging.path().join(name);

    let runner = env::current_exe()?.canonicalize()?;
    let mut options = File::options();
    options.create_new(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        options.mode(fs::metadata(&runner)?.permissions().mode() & 0o777);
    }
    let mut file = options.open(&staged)?;

    let validate = || validate_output(&destination, &runner, inputs, staging.path());
    validate()?;
    native::embed(fs::read(&runner)?, payload, &mut file)?;
    drop(file);
    validate()?;
    fs::rename(staged, destination)?;
    Ok(())
}

fn validate_output(
    destination: &Path,
    runner: &Path,
    inputs: &[PathBuf],
    staging: &Path,
) -> Result<(), Box<dyn Error>> {
    let output = existing(destination.symlink_metadata())?;
    if output.as_ref().is_some_and(|meta| !meta.is_file()) {
        return Err(format!("{} must be a regular file", destination.display()).into());
    }
    for path in std::iter::once(runner).chain(inputs.iter().map(PathBuf::as_path)) {
        if overlaps_candidate(destination, staging, path)? {
            return Err(format!(
                "{} overlaps the running Fino executable or a module search path",
                destination.display()
            )
            .into());
        }
        #[cfg(unix)]
        if let Some(output) = &output
            && let Some(other) = existing(fs::metadata(path))?
        {
            use std::os::unix::fs::MetadataExt;
            if output.dev() == other.dev() && output.ino() == other.ino() {
                return Err(format!(
                    "{} overlaps a source file or the running Fino executable",
                    destination.display()
                )
                .into());
            }
        }
    }
    Ok(())
}

fn existing<T>(result: io::Result<T>) -> io::Result<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
            ) =>
        {
            Ok(None)
        }
        Err(e) => Err(e),
    }
}

// A missing candidate can acquire a new meaning when the output is published,
// including through a dangling symlink. Compare names using the destination
// filesystem's own case and Unicode rules.
fn overlaps_candidate(destination: &Path, staging: &Path, path: &Path) -> io::Result<bool> {
    let mut path = path.to_owned();
    let mut seen = std::collections::HashSet::new();
    loop {
        let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
            return Ok(false);
        };
        let Some(parent) = existing(parent.canonicalize())? else {
            return Ok(false);
        };
        if destination.parent() == Some(&parent) && staging.join(name).try_exists()? {
            return Ok(true);
        }
        let resolved = parent.join(name);
        if !existing(fs::symlink_metadata(&resolved))?.is_some_and(|meta| meta.is_symlink()) {
            return Ok(false);
        }
        if !seen.insert(resolved.clone()) {
            return Err(io::Error::other(format!(
                "cyclic module candidate {}",
                resolved.display()
            )));
        }
        path = parent.join(fs::read_link(resolved)?);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn directory_shaped_output_preserves_existing_file() -> Result<(), Box<dyn Error>> {
        let temp = tempfile::tempdir()?;
        let app = temp.path().join("app");
        fs::write(&app, b"previous output")?;
        let suffixes: &[&str] = if cfg!(windows) {
            &["/", "/.", "\\", "\\."]
        } else {
            &["/", "/."]
        };
        for suffix in suffixes {
            let mut spelling = app.as_os_str().to_owned();
            spelling.push(suffix);
            let error = write(Path::new(&spelling), b"new payload", &[]).unwrap_err();
            assert!(
                error.to_string().contains("output must name a file"),
                "{error}"
            );
            assert_eq!(fs::read(&app)?, b"previous output");
        }
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn output_cannot_replace_the_runner_or_change_import_resolution() -> Result<(), Box<dyn Error>>
    {
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        let stage = tempfile::tempdir_in(&root)?;
        let output = root.join("report");
        File::create(stage.path().join("report"))?;
        let runner = root.join("fino");
        fs::write(&runner, b"runner")?;

        let modules = root.join("modules");
        fs::create_dir(&modules)?;
        std::os::unix::fs::symlink(&modules, root.join("linked"))?;
        std::os::unix::fs::symlink("../report", modules.join("helper.lua"))?;
        let candidate = root.join("linked/helper.lua");
        assert!(validate_output(&output, &runner, &[candidate], stage.path()).is_err());
        assert!(!output.exists());

        fs::hard_link(&runner, &output)?;
        assert!(validate_output(&output, &runner, &[], stage.path()).is_err());
        Ok(())
    }
}
