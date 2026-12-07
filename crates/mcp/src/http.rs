use crate::{Server, SessionFactory, SessionHandle, auth, protocol};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    io::{self, BufRead, BufReader, BufWriter, Read, Write},
    net::{IpAddr, Ipv4Addr, Ipv6Addr, Shutdown, SocketAddr, TcpListener, TcpStream},
    sync::{
        Arc, Mutex, Weak,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

const MAX_BODY: usize = 16 * 1024 * 1024;
const MAX_HEAD: usize = 32 * 1024;
const MAX_CONNECTIONS: usize = 64;
pub(crate) type Headers = HashMap<String, String>;

/// Parse only literal loopback authorities. "localhost" never goes through DNS.
pub(crate) fn authority(host: &str, default_port: u16) -> Option<SocketAddr> {
    let lower = host.to_ascii_lowercase();
    for (label, ip) in [
        ("127.0.0.1", IpAddr::V4(Ipv4Addr::LOCALHOST)),
        ("localhost", IpAddr::V4(Ipv4Addr::LOCALHOST)),
        ("[::1]", IpAddr::V6(Ipv6Addr::LOCALHOST)),
    ] {
        if let Some(suffix) = lower.strip_prefix(label) {
            let port = if suffix.is_empty() {
                default_port
            } else {
                let digits = suffix.strip_prefix(':')?;
                if !digits.bytes().all(|b| b.is_ascii_digit()) {
                    return None;
                }
                digits.parse().ok()?
            };
            return Some(SocketAddr::new(ip, port));
        }
    }
    None
}
fn bad() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid HTTP framing")
}

fn line(reader: &mut impl BufRead, remaining: &mut usize) -> io::Result<String> {
    let mut data = Vec::new();
    let n = reader
        .take(*remaining as u64)
        .read_until(b'\n', &mut data)?;
    *remaining -= n;
    let bytes = data.strip_suffix(b"\r\n").ok_or_else(bad)?;
    if !bytes.iter().all(|&b| b == b'\t' || (32..127).contains(&b)) {
        return Err(bad());
    }
    String::from_utf8(bytes.to_vec()).map_err(|_| bad())
}

pub(crate) fn head(reader: &mut impl BufRead) -> io::Result<(String, Headers)> {
    let mut remaining = MAX_HEAD;
    let first = line(reader, &mut remaining)?;
    Ok((first, fields(reader, &mut remaining)?))
}

fn fields(reader: &mut impl BufRead, remaining: &mut usize) -> io::Result<Headers> {
    let mut headers = Headers::new();
    loop {
        let field = line(reader, remaining)?;
        if field.is_empty() {
            return Ok(headers);
        }
        let (name, value) = field.split_once(':').ok_or_else(bad)?;
        if name.is_empty()
            || !name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"!#$%&'*+-.^_\x60|~".contains(&c))
        {
            return Err(bad());
        }
        // A combined duplicate cannot match a single Host, Bearer credential or length.
        let value = value.trim();
        headers
            .entry(name.to_ascii_lowercase())
            .and_modify(|prior| {
                prior.push_str(", ");
                prior.push_str(value);
            })
            .or_insert_with(|| value.to_owned());
    }
}
fn too_large() -> io::Error {
    io::Error::new(io::ErrorKind::FileTooLarge, "body exceeds limit")
}

// Grow only for bytes already received. A chunk header can announce the entire
// body limit before the peer has sent any of its payload.
fn append_body(
    reader: &mut impl BufRead,
    data: &mut Vec<u8>,
    mut remaining: usize,
) -> io::Result<()> {
    while remaining > 0 {
        let bytes = match reader.fill_buf() {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            result => result?,
        };
        let n = remaining.min(bytes.len());
        if n == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        data.extend_from_slice(&bytes[..n]);
        reader.consume(n);
        remaining -= n;
    }
    Ok(())
}

