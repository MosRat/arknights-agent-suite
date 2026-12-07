use crate::{catalog, *};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    io::{BufRead, Write},
    sync::mpsc,
    time::{Instant, SystemTime},
};

const CURRENT: &str = "2025-03-26";
const RESOURCES: [(&str, &str); 4] = [
    ("arknights://session/state", "Current state snapshot"),
    ("arknights://session/trace", "Recorded session trace"),
    ("arknights://stage/map", "Current stage tile coordinates"),
    (
        "arknights://stage/intel",
        "Current stage enemies, waves and routes",
    ),
];

pub(crate) fn rpc_error(id: &Value, code: i32, message: impl AsRef<str>) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message.as_ref()}})
}
fn valid_id(id: &Value) -> bool {
    id.is_string() || id.is_i64() || id.is_u64()
}

pub(crate) fn is_abort_request(v: &Value) -> bool {
    v["jsonrpc"] == "2.0"
        && valid_id(&v["id"])
        && v["method"] == "tools/call"
        && v["params"]["name"] == "session_abort"
        && catalog::lookup("session_abort")
            .unwrap()
            .validate(v["params"].get("arguments").unwrap_or(&json!({})))
            .is_ok()
}

pub(crate) fn requests(frame: &Value) -> &[Value] {
    frame
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or(std::slice::from_ref(frame))
}
// Carry early log entries with their own frame, even across concurrent HTTP batches
// that reuse the same JSON-RPC ids or acquire the server lock out of arrival order.
pub(crate) fn signal_aborts(
    frame: &Value,
    interrupt: &Mutex<Interrupt>,
) -> VecDeque<hud::StartedCall> {
    let mut started = VecDeque::new();
    for request in requests(frame).iter().filter(|r| is_abort_request(r)) {
        let mut interrupt = interrupt.lock().unwrap();
        let args = &request["params"]["arguments"];
        if let Some(call) = interrupt
            .hud
            .start("session_abort", args, SystemTime::now())
        {
            started.push_back(call);
            interrupt.abort_reason = args["reason"].as_str().map(hud::compact);
            interrupt.hud.emit(HudEvent::Aborted {
                reason: interrupt.abort_reason.clone(),
            });
        }
        interrupt.request();
    }
    started
}

// The reader can trip the live atomic signal even while the dispatcher is
// inside a synchronous input gesture or a confirmation wait. Ordinary calls
// and all responses remain serialized on the session's owning thread.
impl<S: SessionHandle + ?Sized, F: SessionFactory<S>> Server<F, S> {
    pub fn serve(&mut self, reader: impl BufRead + Send, mut writer: impl Write) -> io::Result<()> {
        self.configure_hud("stdio");
        let interrupt = self.interrupt.clone();
        std::thread::scope(|scope| {
            let (tx, rx) = mpsc::channel();
            scope.spawn(move || {
                for line in reader.split(b'\n') {
                    let value = line.map(|line| serde_json::from_slice::<Value>(&line));
                    let aborts = value
                        .as_ref()
                        .ok()
                        .and_then(|v| v.as_ref().ok())
                        .map(|frame| signal_aborts(frame, &interrupt))
                        .unwrap_or_default();
                    let failed = value.is_err();
                    if tx.send((value, aborts)).is_err() || failed {
                        break;
                    }
                }
            });
            for (line, aborts) in rx {
                let response = match line? {
                    Err(e) => Some(rpc_error(&Value::Null, -32700, e.to_string())),
                    Ok(v) => self.dispatch_frame(&v, aborts)?,
                };
                if let Some(r) = response {
                    writeln!(writer, "{r}")?;
                    writer.flush()?;
                }
            }
            Ok(())
        })
    }
    pub(crate) fn dispatch_frame(
        &mut self,
        v: &Value,
        mut aborts: VecDeque<hud::StartedCall>,
    ) -> io::Result<Option<Value>> {
        if let Some(batch) = v.as_array().filter(|b| !b.is_empty()) {
            let mut results = Vec::new();
            for request in batch {
                if let Some(response) = self.request(request, &mut aborts)? {
                    results.push(response);
                }
            }
            Ok((!results.is_empty()).then_some(Value::Array(results)))
        } else {
            self.request(v, &mut aborts)
        }
    }
    fn request(
        &mut self,
        v: &Value,
        aborts: &mut VecDeque<hud::StartedCall>,
    ) -> io::Result<Option<Value>> {
        let id = &v["id"];
        if v["jsonrpc"] != "2.0"
            || !v["method"].is_string()
            || (v.get("id").is_some() && !valid_id(id))
        {
            return Ok(Some(rpc_error(
                &Value::Null,
                -32600,
                "invalid JSON-RPC request",
            )));
        }
        if v.get("id").is_none() {
            return Ok(None);
        }
        let params = &v["params"];
        if v.get("params").is_some() && !params.is_object() {
            return Ok(Some(rpc_error(id, -32602, "params must be an object")));
        }
        let result = match v["method"].as_str().unwrap() {
            "initialize" => {
                let version = match params.get("protocolVersion").and_then(Value::as_str) {
                    Some("2024-11-05") => "2024-11-05",
                    Some(_) => CURRENT,
                    None => return Ok(Some(rpc_error(id, -32602, "protocolVersion is required"))),
                };
                json!({"protocolVersion":version,"capabilities":{"tools":{},"resources":{}},"serverInfo":{"name":"arknights-mcp","version":env!("CARGO_PKG_VERSION")}})
            }
            "ping" => json!({}),
            "tools/list" => {
                json!({"tools":catalog::TOOLS.iter().map(|t|t.definition()).collect::<Vec<_>>()})
            }
            "tools/call" => {
                let empty = json!({});
                let args = params.get("arguments").unwrap_or(&empty);
                let name = params["name"].as_str().unwrap_or("");
                let started = SystemTime::now();
                let timer = Instant::now();
                let abort = is_abort_request(v);
                let hud_call = if abort {
                    aborts.pop_front()
                } else {
                    self.hud.start(name, args, started)
                };
                let call = self.call(name, args);
                let elapsed = timer.elapsed();
                if let Some(start) = hud_call {
                    self.hud.finish(
                        start,
                        name,
                        self.options.dry_run || args["dry_run"] == true,
                        call.as_ref().map(|output| &output.data),
                    );
                }
                if abort {
                    self.interrupt.lock().unwrap().pending -= 1;
                }
                self.audit.record(name, args, started, elapsed, &call)?;
                match call {
                    Ok(output) => output.content(),
                    Err(e) => {
                        json!({"isError":true,"content":[{"type":"text","text":json!(e).to_string()}]})
                    }
                }
            }
            "resources/list" => {
                json!({"resources":RESOURCES.map(|(uri,name)|json!({"uri":uri,"name":name,"mimeType":"application/json"}))})
            }
            "resources/read" => {
                let Some(uri) = params["uri"].as_str() else {
                    return Ok(Some(rpc_error(id, -32602, "resource URI is required")));
                };
                match self.resource(uri) {
                    Ok(data) => {
                        json!({"contents":[{"uri":uri,"mimeType":"application/json","text":data.to_string()}]})
                    }
                    Err(e) => {
                        return Ok(Some(
                            json!({"jsonrpc":"2.0","id":id,"error":{"code":if e.code=="UnknownResource"{-32002}else{-32000},"message":e.message,"data":e}}),
                        ));
                    }
                }
            }
            _ => return Ok(Some(rpc_error(id, -32601, "method not found"))),
        };
        let mut response = json!({"jsonrpc":"2.0","id":id});
        response["result"] = result;
        Ok(Some(response))
    }
}
