#![cfg(unix)]

use std::{
    fs,
    io::{BufRead, BufReader, Write},
    path::Path,
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use serde_json::{Value, json};

const WAIT: Duration = Duration::from_secs(5);

struct Client {
    child: Child,
    input: Option<ChildStdin>,
    output: mpsc::Receiver<String>,
}

impl Client {
    fn start(root: &Path) -> Self {
        Self::start_with(root, &["repl", "--stdio"])
    }

    fn start_with(root: &Path, args: &[&str]) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_fino"))
            .args(args)
            .current_dir(root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let stdout = child.stdout.take().unwrap();
        let input = child.stdin.take();
        let (send, output) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                if send.send(line.unwrap()).is_err() {
                    break;
                }
            }
        });
        Self {
            child,
            input,
            output,
        }
    }

    fn send(&mut self, request: Value) {
        let input = self.input.as_mut().unwrap();
        writeln!(input, "{request}").unwrap();
        input.flush().unwrap();
    }

    fn receive(&self) -> Value {
        let line = self.output.recv_timeout(WAIT).expect("REPL response");
        serde_json::from_str(&line)
            .unwrap_or_else(|error| panic!("invalid frame {line:?}: {error}"))
    }

    fn done(&self, id: u64, status: &str) {
        assert_eq!(
            self.receive(),
            json!({"id": id, "type": "done", "status": status})
        );
    }

    fn close(&mut self) {
        drop(self.input.take());
        let deadline = Instant::now() + WAIT;
        while let Some(remaining) = deadline.checked_duration_since(Instant::now()) {
            if let Some(status) = self.child.try_wait().unwrap() {
                assert!(status.success(), "REPL exited with {status}");
                return;
            }
            thread::sleep(remaining.min(Duration::from_millis(10)));
        }
        panic!("REPL kept running after protocol EOF");
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn a_stdio_client_streams_and_interrupts_an_exact_evaluation_in_one_live_workspace() {
    let root = tempfile::tempdir().unwrap();
    fs::write(root.path().join("price.luau"), "return 3\n").unwrap();
    let mut client = Client::start(root.path());
    client.send(json!({"id":1,"op":"describe"}));
    assert_eq!(
        client.receive(),
        json!({"id":1,"type":"description","protocol":1,"language":"luau","ops":["describe","eval","interrupt"]})
    );
    client.done(1, "ok");

    client.send(json!({"id":2,"op":"eval","code":"workspace.price = require('./price'); workspace.quantity = 2; return workspace.price * workspace.quantity"}));
    assert_eq!(client.receive(), json!({"id":2,"type":"value","value":"6"}));
    client.done(2, "ok");

    client.send(json!({"id":3,"op":"eval","code":"workspace.quantity = 5; ctx.io.write_error_line('updated'); ctx.io.write(string.char(255)); return workspace.price * workspace.quantity"}));
    assert_eq!(
        client.receive(),
        json!({"id":3,"type":"out","stream":"stderr","text":"updated\n"})
    );
    assert_eq!(
        client.receive(),
        json!({"id":3,"type":"out","stream":"stdout","bytes":[255]})
    );
    assert_eq!(
        client.receive(),
        json!({"id":3,"type":"value","value":"15"})
    );
    client.done(3, "ok");

    client.send(json!({"id":4,"op":"eval","code":"workspace.quantity += 2; print('running'); while true do end"}));
    assert_eq!(
        client.receive(),
        json!({"id":4,"type":"out","stream":"stdout","text":"running\n"})
    );
    client.send(json!({"id":5,"op":"interrupt","target":3}));
    client.done(5, "not_running");
    client.send(json!({"id":6,"op":"eval","code":"workspace.price = 99"}));
    client.done(6, "busy");
    client.send(json!({"id":7,"op":"interrupt","target":4}));
    let mut completed = [client.receive(), client.receive()];
    completed.sort_by_key(|frame| frame["id"].as_u64().unwrap());
    assert_eq!(
        completed,
        [
            json!({"id":4,"type":"done","status":"interrupted"}),
            json!({"id":7,"type":"done","status":"requested"}),
        ]
    );

    client.send(json!({"id":8,"op":"eval","code":"return workspace.price * workspace.quantity"}));
    assert_eq!(
        client.receive(),
        json!({"id":8,"type":"value","value":"21"})
    );
    client.done(8, "ok");
    client.close();
}

#[test]
fn a_script_exit_is_an_evaluation_error_and_the_session_continues() {
    let root = tempfile::tempdir().unwrap();
    let mut client = Client::start(root.path());
    client.send(json!({"id":1,"op":"eval","code":"require('@fino/process').exit(ctx, 4, 'bye')"}));
    assert_eq!(
        client.receive(),
        json!({
            "id": 1, "type": "done", "status": "error",
            "error": "script called process.exit with status 4: bye",
        })
    );
    client.send(json!({"id":2,"op":"eval","code":"return 1 + 1"}));
    assert_eq!(client.receive(), json!({"id":2,"type":"value","value":"2"}));
    client.done(2, "ok");
    client.close();
}

#[test]
fn disconnect_interrupts_the_operation_and_reaps_the_repl_process() {
    let root = tempfile::tempdir().unwrap();
    let mut client = Client::start(root.path());
    client.send(json!({"id":1,"op":"eval","code":"print('running'); while true do end"}));
    assert_eq!(
        client.receive(),
        json!({"id":1,"type":"out","stream":"stdout","text":"running\n"})
    );
    client.close();
    client.done(1, "interrupted");
}

#[test]
fn protocol_frames_survive_raw_child_output_and_reject_unframed_input() {
    let root = tempfile::tempdir().unwrap();
    let mut client = Client::start(root.path());
    let input = client.input.as_mut().unwrap();
    // A bencoded nREPL describe request is a different wire format.
    input.write_all(b"d2:id1:x2:op8:describee\n").unwrap();
    let invalid = client.receive();
    assert_eq!(invalid["id"], Value::Null);
    assert_eq!(invalid["status"], "invalid");

    client.send(json!({"id":1,"op":"eval"}));
    let missing_code = client.receive();
    assert_eq!(missing_code["id"], 1);
    assert_eq!(missing_code["status"], "invalid");
    client.send(json!({"id":1,"op":"describe"}));
    let duplicate = client.receive();
    assert_eq!(duplicate["id"], Value::Null);
    assert_eq!(duplicate["status"], "invalid");

    client.send(json!({"id":2,"op":"eval","code":
        "local process = require('@fino/process'); return process.run(ctx, {'/bin/echo', 'raw stdout'}, {stdout = 'inherit'}).success"
    }));
    assert_eq!(
        client.receive(),
        json!({"id":2,"type":"value","value":"true"})
    );
    client.done(2, "ok");

    let input = client.input.as_mut().unwrap();
    write!(
        input,
        "{}",
        json!({"id":3,"op":"eval","code":"ctx.fs.write('unframed.txt', 'discarded')"})
    )
    .unwrap();
    client.close();
    assert_eq!(
        client.receive(),
        json!({"id":null,"type":"done","status":"invalid","error":"request is missing its newline delimiter"})
    );
    assert!(!root.path().join("unframed.txt").exists());
}

#[test]
fn an_oversized_frame_ends_the_session_without_accepting_more_input() {
    let root = tempfile::tempdir().unwrap();
    let mut client = Client::start(root.path());
    client
        .input
        .as_mut()
        .unwrap()
        .write_all(&vec![b' '; (1 << 20) + 1])
        .unwrap();
    assert_eq!(
        client.receive(),
        json!({"id":null,"type":"done","status":"invalid","error":"request exceeds 1 MiB"})
    );
    client.close();
}

fn rpc_request(id: &str, method: &str, params: Value) -> Value {
    json!({"jsonrpc":"2.0", "id":id, "method":method, "params":params})
}

fn rpc_started(client: &Client, id: &str) -> u64 {
    let frame = client.receive();
    let evaluation = frame["params"]["evaluation"].as_u64().unwrap();
    assert_eq!(
        frame,
        json!({"jsonrpc":"2.0", "method":"repl/started", "params":{"evaluation":evaluation,"request_id":id}}),
    );
    evaluation
}

#[test]
fn jsonrpc_streams_and_interrupts_an_exact_evaluation_in_one_live_workspace() {
    let root = tempfile::tempdir().unwrap();
    let mut client = Client::start_with(root.path(), &["repl", "--stdio", "--jsonrpc"]);
    client.send(rpc_request("hello", "repl/describe", json!({})));
    assert_eq!(
        client.receive(),
        json!({
            "jsonrpc":"2.0", "id":"hello",
            "result":{"protocol":1,"language":"luau","methods":["repl/describe","repl/eval","repl/interrupt"],
                      "notifications":["repl/started","repl/output"]}
        })
    );

    client.send(rpc_request(
        "eval",
        "repl/eval",
        json!({"code":"workspace.count = 41; return workspace.count"}),
    ));
    let first = rpc_started(&client, "eval");
    assert_eq!(
        client.receive(),
        json!({"jsonrpc":"2.0","id":"eval","result":{"status":"ok","values":["41"]}})
    );

    // Reusing a completed request ID cannot make a stale interrupt affect the new eval.
    client.send(rpc_request(
        "eval",
        "repl/eval",
        json!({"code":"workspace.count += 1; print(workspace.count); ctx.io.write(string.char(255)); while true do end"}),
    ));
    let running = rpc_started(&client, "eval");
    assert_ne!(running, first);
    assert_eq!(
        client.receive(),
        json!({"jsonrpc":"2.0","method":"repl/output","params":{"evaluation":running,"stream":"stdout","text":"42\n"}})
    );
    assert_eq!(
        client.receive(),
        json!({"jsonrpc":"2.0","method":"repl/output","params":{"evaluation":running,"stream":"stdout","bytes":[255]}})
    );

    client.send(rpc_request(
        "stale",
        "repl/interrupt",
        json!({"evaluation":first}),
    ));
    assert_eq!(
        client.receive(),
        json!({"jsonrpc":"2.0","id":"stale","result":{"status":"not_running"}})
    );
    client.send(rpc_request(
        "busy",
        "repl/eval",
        json!({"code":"workspace.count = 0"}),
    ));
    assert_eq!(client.receive()["error"]["code"], -32001);

    client.send(rpc_request(
        "stop",
        "repl/interrupt",
        json!({"evaluation":running}),
    ));
    let mut completed = [client.receive(), client.receive()];
    completed.sort_by(|left, right| left["id"].as_str().cmp(&right["id"].as_str()));
    assert_eq!(
        completed,
        [
            json!({"jsonrpc":"2.0","id":"eval","result":{"status":"interrupted","values":[]}}),
            json!({"jsonrpc":"2.0","id":"stop","result":{"status":"requested"}}),
        ],
    );

    client.send(rpc_request(
        "after",
        "repl/eval",
        json!({"code":"local rpc = require('@fino/jsonrpc'); local message = rpc.decode(rpc.encode({jsonrpc = '2.0', id = 'local', result = workspace.count})); return message.result"}),
    ));
    rpc_started(&client, "after");
    assert_eq!(
        client.receive(),
        json!({"jsonrpc":"2.0","id":"after","result":{"status":"ok","values":["42"]}})
    );
    client.close();
}

#[test]
fn jsonrpc_reports_invalid_requests_and_reaps_on_disconnect() {
    let root = tempfile::tempdir().unwrap();
    let mut client = Client::start_with(root.path(), &["repl", "--stdio", "--jsonrpc"]);
    client.input.as_mut().unwrap().write_all(b"{\n").unwrap();
    assert_eq!(
        client.receive(),
        json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"Parse error"}})
    );
    client.send(json!({"jsonrpc":"2.0","id":-9007199254740991_i64,"method":"repl/describe"}));
    assert_eq!(client.receive()["id"], -9007199254740991_i64);
    client
        .input
        .as_mut()
        .unwrap()
        .write_all(b"{\"jsonrpc\":\"2.0\",\"id\":18446744073709551617,\"method\":\"repl/eval\",\"params\":{\"code\":\"while true do end\"}}\n")
        .unwrap();
    assert_eq!(
        client.receive(),
        json!({"jsonrpc":"2.0","id":null,"error":{"code":-32600,"message":"Invalid Request"}})
    );
    client.send(rpc_request("unknown", "repl/no-such-method", json!({})));
    assert_eq!(client.receive()["error"]["code"], -32601);
    client.send(rpc_request("missing-code", "repl/eval", json!({})));
    let invalid = client.receive();
    assert_eq!(invalid["id"], "missing-code");
    assert_eq!(invalid["error"]["code"], -32602);

    client.send(json!({"jsonrpc":"2.0","method":"repl/eval","params":{"code":"error('unexpected notification handler')"}}));
    client.send(rpc_request(
        "forever",
        "repl/eval",
        json!({"code":"while true do end"}),
    ));
    rpc_started(&client, "forever");
    client.close();
    assert_eq!(
        client.receive(),
        json!({"jsonrpc":"2.0","id":"forever","result":{"status":"interrupted","values":[]}})
    );
}