pub(crate) fn body(reader: &mut impl BufRead, h: &Headers, max: usize) -> io::Result<Vec<u8>> {
    if let Some(coding) = h.get("transfer-encoding") {
        if !coding.eq_ignore_ascii_case("chunked") || h.contains_key("content-length") {
            return Err(bad());
        }
        let mut data = Vec::new();
        let mut overhead = MAX_HEAD;
        loop {
            let size = line(reader, &mut overhead)?;
            let hex = size.split(';').next().unwrap_or("");
            if hex.is_empty() || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(bad());
            }
            let n = usize::from_str_radix(hex, 16).map_err(|_| too_large())?;
            if n == 0 {
                let trailers = fields(reader, &mut overhead)?;
                if trailers.contains_key("origin") || trailers.contains_key("host") {
                    return Err(io::ErrorKind::PermissionDenied.into());
                }
                if ["content-length", "transfer-encoding", "authorization"]
                    .iter()
                    .any(|key| trailers.contains_key(*key))
                {
                    return Err(bad());
                }
                return Ok(data);
            }
            if n > max - data.len() {
                return Err(too_large());
            }
            append_body(reader, &mut data, n)?;
            let mut ending = [0; 2];
            reader.read_exact(&mut ending)?;
            if &ending != b"\r\n" {
                return Err(bad());
            }
        }
    }
    let len = h.get("content-length").map(String::as_str).unwrap_or("0");
    if !len.bytes().all(|b| b.is_ascii_digit()) {
        return Err(bad());
    }
    let len: usize = len.parse().map_err(|_| bad())?;
    if len > max {
        return Err(too_large());
    }
    let mut data = Vec::with_capacity(len.min(64 * 1024));
    append_body(reader, &mut data, len).map_err(|e| match e.kind() {
        io::ErrorKind::UnexpectedEof => bad(),
        _ => e,
    })?;
    Ok(data)
}

