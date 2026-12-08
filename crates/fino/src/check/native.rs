use std::{ffi::c_void, slice};

#[repr(C)]
struct Source {
    data: *const u8,
    size: usize,
}

pub(super) struct Diagnostic {
    pub file: Option<usize>,
    pub line: usize,
    pub column: usize,
    pub message: String,
}

unsafe extern "C" {
    fn fino_luau_analyze(
        sources: *const Source,
        count: usize,
        roots: *const usize,
        root_count: usize,
        report: extern "C" fn(*mut c_void, usize, u32, u32, *const u8, usize),
        context: *mut c_void,
    ) -> std::ffi::c_int;
}

extern "C" fn collect(
    context: *mut c_void,
    file: usize,
    line: u32,
    column: u32,
    message: *const u8,
    size: usize,
) {
    // SAFETY: analyze supplies a live, exclusively borrowed Vec. C++ calls
    // this synchronously with readable bytes that live until it returns.
    let diagnostics = unsafe { &mut *context.cast::<Vec<Diagnostic>>() };
    let message = unsafe { slice::from_raw_parts(message, size) };
    diagnostics.push(Diagnostic {
        file: (file != usize::MAX).then_some(file),
        line: line as usize,
        column: column as usize,
        message: String::from_utf8_lossy(message).into_owned(),
    });
}

pub(super) fn analyze(sources: &[&str], roots: &[usize]) -> (bool, Vec<Diagnostic>) {
    debug_assert!(roots.iter().all(|&root| root < sources.len()));
    let sources: Vec<_> = sources
        .iter()
        .map(|source| Source {
            data: source.as_ptr(),
            size: source.len(),
        })
        .collect();
    let mut diagnostics = Vec::new();
    // SAFETY: all slices and the callback context remain valid for the
    // synchronous native call. The native bridge contains C++ exceptions.
    let status = unsafe {
        fino_luau_analyze(
            sources.as_ptr(),
            sources.len(),
            roots.as_ptr(),
            roots.len(),
            collect,
            (&mut diagnostics as *mut Vec<Diagnostic>).cast(),
        )
    };
    (status == 0, diagnostics)
}
