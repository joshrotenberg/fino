use std::{ffi::c_void, slice};

#[repr(C)]
struct Source {
    data: *const u8,
    size: usize,
    standard_name: *const u8,
    standard_name_size: usize,
}

pub(super) struct Input<'a> {
    pub text: &'a str,
    /// The import path of a standard module, which its diagnostics name.
    pub standard_name: Option<&'static str>,
}

pub(super) struct Diagnostic {
    pub module_name: String,
    pub start: (usize, usize),
    pub end: (usize, usize),
    pub warning: bool,
    pub code: String,
    pub message: String,
}

type Report = extern "C" fn(
    *mut c_void,
    *const u8,
    usize,
    u32,
    u32,
    u32,
    u32,
    bool,
    *const u8,
    usize,
    *const u8,
    usize,
);

unsafe extern "C" {
    fn fino_luau_analyze(
        sources: *const Source,
        count: usize,
        roots: *const usize,
        root_count: usize,
        report: Report,
        context: *mut c_void,
    ) -> std::ffi::c_int;
}

extern "C" fn collect(
    context: *mut c_void,
    module_name: *const u8,
    module_name_size: usize,
    line: u32,
    column: u32,
    end_line: u32,
    end_column: u32,
    warning: bool,
    code: *const u8,
    code_size: usize,
    message: *const u8,
    size: usize,
) {
    // SAFETY: analyze supplies a live, exclusively borrowed Vec. C++ calls
    // this synchronously with readable bytes that live until it returns.
    let diagnostics = unsafe { &mut *context.cast::<Vec<Diagnostic>>() };
    let module_name = unsafe { slice::from_raw_parts(module_name, module_name_size) };
    let code = unsafe { slice::from_raw_parts(code, code_size) };
    let message = unsafe { slice::from_raw_parts(message, size) };
    diagnostics.push(Diagnostic {
        module_name: String::from_utf8_lossy(module_name).into_owned(),
        start: (line as usize, column as usize),
        end: (end_line as usize, end_column as usize),
        warning,
        code: String::from_utf8_lossy(code).into_owned(),
        message: String::from_utf8_lossy(message).into_owned(),
    });
}

pub(super) fn analyze(sources: &[Input<'_>], roots: &[usize]) -> (bool, Vec<Diagnostic>) {
    debug_assert!(roots.iter().all(|&root| root < sources.len()));
    let sources: Vec<_> = sources
        .iter()
        .map(|source| {
            let standard_name = source.standard_name.unwrap_or_default();
            Source {
                data: source.text.as_ptr(),
                size: source.text.len(),
                standard_name: standard_name.as_ptr(),
                standard_name_size: standard_name.len(),
            }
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