struct ByteCount(usize);
impl Write for ByteCount {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0 += bytes.len();
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn reply(stream: &TcpStream, status: &str, data: Option<Value>, extra: &str) -> io::Result<()> {
    // Count serialized bytes for Content-Length, then stream the same immutable
    // JSON directly to the socket. Large image responses need no body-sized copy.
    let length = match &data {
        Some(value) => {
            let mut count = ByteCount(0);
            serde_json::to_writer(&mut count, value)?;
            count.0
        }
        None => 0,
    };
    let mut writer = BufWriter::new(stream);
    write!(
        writer,
        "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Length: {}\r\n",
        length
    )?;
    if data.is_some() {
        writer.write_all(b"Content-Type: application/json\r\n")?;
    }
    write!(writer, "{extra}\r\n")?;
    if let Some(value) = data {
        serde_json::to_writer(&mut writer, &value)?;
    }
    writer.flush()?;
    stream.shutdown(Shutdown::Write)
}

struct Service<F> {
    server: Mutex<Server<F, dyn SessionHandle + Send>>,
    interrupt: Arc<Mutex<crate::Interrupt>>,
    token: String,
    session_id: String,
    stop: Arc<AtomicBool>,
}
impl<F: SessionFactory<dyn SessionHandle + Send>> Service<F> {
    fn connection(&self, stream: &TcpStream) -> io::Result<()> {
        let mut reader = BufReader::new(stream);
        let Ok((request, headers)) = head(&mut reader) else {
            return reply(stream, "400 Bad Request", None, "");
        };
        if headers.contains_key("origin")
            || headers.get("host").and_then(|h| authority(h, 80)).is_none()
        {
            return reply(stream, "403 Forbidden", None, "");
        }
        let parts: Vec<_> = request.split(' ').collect();
        let [method, path, "HTTP/1.1"] = parts.as_slice() else {
            return reply(stream, "400 Bad Request", None, "");
        };
        if (*method, *path) == ("GET", "/health") {
            return reply(
                stream,
                "200 OK",
                Some(
                    json!({"ok":true,"service":"arknights-mcp","version":env!("CARGO_PKG_VERSION")}),
                ),
                "",
            );
        }
        if *path != "/mcp" {
            return reply(stream, "404 Not Found", None, "");
        }
        let bearer = headers
            .get("authorization")
            .and_then(|v| v.split_once(' '))
            .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("Bearer"));
        if !bearer.is_some_and(|(_, v)| auth::matches_token(self.token.as_bytes(), v.as_bytes())) {
            return reply(
                stream,
                "401 Unauthorized",
                None,
                "WWW-Authenticate: Bearer\r\n",
            );
        }
        match *method {
            "DELETE" => return reply(stream, "204 No Content", None, ""),
            "POST" => (),
            _ => {
                return reply(
                    stream,
                    "405 Method Not Allowed",
                    None,
                    "Allow: POST, DELETE\r\n",
                );
            }
        }
        if headers
            .get("expect")
            .is_some_and(|value| value.eq_ignore_ascii_case("100-continue"))
        {
            let mut writer = stream;
            writer.write_all(b"HTTP/1.1 100 Continue\r\n\r\n")?;
            writer.flush()?;
        }
        let bytes = match body(&mut reader, &headers, MAX_BODY) {
            Ok(bytes) => bytes,
            Err(e) => {
                return reply(
                    stream,
                    match e.kind() {
                        io::ErrorKind::FileTooLarge => "413 Payload Too Large",
                        io::ErrorKind::PermissionDenied => "403 Forbidden",
                        _ => "400 Bad Request",
                    },
                    None,
                    "",
                );
            }
        };
        let frame: Value = match serde_json::from_slice(&bytes) {
            Ok(v) => v,
            Err(_) => {
                return reply(
                    stream,
                    "400 Bad Request",
                    Some(protocol::rpc_error(&Value::Null, -32700, "parse error")),
                    "",
                );
            }
        };
        drop(bytes);
        if !(frame.is_object() || frame.as_array().is_some_and(|b| !b.is_empty())) {
            return reply(
                stream,
                "400 Bad Request",
                Some(protocol::rpc_error(&Value::Null, -32600, "invalid request")),
                "",
            );
        }
        let aborts = protocol::signal_aborts(&frame, &self.interrupt);
        let response = {
            let mut server = self
                .server
                .lock()
                .map_err(|_| io::Error::other("dispatcher stopped"))?;
            if self.stop.load(Ordering::Acquire) {
                drop(server);
                return reply(stream, "503 Service Unavailable", None, "");
            }
            server.dispatch_frame(&frame, aborts)
        };
        let value = match response {
            Ok(Some(value)) => value,
            Ok(None) => return reply(stream, "202 Accepted", None, ""),
            Err(_) => return reply(stream, "500 Internal Server Error", None, ""),
        };
        let init = protocol::requests(&value)
            .iter()
            .any(|r| r["result"]["serverInfo"].is_object());
        let extra = if init {
            format!("Mcp-Session-Id: {}\r\n", self.session_id)
        } else {
            String::new()
        };
        reply(stream, "200 OK", Some(value), &extra)
    }
}

pub struct HttpServerHandle {
    pub addr: SocketAddr,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<io::Result<()>>>,
}
impl HttpServerHandle {
    pub fn shutdown(mut self) -> io::Result<()> {
        self.request_stop();
        self.join()
    }
    fn request_stop(&self) {
        self.stop.store(true, Ordering::Release);
        // Wake blocking accept without a polling loop in the resident service.
        let _ = TcpStream::connect_timeout(&self.addr, Duration::from_secs(1));
    }
    pub fn wait(mut self) -> io::Result<()> {
        self.join()
    }
    fn join(&mut self) -> io::Result<()> {
        self.worker
            .take()
            .unwrap()
            .join()
            .map_err(|_| io::Error::other("HTTP listener panicked"))?
    }
}
impl Drop for HttpServerHandle {
    fn drop(&mut self) {
        if self.worker.is_some() {
            self.request_stop();
            let _ = self.join();
        }
    }
}

