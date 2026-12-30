// The build script compiles this file as well as the library, so the bytecode
// in the binary and the VMs that load it use the same compiler.

/// Returns the compiler that the build ran over the standard modules.
///
/// It is mlua's default compiler with type information level 1, which the
/// `fino` command gives each of its VMs. Give it to a VM before
/// `use_prebuilt_standard_modules`, so that the bytecode of the standard
/// modules is what the VM would have compiled from their sources.
pub fn standard_module_compiler() -> mlua::chunk::Compiler {
    mlua::chunk::Compiler::new().set_type_info_level(1)
}
