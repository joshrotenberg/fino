//! JSON-RPC methods for the existing stdio REPL session.

use fino::jsonrpc;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value as Json, json};

use super::{
    Evaluation, Interrupted, MAX_ID, Output, Reply, Session, interrupt_status, io, mlua, mpsc,
};

const DESCRIBE: &str = "repl/describe";
const EVAL: &str = "repl/eval";
const INTERRUPT: &str = "repl/interrupt";
const STARTED: &str = "repl/started";
const OUTPUT: &str = "repl/output";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Eval {
    code: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Interrupt {
    evaluation: u64,
}

pub(super) fn handle(
    line: &[u8],
    session: &Session,
    queue: &mpsc::SyncSender<Evaluation>,
    last_eval_id: &mut u64,
) -> io::Result<()> {
    let call = match jsonrpc::decode_call(line) {
        Ok(call) => call,
        Err(error) => return session.write(jsonrpc::error(&Json::Null, error.code, error.message)),
    };
    let Some(id) = call.id else {
        // These methods require a response. Ignore well-formed notifications.
        return Ok(());
    };
    if session
        .active
        .lock()
        .unwrap()
        .as_ref()
        .is_some_and(|active| matches!(&active.reply, Reply::Rpc(active_id) if *active_id == id))
    {
        return session.write(jsonrpc::error(&Json::Null, -32600, "Request ID is in use"));
    }

    match call.method.as_str() {
        DESCRIBE => {
            if !call
                .params
                .is_none_or(|params| matches!(params, Json::Object(fields) if fields.is_empty()))
            {
                return invalid_params(session, &id);
            }
            session.write(jsonrpc::result(
                &id,
                json!({
                    "protocol": 1, "language": "luau", "methods": [DESCRIBE, EVAL, INTERRUPT],
                    "notifications": [STARTED, OUTPUT],
                }),
            ))
        }
        EVAL => {
            let Some(Eval { code }) = named_params(call.params) else {
                return invalid_params(session, &id);
            };
            if *last_eval_id == MAX_ID {
                return session.write(jsonrpc::error(&id, -32000, "Evaluation IDs exhausted"));
            }
            *last_eval_id += 1;
            session.submit(
                queue,
                Evaluation {
                    id: *last_eval_id,
                    code,
                    reply: Reply::Rpc(id),
                },
            )
        }
        INTERRUPT => {
            let Some(Interrupt { evaluation }) = named_params(call.params) else {
                return invalid_params(session, &id);
            };
            if !(1..=MAX_ID).contains(&evaluation) {
                return invalid_params(session, &id);
            }
            let status = interrupt_status(session, evaluation);
            session.write(jsonrpc::result(&id, json!({ "status": status })))
        }
        _ => session.write(jsonrpc::error(&id, -32601, "Method not found")),
    }
}

fn named_params<T: DeserializeOwned>(params: Option<Json>) -> Option<T> {
    let params = params?;
    if !params.is_object() {
        return None;
    }
    serde_json::from_value(params).ok()
}

fn invalid_params(session: &Session, id: &Json) -> io::Result<()> {
    session.write(jsonrpc::error(id, -32602, "Invalid params"))
}

pub(super) fn invalid_frame(session: &Session, message: &str) -> io::Result<()> {
    session.write(jsonrpc::error(&Json::Null, -32700, message))
}

pub(super) fn busy(session: &Session, id: &Json) -> io::Result<()> {
    session.write(jsonrpc::error(
        id,
        -32001,
        "An evaluation is already running",
    ))
}

pub(super) fn started(session: &Session, evaluation: u64, id: &Json) -> io::Result<()> {
    session.write(jsonrpc::notification(
        STARTED,
        json!({
            "evaluation": evaluation, "request_id": id,
        }),
    ))
}

pub(super) fn output(session: &Session, evaluation: u64, fields: Output<'_>) -> io::Result<()> {
    #[derive(Serialize)]
    struct Params<'a> {
        evaluation: u64,
        #[serde(flatten)]
        fields: Output<'a>,
    }
    session.write(jsonrpc::notification(OUTPUT, Params { evaluation, fields }))
}

pub(super) fn finish(
    session: &Session,
    id: &Json,
    result: mlua::Result<Vec<String>>,
) -> io::Result<()> {
    match result {
        Ok(values) => session.write(jsonrpc::result(
            id,
            json!({ "status": "ok", "values": values }),
        )),
        Err(error) if error.downcast_ref::<Interrupted>().is_some() => session.write(
            jsonrpc::result(id, json!({ "status": "interrupted", "values": [] })),
        ),
        Err(error) => session.write(jsonrpc::error(id, -32002, &error.to_string())),
    }
}
