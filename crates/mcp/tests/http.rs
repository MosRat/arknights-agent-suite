#[path = "../../runtime/tests/common/mod.rs"]
mod common;
use arknights_mcp::{
    http::{HttpServerHandle, serve_http},
    *,
};
use arknights_observe::{analysis::scanner::BattleState::*, data::StageData};
use arknights_runtime::{AgentSession, SessionConfig};
use common::*;
use serde_json::{Value, json};
use std::{
    fs,
    io::{self, BufRead, BufReader, Cursor, Read, Write},
    net::{SocketAddr, TcpStream},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};

const BIN: &str = env!("CARGO_BIN_EXE_arknights-mcp");
const TOKEN: &str = "http-integration-test";
struct Factory(Mock);
impl SessionFactory<dyn SessionHandle + Send> for Factory {
    fn attach(&mut self, opts: &AttachOptions) -> io::Result<Attachment<dyn SessionHandle + Send>> {
        let mut s = AgentSession::new_unscoped(
            self.0.clone(),
            self.0.clone(),
            SessionConfig {
                slot_count: 2,
                ..Default::default()
            },
        );
        if !opts.stage_id.is_empty() {
            s.set_stage(&opts.stage_id, board());
        }
        Ok(Attachment {
            session: Box::new(s),
            info: json!({}),
        })
    }
    fn stage_data(&mut self, id: &str, dir: Option<&Path>) -> io::Result<StageData> {
        assert_eq!(id, "test");
        assert_eq!(dir, Some(Path::new("mock-resource")));
        Ok(board())
    }
}
fn start(mock: &Mock, opts: ServerOptions) -> HttpServerHandle {
    serve_http(
        Server::new(Factory(mock.clone()), opts).unwrap(),
        "127.0.0.1:0".parse().unwrap(),
        TOKEN.into(),
    )
    .unwrap()
}

#[test]
fn hud_tracks_stage_and_pending_abort_across_http_batch_and_reattach() {
    use hud::{CallOutcome, EntryState, HudEvent, HudHandle, HudState};
    let mut server =
        Server::new(Factory(Mock::new(paused(1, 0), vec![])), Default::default()).unwrap();
    let (hud, events) = HudHandle::channel();
    server.set_hud(hud);
    let service = serve_http(server, "127.0.0.1:0".parse().unwrap(), TOKEN.into()).unwrap();
    let batch = json!([
        call(1, "session_attach", json!({})),
        call(
            2,
            "session_set_stage",
            json!({"stage_id":"test","data_dir":"mock-resource"})
        ),
        call(3, "session_abort", json!({"reason":"operator stop"}))
    ]);
    let response = post(service.addr, batch).json();
    let stage = data(&response[1]["result"]);
    assert_eq!(stage["stage_id"], "test");
    let mut state = HudState::default();
    for event in events.try_iter() {
        state.apply(event);
    }
    assert_eq!(state.transport, "http");
    assert!(state.aborted);
    assert_eq!(state.abort_reason.as_deref(), Some("operator stop"));
    assert_eq!(state.stage_id.as_deref(), Some("test"));
    assert_eq!(state.state_rev, stage["state_rev"].as_u64());
    assert_eq!(state.entries.len(), 3);
    assert_eq!(state.entries[0].tool, "session_abort");
    assert!(matches!(
        state.entries[0].state,
        EntryState::Finished {
            outcome: CallOutcome::Aborted,
            ..
        }
    ));
    tool(service.addr, "session_attach", json!({"read_only":true}));
    let events: Vec<_> = events.try_iter().collect();
    assert!(events.iter().any(|e| matches!(
        e,
        HudEvent::Attached {
            read_only: true,
            stage_id: None,
            ..
        }
    )));
    for event in events {
        state.apply(event);
    }
    assert!(state.read_only && !state.aborted && state.stage_id.is_none());
    service.shutdown().unwrap();
}
struct Response {
    status: u16,
    headers: String,
    body: String,
}
impl Response {
    fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap()
    }
}
fn raw(addr: SocketAddr, request: &str) -> Response {
    let mut stream = TcpStream::connect(addr).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    stream.write_all(request.as_bytes()).unwrap();
    read_response(stream)
}
fn read_response(mut stream: TcpStream) -> Response {
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    let (headers, body) = response.split_once("\r\n\r\n").unwrap();
    Response {
        status: headers.split_whitespace().nth(1).unwrap().parse().unwrap(),
        headers: headers.into(),
        body: body.into(),
    }
}
fn post(addr: SocketAddr, frame: Value) -> Response {
    let body = frame.to_string();
    raw(
        addr,
        &format!(
            "POST /mcp HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Bearer {TOKEN}\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        ),
    )
}
fn call(id: u64, name: &str, args: Value) -> Value {
    json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":name,"arguments":args}})
}
fn data(result: &Value) -> Value {
    serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap()
}
fn tool(addr: SocketAddr, name: &str, args: Value) -> Value {
    let response = post(addr, call(1, name, args));
    assert_eq!(response.status, 200);
    data(&response.json()["result"])
}
fn tmp(ext: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "arknights-m6-{}.{ext}",
        auth::generate_token().unwrap()
    ))
}