pub fn serve_http<F: SessionFactory<dyn SessionHandle + Send> + Send + 'static>(
    mut server: Server<F, dyn SessionHandle + Send>,
    addr: SocketAddr,
    token: String,
) -> io::Result<HttpServerHandle> {
    if !addr.ip().is_loopback() {
        return Err(auth::invalid("HTTP listener must bind a loopback address"));
    }
    auth::validate(&token)?;
    let listener = TcpListener::bind(addr)?;
    let addr = listener.local_addr()?;
    server.configure_hud("http");
    let stop = Arc::new(AtomicBool::new(false));
    let service = Service {
        interrupt: server.interrupt.clone(),
        server: Mutex::new(server),
        token,
        session_id: auth::generate_token()?,
        stop: stop.clone(),
    };

    let worker = thread::Builder::new()
        .name("mcp-http".into())
        .spawn(move || {
            thread::scope(|scope| {
                // Workers own the only strong socket reference once accepted. Weak
                // entries let shutdown wake active reads without pinning idle handles.
                let mut clients: Vec<Weak<TcpStream>> = Vec::new();
                let result = (|| -> io::Result<()> {
                    while !service.stop.load(Ordering::Acquire) {
                        let (stream, _) = match listener.accept() {
                            Ok(connection) => connection,
                            Err(e)
                                if matches!(
                                    e.kind(),
                                    io::ErrorKind::Interrupted
                                        | io::ErrorKind::WouldBlock
                                        | io::ErrorKind::ConnectionReset
                                        | io::ErrorKind::ConnectionAborted
                                ) =>
                            {
                                eprintln!("HTTP accept: {e}");
                                continue;
                            }
                            Err(e) => return Err(e),
                        };
                        if service.stop.load(Ordering::Acquire) {
                            break;
                        }
                        clients.retain(|socket| socket.strong_count() > 0);
                        let timeout = Some(Duration::from_secs(10));
                        if let Err(e) = stream.set_write_timeout(timeout) {
                            eprintln!("HTTP write timeout setup: {e}");
                            continue;
                        }
                        if clients.len() >= MAX_CONNECTIONS {
                            let _ = reply(&stream, "503 Service Unavailable", None, "");
                            continue;
                        }
                        if let Err(e) = stream.set_read_timeout(timeout) {
                            eprintln!("HTTP read timeout setup: {e}");
                            continue;
                        }
                        let socket = Arc::new(stream);
                        let client = socket.clone();
                        let service = &service;
                        match thread::Builder::new().spawn_scoped(scope, move || {
                            let _ = service.connection(&client);
                        }) {
                            Ok(_) => clients.push(Arc::downgrade(&socket)),
                            Err(e) => {
                                eprintln!("HTTP connection worker: {e}");
                                let _ = reply(&socket, "503 Service Unavailable", None, "");
                            }
                        }
                    }
                    Ok(())
                })();
                drop(listener);
                service.stop.store(true, Ordering::Release);
                service.interrupt.lock().unwrap().request();
                for socket in clients.iter().filter_map(Weak::upgrade) {
                    let _ = socket.shutdown(Shutdown::Read);
                }
                result
            })
        })?;
    Ok(HttpServerHandle {
        addr,
        stop,
        worker: Some(worker),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncated_chunk_allocates_only_for_received_bytes() {
        let mut data = Vec::new();
        let err = append_body(&mut &b"x"[..], &mut data, MAX_BODY).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::UnexpectedEof);
        assert_eq!(data, b"x");
        assert!(data.capacity() < 64 * 1024);

        let mut chunks = &b"1000000\r\nx"[..];
        let headers = Headers::from([("transfer-encoding".into(), "chunked".into())]);
        assert_eq!(
            body(&mut chunks, &headers, MAX_BODY).unwrap_err().kind(),
            io::ErrorKind::UnexpectedEof
        );
    }
}
