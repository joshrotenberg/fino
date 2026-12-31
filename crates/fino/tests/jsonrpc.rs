use fino::mlua::Lua;

#[test]
fn strict_luau_and_a_caller_owned_vm_use_the_same_builtin_codec() {
    let code = r#"
local rpc = require("@fino/jsonrpc")
local json = require("@fino/json")

local function decode(text: string): rpc.Message
    local message, err = rpc.decode(text)
    assert(message, if err then err.message else "expected a decoded message")
    return message
end

local request = decode(rpc.encode({jsonrpc = "2.0", method = "demo", id = "001", params = json.array()}))
local notification = decode('{"jsonrpc":"2.0","method":"demo"}')
local response = decode('{"jsonrpc":"2.0","id":null,"result":null}')
assert(request.id == "001" and request.method == "demo" and json.is_array(request.params))
assert(notification.id == nil and response.id == json.null and response.result == json.null)

local badJson, parseError = rpc.decode('{"jsonrpc":')
assert(badJson == nil and parseError and parseError.code == -32700)
local badMessage, invalid = rpc.decode('{"jsonrpc":"2.0","id":1,"result":0,"error":{"code":-32000,"message":"both"}}')
assert(badMessage == nil and invalid and invalid.code == -32600)
local largeResult, conversionError = rpc.decode('{"jsonrpc":"2.0","id":1,"result":9007199254740992}')
assert(largeResult == nil and conversionError and conversionError.code == -32000)
assert(decode('{"jsonrpc":"2.0","id":1,"result":1e22}').result == 1e22)
assert(not rpc.decode('{"jsonrpc":"2.0","id":1,"result":[1e20,100000000000000000000]}'))
assert(decode(rpc.encode({jsonrpc = "2.0", id = -9007199254740991, result = 0})).id == -9007199254740991)
assert(not pcall(rpc.encode, {jsonrpc = "1.0", method = "demo"}))
return true
"#;
    let code = format!("--!strict\n{code}");
    fino::check_inline(fino::InlineLanguage::Luau, &code).unwrap();
    let lua = Lua::new();
    let chunk = fino::load_inline(&lua, fino::InlineLanguage::Luau, &code).unwrap();
    assert!(chunk.call::<bool>(()).unwrap());
}