#[test]
fn loopback_security_and_http_framing() {
    let server = Server::new(HttpNativeFactory, Default::default()).unwrap();
    assert_eq!(
        serve_http(server, "0.0.0.0:0".parse().unwrap(), TOKEN.into())
            .err()
            .unwrap()
            .kind(),
        io::ErrorKind::InvalidInput
    );
    let h = start(&Mock::new(paused(1, 0), vec![]), Default::default());
    let request = |method, headers| raw(h.addr, &format!("{method} HTTP/1.1\r\n{headers}\r\n\r\n"));
    for method in ["GET /mcp", "DELETE /mcp", "POST /mcp"] {
        for headers in [
            "Host: localhost",
            "Host: localhost:2607\r\nAuthorization: Bearer incorrect",
        ] {
            assert_eq!(request(method, headers).status, 401);
        }
    }
    for headers in [
        "Host: example.org",
        "Host: localhost.example.org",
        "Host: localhost\r\nHost: example.org",
        "Host: localhost\r\nOrigin: null\r\nOrigin: null",
        "Host: localhost\r\nOrigin:",
        "Host: [::1]:2607\r\noRiGiN: null",
    ] {
        for method in ["GET /health", "POST /mcp"] {
            assert_eq!(request(method, headers).status, 403);
        }
    }
    let health = request("GET /health", "Host: [::1]:42");
    assert_eq!(health.status, 200);
    assert_eq!(
        health.json(),
        json!({"ok":true,"service":"arknights-mcp","version":env!("CARGO_PKG_VERSION")})
    );
    let headers = format!("Host: localhost\r\nAuthorization: Bearer {TOKEN}");
    assert_eq!(
        raw(
            h.addr,
            &format!("DELETE /mcp HTTP/1.1\r\n{headers}\r\n\r\n")
        )
        .status,
        204
    );
    assert_eq!(
        raw(h.addr, &format!("GET /mcp HTTP/1.1\r\n{headers}\r\n\r\n")).status,
        405
    );
    assert_eq!(
        raw(
            h.addr,
            &format!("POST /mcp HTTP/1.1\r\n{headers}\r\nContent-Length: 16777217\r\n\r\n")
        )
        .status,
        413
    );
    assert_eq!(raw(h.addr,&format!("POST /mcp HTTP/1.1\r\n{headers}\r\nTransfer-Encoding: chunked\r\nContent-Length: 0\r\n\r\n")).status,400);
    let init = json!({"jsonrpc":"2.0","id":2,"method":"initialize","params":{"protocolVersion":"2025-03-26"}}).to_string();
    let (a, b) = init.split_at(10);
    let response = raw(
        h.addr,
        &format!(
            "POST /mcp HTTP/1.1\r\n{headers}\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n{a}\r\n{:x}\r\n{b}\r\n0\r\n\r\n",
            a.len(),
            b.len()
        ),
    );
    assert_eq!(response.status, 200);
    let session_line = response
        .headers
        .lines()
        .find(|l| l.starts_with("Mcp-Session-Id: "))
        .expect("Mcp-Session-Id header")
        .to_owned();
    assert_eq!(response.json()["result"]["protocolVersion"], "2025-03-26");
    let notification = json!({"jsonrpc":"2.0","method":"notifications/initialized"});
    let ack = post(h.addr, notification.clone());
    assert_eq!((ack.status, ack.body.as_str()), (202, ""));
    assert_eq!(
        post(h.addr, json!([notification.clone(), notification.clone()])).status,
        202
    );
    assert_eq!(post(h.addr, json!([])).status, 400);
    let batch = post(
        h.addr,
        json!([notification,{"jsonrpc":"2.0","id":3,"method":"tools/list"}]),
    )
    .json();
    assert_eq!(batch.as_array().unwrap().len(), 1);
    assert_eq!(batch[0]["result"]["tools"].as_array().unwrap().len(), 28);
    let addr = h.addr;
    h.shutdown().unwrap();
    // On Linux under parallel tests, another test may immediately reuse the released
    // ephemeral port. Verify either nothing listens on `addr` or it is a different server.
    if let Ok(mut stream) = TcpStream::connect(addr) {
        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
        let req = format!(
            "POST /mcp HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Bearer {TOKEN}\r\nContent-Length: {}\r\n\r\n{init}",
            init.len()
        );
        if stream.write_all(req.as_bytes()).is_ok() {
            let mut buf = String::new();
            let _ = stream.read_to_string(&mut buf);
            assert!(
                !buf.contains(&session_line),
                "shutdown server still answered with original session on {addr}"
            );
        }
    }
}

