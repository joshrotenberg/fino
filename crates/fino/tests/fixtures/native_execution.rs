use fino::mlua::ffi;

/// Report whether the Luau caller of this C function is in native code.
pub unsafe extern "C-unwind" fn executing_native(state: *mut ffi::lua_State) -> std::ffi::c_int {
    // Frame 0 is this callback. The first Luau caller is frame 1.
    unsafe { ffi::lua_pushboolean(state, ffi::lua_incustomexecution(state, 1)) };
    1
}
