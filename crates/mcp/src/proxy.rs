use crate::{
    auth,
    http::{authority, body, head},
    protocol,
};
use serde_json::Value;
use std::{
    io::{self, BufRead, BufReader, BufWriter, Write},
    net::{SocketAddr, TcpStream},
    sync::{Mutex, mpsc},
    thread,
};

struct Proxy<'a> {
    addr: SocketAddr,
    token: &'a str,
    session_id: Mutex<Option<String>>,
}
impl Proxy<'_> {
    fn post(&self, frame: &Value) -> io::Result<Option<Value>> {
        let stream = TcpStream::connect(self.addr)?;
        let mut writer = BufWriter::new(&stream);
        let bytes = serde_json::to_vec(frame)?;
        write!(
            writer,
            "POST /mcp HTTP/1.1\r\nHost: {}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\nConnection: close\r\n",
            self.addr, self.token
        )?;
        let session_id = self.session_id.lock().unwrap().clone();
        if let Some(id) = session_id {
            write!(writer, "Mcp-Session-Id: {id}\r\n")?;
        }
        write!(writer, "Content-Length: {}\r\n\r\n", bytes.len())?;
        writer.write_all(&bytes)?;
        writer.flush()?;
        let mut reader = BufReader::new(&stream);
        let (status, headers) = head(&mut reader)?;
        match status.split_whitespace().nth(1) {
            Some("202") => Ok(None),
            Some("400")
                if headers
                    .get("content-type")
                    .is_some_and(|v| v.starts_with("application/json")) =>
            {
                Ok(Some(serde_json::from_slice(&body(
                    &mut reader,
                    &headers,
                    16 * 1024 * 1024,
                )?)?))
            }
            Some("200") => {
                let data =
                    serde_json::from_slice(&body(&mut reader, &headers, 128 * 1024 * 1024)?)?;
                if let Some(id) = headers.get("mcp-session-id") {
                    *self.session_id.lock().unwrap() = Some(id.clone());
                }
                Ok(Some(data))
            }
            _ => Err(io::Error::other(format!(
                "MCP HTTP request failed ({status})"
            ))),
        }
    }
}

pub fn run_proxy(
    url: &str,
    token: &str,
    reader: impl BufRead,
    writer: impl Write + Send,
) -> io::Result<()> {
    let addr = url
        .strip_prefix("http://")
        .and_then(|s| s.strip_suffix("/mcp"))
        .and_then(|host| authority(host, 80))
        .ok_or_else(|| auth::invalid("proxy requires a loopback http://HOST[:PORT]/mcp URL"))?;
    auth::validate(token)?;
    let proxy = Proxy {
        addr,
        token,
        session_id: Mutex::new(None),
    };
    let output = Mutex::new(writer);
    let emit = |value: Value| -> io::Result<()> {
        let mut output = output.lock().unwrap();
        writeln!(output, "{value}")?;
        output.flush()
    };
    let forward = |requests: mpsc::Receiver<Value>| -> io::Result<()> {
        for frame in requests {
            match proxy.post(&frame) {
                Ok(Some(response)) => emit(response)?,
                Ok(None) => (),
                Err(e) => {
                    let mut errors: Vec<_> = protocol::requests(&frame)
                        .iter()
                        .filter_map(|r| {
                            r.get("id")
                                .map(|id| protocol::rpc_error(id, -32000, e.to_string()))
                        })
                        .collect();
                    if frame.is_array() && !errors.is_empty() {
                        emit(Value::Array(errors))?;
                    } else if let Some(error) = errors.pop() {
                        emit(error)?;
                    } else {
                        eprintln!("proxy: {e}");
                    }
                }
            }
        }
        Ok(())
    };
    thread::scope(|scope| {
        let (ordinary, normal_rx) = mpsc::channel();
        let (abort, abort_rx) = mpsc::channel();
        let normal = scope.spawn(|| forward(normal_rx));
        let urgent = scope.spawn(|| forward(abort_rx));
        for line in reader.split(b'\n') {
            let frame: Value = match serde_json::from_slice(&line?) {
                Ok(v) => v,
                Err(e) => {
                    emit(protocol::rpc_error(&Value::Null, -32700, e.to_string()))?;
                    continue;
                }
            };
            let channel = if protocol::requests(&frame)
                .iter()
                .any(protocol::is_abort_request)
            {
                &abort
            } else {
                &ordinary
            };
            channel
                .send(frame)
                .map_err(|_| io::Error::other("proxy worker stopped"))?;
        }
        drop((ordinary, abort));
        for worker in [normal, urgent] {
            worker
                .join()
                .map_err(|_| io::Error::other("proxy worker panicked"))??;
        }
        Ok(())
    })
}