#[test]
fn expect_continue_follows_authentication_and_precedes_the_body() {
    let h = start(&Mock::new(paused(1, 0), vec![]), Default::default());
    let body = json!({"jsonrpc":"2.0","method":"ping","id":"x".repeat(1024)}).to_string();
    let headers = format!(
        "Host: {}\r\nExpect: 100-CoNtInUe\r\nContent-Length: {}\r\n",
        h.addr,
        body.len()
    );
    assert_eq!(
        raw(h.addr, &format!("POST /mcp HTTP/1.1\r\n{headers}\r\n")).status,
        401
    );
    let headers = format!("{headers}Authorization: Bearer {TOKEN}\r\n\r\n");
    assert_eq!(
        raw(h.addr, &format!("GET /mcp HTTP/1.1\r\n{headers}")).status,
        405
    );
    let mut stream = TcpStream::connect(h.addr).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    write!(stream, "POST /mcp HTTP/1.1\r\n{headers}").unwrap();
    const INTERIM: &[u8] = b"HTTP/1.1 100 Continue\r\n\r\n";
    let mut received = [0; INTERIM.len()];
    stream.read_exact(&mut received).unwrap();
    assert_eq!(received, INTERIM);
    stream.write_all(body.as_bytes()).unwrap();
    let response = read_response(stream);
    assert_eq!(response.status, 200);
    assert_eq!(response.json()["result"], json!({}));
}