#[test]
fn rendered_scalar_keys_and_values_round_trip_through_the_local_repl() {
    let root = tempfile::tempdir().unwrap();
    let mut client = Client::start(root.path());
    client.send(json!({"id":1,"op":"eval","code":r#"
key = "not a field" .. string.char(255)
bytes = string.char(0, 49, 10, 13, 9, 34, 92, 127, 128)
v = vector.create(0.25, -1, 4)
local components = vector.create(1, -math.huge, 0/0)
vector = false
return {math.huge, -math.huge, 0/0, [math.huge] = 17, [v] = components, [key] = bytes, label = "thé"}
"#}));
    let frame = client.receive();
    assert_eq!(frame["type"], "value");
    let literal = frame["value"].as_str().unwrap();
    client.done(1, "ok");

    let source = format!(
        "local row = {literal}; return row[key] == bytes and row.label == 'thé' \
        and row[1] == math.huge and row[2] == -math.huge and row[3] ~= row[3] \
        and row[math.huge] == 17 and row[v].x == 1 and row[v].y == -math.huge \
        and row[v].z ~= row[v].z"
    );
    client.send(json!({"id":2,"op":"eval","code":source}));
    assert_eq!(
        client.receive(),
        json!({"id":2,"type":"value","value":"true"})
    );
    client.done(2, "ok");
    client.close();
}
