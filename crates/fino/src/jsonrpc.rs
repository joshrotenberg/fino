//! A single-message JSON-RPC 2.0 codec shared by Luau and Rust consumers.

use mlua::{Lua, LuaString, Table, Value};
use serde::Serialize;
use serde_json::Value as Json;

use crate::{
    InterruptHandle, encode_json,
    json::{MAX_BYTES, MAX_SAFE_INTEGER, parsed_to_luau},
};

const VERSION: &str = "2.0";

/// A protocol error while decoding a wire message.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct DecodeError {
    pub code: i32,
    pub message: &'static str,
}

impl std::fmt::Display for DecodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} ({})", self.message, self.code)
    }
}

impl std::error::Error for DecodeError {}

const INVALID_REQUEST: DecodeError = DecodeError {
    code: -32600,
    message: "Invalid Request",
};

/// Decode exactly one JSON-RPC message, preserving IDs and JSON nulls.
/// Numeric IDs use JSON integer syntax and stay in the safe integer range.
pub fn decode(bytes: &[u8]) -> Result<Json, DecodeError> {
    if bytes.len() > MAX_BYTES {
        return Err(DecodeError {
            code: -32700,
            message: "Message exceeds 16 MiB",
        });
    }
    let value: Json = serde_json::from_slice(bytes).map_err(|_| DecodeError {
        code: -32700,
        message: "Parse error",
    })?;
    let fields = value.as_object().ok_or(INVALID_REQUEST)?;
    if fields.get("jsonrpc").and_then(Json::as_str) != Some(VERSION) {
        return Err(INVALID_REQUEST);
    }
    let id = fields.get("id");
    if id.is_some_and(|id| {
        !(id.is_null()
            || id.is_string()
            || id
                .as_i64()
                .is_some_and(|n| (-MAX_SAFE_INTEGER..=MAX_SAFE_INTEGER).contains(&n)))
    }) {
        return Err(INVALID_REQUEST);
    }

    let result = fields.get("result");
    let error = fields.get("error");
    let valid = if let Some(method) = fields.get("method") {
        method.is_string()
            && fields
                .get("params")
                .is_none_or(|params| params.is_object() || params.is_array())
            && result.is_none()
            && error.is_none()
    } else {
        id.is_some()
            && !fields.contains_key("params")
            && match (result, error) {
                (Some(_), None) => true,
                (None, Some(error)) => {
                    error.get("code").and_then(Json::as_i64).is_some()
                        && error.get("message").and_then(Json::as_str).is_some()
                }
                _ => false,
            }
    };
    if valid {
        Ok(value)
    } else {
        Err(INVALID_REQUEST)
    }
}

/// A decoded call. An absent ID denotes a notification. JSON null is an ID.
pub struct Call {
    pub method: String,
    pub params: Option<Json>,
    pub id: Option<Json>,
}

/// Decode one call received by a server.
pub fn decode_call(bytes: &[u8]) -> Result<Call, DecodeError> {
    let Json::Object(mut fields) = decode(bytes)? else {
        unreachable!("decoded JSON-RPC message is an object");
    };
    let Some(Json::String(method)) = fields.remove("method") else {
        return Err(INVALID_REQUEST);
    };
    Ok(Call {
        method,
        params: fields.remove("params"),
        id: fields.remove("id"),
    })
}

/// A successful response to a request.
pub fn result(id: &Json, result: impl Serialize) -> impl Serialize {
    #[derive(Serialize)]
    struct Response<'a, T> {
        jsonrpc: &'static str,
        id: &'a Json,
        result: T,
    }
    Response {
        jsonrpc: VERSION,
        id,
        result,
    }
}

/// An error response to a request or to an invalid message.
pub fn error<'a>(id: &'a Json, code: i32, message: &'a str) -> impl Serialize + 'a {
    #[derive(Serialize)]
    struct Error<'a> {
        code: i32,
        message: &'a str,
    }
    #[derive(Serialize)]
    struct Response<'a> {
        jsonrpc: &'static str,
        id: &'a Json,
        error: Error<'a>,
    }
    Response {
        jsonrpc: VERSION,
        id,
        error: Error { code, message },
    }
}

/// A notification carrying application-defined structured parameters.
pub fn notification(method: &str, params: impl Serialize) -> impl Serialize {
    #[derive(Serialize)]
    struct Notification<'a, T> {
        jsonrpc: &'static str,
        method: &'a str,
        params: T,
    }
    Notification {
        jsonrpc: VERSION,
        method,
        params,
    }
}

pub(crate) fn module(lua: &Lua) -> mlua::Result<Table> {
    let exports = lua.create_table()?;
    exports.raw_set(
        "encode",
        lua.create_function(|lua, value: Value| {
            let bytes = encode_json(lua, value)?;
            let message = decode(&bytes);
            InterruptHandle::check_active()?;
            message.map_err(mlua::Error::external)?;
            lua.create_string(bytes)
        })?,
    )?;
    exports.raw_set(
        "decode",
        lua.create_function(|lua, text: LuaString| {
            InterruptHandle::check_active()?;
            let bytes = text.as_bytes();
            let message = decode(bytes.as_ref());
            InterruptHandle::check_active()?;
            let (code, message) = match message {
                Ok(message) => match parsed_to_luau(lua, message, bytes.as_ref()) {
                    Ok(value) => return Ok((value, Value::Nil)),
                    Err(mlua::Error::RuntimeError(message)) => (-32000, message),
                    Err(error) => return Err(error),
                },
                Err(error) => (error.code, error.message.to_owned()),
            };
            let fields = lua.create_table()?;
            fields.raw_set("code", code)?;
            fields.raw_set("message", message)?;
            Ok((Value::Nil, Value::Table(fields)))
        })?,
    )?;
    exports.set_readonly(true);
    Ok(exports)
}