#[test]
fn navigate_from_menu_save_grid_then_enter_deploy_export_and_replay() {
    let m = Mock::new(
        obs(1, 0, NotInBattle),
        vec![
            obs(2, 0, BeforeOrAfterBattle),
            obs(3, 0, BattleBegin),
            obs(4, 0, TwoXRunning),
            obs(5, 0, TwoXPaused),
            paused(6, 0),
            paused(7, 0),
            paused(8, 0),
            paused(10, 0),
            paused(11, 0),
        ],
    );
    let h = start(&m, Default::default());
    let t = |name, args| tool(h.addr, name, args);
    let attached = t("session_attach", json!({}));
    assert_eq!(attached.get("stage_id"), Some(&Value::Null));
    let rev = &attached["state_rev"];
    assert_eq!(t("stage_map_info", json!({}))["code"], "NoStageLoaded");
    let resource = post(h.addr,json!({"jsonrpc":"2.0","id":2,"method":"resources/read","params":{"uri":"arknights://stage/map"}})).json();
    assert_eq!(resource["error"]["data"]["code"], "NoStageLoaded");
    let path = tmp("png");
    let screen = post(
        h.addr,
        call(
            2,
            "observe_screen",
            json!({"max_width":160,"include_image":false,"save_path":path}),
        ),
    )
    .json();
    assert_eq!(screen["result"]["content"].as_array().unwrap().len(), 1);
    assert_eq!(data(&screen["result"])["saved_path"], json!(path));
    let mut reader = png::Decoder::new(Cursor::new(fs::read(&path).unwrap()))
        .read_info()
        .unwrap();
    let mut rgb = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut rgb).unwrap();
    assert_eq!((info.width, info.height), (160, 90));
    assert_eq!(&rgb[(160 * 70 + 80) * 3..][..3], &[166, 196, 205]);
    fs::remove_file(path).unwrap();
    let click = t(
        "ui_click",
        json!({"point":[0.1,0.9],"expected_rev":rev,"settle_ms":0}),
    );
    assert_eq!(click["target_pixel"], json!([32, 161]));
    let map = t(
        "session_set_stage",
        json!({"stage_id":"test","data_dir":"mock-resource"}),
    );
    assert_eq!(map["stage_width"], 3);
    assert!(map["state_rev"].as_u64().unwrap() > click["state_rev"].as_u64().unwrap());
    let entered = t("stage_enter", json!({"expected_rev":map["state_rev"]}));
    assert_eq!(entered["confirmed_frame"], 0);
    assert_eq!(
        t("observe_state", json!({}))["sample"]["battle_state"],
        "1x_paused"
    );
    let click = |allow| {
        t(
            "ui_click",
            json!({"point":[1,1],"coords":"pixels","allow_in_battle":allow,"settle_ms":0,"expected_rev":entered["state_rev"]}),
        )
    };
    assert_eq!(click(false)["code"], "PreBarrierFailed");
    let ok = click(true);
    let deploy = t(
        "battle_deploy",
        json!({"slot_index":0,"tile":TILE,"direction":"Right","expected_rev":ok["state_rev"]}),
    );
    assert_eq!(deploy["confirmed_frame"], 0);
    let exported = t("trace_export_plan", json!({}));
    assert_eq!(exported["valid"], true);
    // Start a fresh battle at the same frame before replaying the recorded deployment.
    m.publish(obs(9, 0, BeforeOrAfterBattle));
    let outside = t("observe_state", json!({}));
    let next = t("stage_enter", json!({"expected_rev":outside["state_rev"]}));
    assert_eq!(next["confirmed_frame"], 0);
    assert_eq!(t("session_status", json!({}))["recorded_actions"], 0);
    assert_eq!(t("observe_state", json!({}))["deployed"], json!({}));
    let report = t("plan_replay", json!({"plan_json":exported["plan"]}));
    assert_eq!(report["outcome"], "Completed", "{report}");
    assert_eq!(report["action_results"][0]["status"], "Confirmed");
}

#[test]
fn read_only_and_dry_run_apply_to_navigation_and_screen_files() {
    for read_only in [true, false] {
        let m = Mock::new(obs(1, 0, NotInBattle), vec![]);
        let h = start(
            &m,
            ServerOptions {
                read_only,
                dry_run: true,
                ..Default::default()
            },
        );
        let t = |name, args| tool(h.addr, name, args);
        t("session_attach", json!({}));
        let rev = t(
            "session_set_stage",
            json!({"stage_id":"test","data_dir":"mock-resource"}),
        )["state_rev"]
            .clone();
        assert!(rev.is_u64());
        let path = tmp("png");
        let s = t(
            "observe_screen",
            json!({"save_path":path,"include_image":false}),
        );
        assert!(!path.exists());
        for r in [
            t("stage_enter", json!({"expected_rev":rev})),
            t("ui_click", json!({"point":[0.3,0.4],"expected_rev":rev})),
        ] {
            if read_only {
                assert_eq!(r["code"], "ReadOnly");
            } else {
                assert_eq!(r["dry_run"], true);
            }
        }
        if read_only {
            assert_eq!(s["code"], "ReadOnly");
        } else {
            assert_eq!(s["saved"], false);
        }
        assert!(m.log().inputs.is_empty());
    }
}

#[test]
fn http_abort_interrupts_enter_and_restart_before_dispatch_lock() {
    for (name, state) in [("stage_enter", NotInBattle), ("stage_restart", OneXPaused)] {
        let m = Mock::new(obs(1, 0, state), vec![]);
        let (tx, started) = mpsc::channel();
        m.notify_on_wait(tx);
        let h = start(&m, Default::default());
        let addr = h.addr;
        let attached = tool(addr, "session_attach", json!({}));
        let slow =
            thread::spawn(move || tool(addr, name, json!({"expected_rev":attached["state_rev"]})));
        started.recv_timeout(Duration::from_secs(3)).unwrap();
        let response = post(addr, json!([call(3, "session_abort", json!({}))])).json();
        assert_eq!(data(&response[0]["result"])["aborted"], true);
        assert_eq!(slow.join().unwrap()["code"], "Aborted");
        assert_eq!(m.log().inputs.len(), 1);
    }
}
struct Process(Child);
impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
fn proxy(url: &str, file: &Path) -> Process {
    Process(
        Command::new(BIN)
            .args(["--proxy", url, "--token-file"])
            .arg(file)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    )
}
#[test]
fn proxy_to_native_http_process_uses_generated_token_and_clean_stdio() {
    let file = tmp("token");
    let mut daemon = Process(
        Command::new(BIN)
            .args(["--http", "127.0.0.1:0", "--token-file"])
            .arg(&file)
            .stderr(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut log = BufReader::new(daemon.0.stderr.take().unwrap());
    let mut banner = String::new();
    log.read_line(&mut banner).unwrap();
    let url = banner.trim().strip_prefix("Listening on ").expect(&banner);
    let token = fs::read_to_string(&file).unwrap();
    assert_eq!(token.trim().len(), 64);
    assert!(token.trim().bytes().all(|c| c.is_ascii_hexdigit()));
    let mut second = String::new();
    log.read_line(&mut second).unwrap();
    assert!(second.contains(file.to_str().unwrap()) && !second.contains(token.trim()));
    let mut client = proxy(url, &file);
    let mut input = client.0.stdin.take().unwrap();
    for v in [
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26"}}),
        json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
        json!({"jsonrpc":"2.0","id":3,"method":"tools/list"}),
    ] {
        writeln!(input, "{v}").unwrap();
    }
    drop(input);
    let output: Vec<Value> = BufReader::new(client.0.stdout.take().unwrap())
        .lines()
        .map(|s| serde_json::from_str(&s.unwrap()).unwrap())
        .collect();
    assert!(client.0.wait().unwrap().success());
    assert_eq!(output.len(), 2);
    assert_eq!(output[0]["result"]["serverInfo"]["name"], "arknights-mcp");
    assert_eq!(output[1]["result"]["tools"].as_array().unwrap().len(), 28);
    fs::remove_file(file).unwrap();
}
#[test]
fn proxy_abort_uses_a_second_connection_while_request_is_in_flight() {
    let m = Mock::new(obs(1, 0, NotInBattle), vec![]);
    let (tx, started) = mpsc::channel();
    m.notify_on_wait(tx);
    let h = start(&m, Default::default());
    let file = tmp("token");
    fs::write(&file, TOKEN).unwrap();
    let mut client = proxy(&format!("http://{}/mcp", h.addr), &file);
    let mut input = client.0.stdin.take().unwrap();
    let mut output = BufReader::new(client.0.stdout.take().unwrap()).lines();
    writeln!(input, "{}", call(1, "session_attach", json!({}))).unwrap();
    let attached: Value = serde_json::from_str(&output.next().unwrap().unwrap()).unwrap();
    let rev = data(&attached["result"])["state_rev"].clone();
    writeln!(
        input,
        "{}",
        call(
            2,
            "stage_enter",
            json!({"expected_rev":rev,"timeout_ms":3000})
        )
    )
    .unwrap();
    started.recv_timeout(Duration::from_secs(3)).unwrap();
    writeln!(input, "{}", call(3, "session_abort", json!({}))).unwrap();
    drop(input);
    let mut replies: Vec<Value> = output
        .map(|s| serde_json::from_str(&s.unwrap()).unwrap())
        .collect();
    replies.sort_by_key(|r| r["id"].as_u64());
    assert_eq!(replies.len(), 2);
    assert_eq!(data(&replies[0]["result"])["code"], "Aborted");
    assert_eq!(data(&replies[1]["result"])["aborted"], true);
    assert!(client.0.wait().unwrap().success());
    fs::remove_file(file).unwrap();
}

#[test]
fn proxy_refuses_remote_urls_and_cli_requires_credentials() {
    for url in [
        "http://example.org:2607/mcp",
        "http://localhost.example.org/mcp",
        "http://user@localhost/mcp",
        "https://localhost/mcp",
        "http://localhost/mcp?x",
    ] {
        let err = run_proxy(url, TOKEN, Cursor::new(b""), Vec::new()).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
    }
    for url in [
        "http://localhost/mcp",
        "http://127.0.0.1:2607/mcp",
        "http://[::1]:2607/mcp",
    ] {
        run_proxy(url, TOKEN, Cursor::new(b""), Vec::new()).unwrap();
    }
    for args in [
        vec!["--proxy", "http://localhost/mcp"],
        vec![
            "--proxy",
            "http://localhost/mcp",
            "--http",
            "127.0.0.1:0",
            "--auth-token",
            TOKEN,
        ],
        vec!["--http", "192.0.2.1:0"],
        vec!["--auth-token", "--read-only"],
    ] {
        let out = Command::new(BIN)
            .args(args)
            .env_remove("ARKNIGHTS_MCP_TOKEN")
            .output()
            .unwrap();
        assert!(!out.status.success() && out.stdout.is_empty());
    }
}

#[test]
fn hud_flags_reject_proxy_and_conflicts_with_empty_stdout() {
    for flags in [
        &["--proxy", "http://localhost/mcp", "--hud"][..],
        &["--no-hud", "--proxy", "http://localhost/mcp"],
        &["--hud", "--no-hud"],
        &["--no-hud", "--hud"],
    ] {
        let output = Command::new(BIN)
            .args(flags)
            .args(["--auth-token", TOKEN])
            .output()
            .unwrap();
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
        assert!(
            String::from_utf8(output.stderr)
                .unwrap()
                .contains("exclusive")
        );
    }
}

#[test]
fn http_without_hud_serves_silently_after_credential_banner() {
    let mut daemon = Process(
        Command::new(BIN)
            .args(["--http", "127.0.0.1:0", "--no-hud", "--auth-token", TOKEN])
            .stderr(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut lines = BufReader::new(daemon.0.stderr.take().unwrap()).lines();
    let banner = lines.next().unwrap().unwrap();
    let addr = banner
        .strip_prefix("Listening on http://")
        .unwrap()
        .strip_suffix("/mcp")
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(lines.next().unwrap().unwrap(), "Bearer auth: configured");
    assert_eq!(tool(addr, "session_status", json!({}))["attached"], false);
    daemon.0.kill().unwrap();
    daemon.0.wait().unwrap();
    let mut stdout = Vec::new();
    daemon
        .0
        .stdout
        .take()
        .unwrap()
        .read_to_end(&mut stdout)
        .unwrap();
    assert!(stdout.is_empty());
    assert!(lines.next().is_none());
}

#[test]
fn stdio_with_hud_shuts_down_cleanly_on_eof() {
    let out = Command::new(BIN)
        .arg("--hud")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(out.status.success() && out.stdout.is_empty() && out.stderr.is_empty());
}

#[test]
fn explicit_missing_token_env_fails_for_http_and_proxy() {
    const MISSING: &str = "M6_TEST_MISSING_TOKEN";
    let file = tmp("token");
    fs::write(&file, TOKEN).unwrap();
    for args in [
        ["--http", "127.0.0.1:0"],
        ["--proxy", "http://localhost/mcp"],
    ] {
        let mut child = Process(
            Command::new(BIN)
                .args(args)
                .args(["--auth-token-env", MISSING, "--token-file"])
                .arg(&file)
                .env_remove(MISSING)
                .env("ARKNIGHTS_MCP_TOKEN", TOKEN)
                .stdin(Stdio::null())
                .stderr(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap(),
        );
        let mut diagnostic = String::new();
        BufReader::new(child.0.stderr.take().unwrap())
            .read_line(&mut diagnostic)
            .unwrap();
        assert!(diagnostic.contains(MISSING), "{diagnostic}");
        assert!(!child.0.wait().unwrap().success());
        let mut stdout = Vec::new();
        child
            .0
            .stdout
            .take()
            .unwrap()
            .read_to_end(&mut stdout)
            .unwrap();
        assert!(stdout.is_empty());
    }
    assert_eq!(fs::read_to_string(&file).unwrap(), TOKEN);
    fs::remove_file(file).unwrap();
}

#[test]
fn http_echoes_only_generated_tokens_without_a_file() {
    for args in [
        &["--auth-token", TOKEN][..],
        &["--auth-token-env", "M6_TEST_TOKEN"],
        &[],
    ] {
        let mut daemon = Process(
            Command::new(BIN)
                .args(["--http", "127.0.0.1:0"])
                .args(args)
                .env("M6_TEST_TOKEN", TOKEN)
                .stderr(Stdio::piped())
                .spawn()
                .unwrap(),
        );
        let mut lines = BufReader::new(daemon.0.stderr.take().unwrap()).lines();
        let banner = lines.next().unwrap().unwrap();
        assert!(banner.starts_with("Listening on ") && !banner.contains(TOKEN));
        let auth = lines.next().unwrap().unwrap();
        if args.is_empty() {
            let token = auth.strip_prefix("Bearer token: ").unwrap();
            assert_eq!(token.len(), 64);
            assert!(token.bytes().all(|b| b.is_ascii_hexdigit()));
        } else {
            assert_eq!(auth, "Bearer auth: configured");
        }
    }
}

#[test]
fn proxy_credential_precedence_and_file_rotation() {
    let m = Mock::new(paused(1, 0), vec![]);
    let h = start(&m, Default::default());
    let url = format!("http://{}/mcp", h.addr);
    let file = tmp("token");
    let credentials = auth::Credentials {
        file: Some(file.clone()),
        ..Default::default()
    };
    credentials.publish("old").unwrap();
    credentials.publish(TOKEN).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    for source in ["arg", "env", "file", "default"] {
        let mut cmd = Command::new(BIN);
        cmd.args(["--proxy", &url]);
        cmd.env(
            "ARKNIGHTS_MCP_TOKEN",
            if source == "default" { TOKEN } else { "wrong" },
        );
        if source != "default" {
            cmd.arg("--token-file").arg(&file);
        }
        if matches!(source, "arg" | "env") {
            fs::write(&file, "wrong").unwrap();
            cmd.args(["--auth-token-env", "M6_TEST_TOKEN"]).env(
                "M6_TEST_TOKEN",
                if source == "env" { TOKEN } else { "wrong" },
            );
        } else {
            fs::write(&file, format!("  {TOKEN}\n")).unwrap();
        }
        if source == "arg" {
            cmd.args(["--auth-token", TOKEN]);
        }
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        writeln!(
            child.stdin.take().unwrap(),
            "{}",
            json!({"jsonrpc":"2.0","id":1,"method":"ping"})
        )
        .unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success());
        assert_eq!(
            serde_json::from_slice::<Value>(&output.stdout).unwrap()["result"],
            json!({}),
            "{source}"
        );
    }
    fs::remove_file(file).unwrap();
}
