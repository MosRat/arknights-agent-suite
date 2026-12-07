use serde_json::{Value, json};
use std::{
    io::Write,
    process::{Command, Stdio},
};

const BIN: &str = env!("CARGO_BIN_EXE_arknights-mcp");

#[test]
fn native_stdio_is_exclusively_json_rpc_even_on_bad_input() {
    let mut child = Command::new(BIN)
        .arg("--read-only")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    for (id, method, params) in [
        (
            1,
            "initialize",
            json!({"protocolVersion":"2024-11-05","clientInfo":{"name":"test","version":"1"},"capabilities":{}}),
        ),
        (2, "tools/list", json!({})),
        (
            3,
            "tools/call",
            json!({"name":"plan_validate","arguments":{"plan_json":{"stage_name":"test","actions":[]}}}),
        ),
    ] {
        writeln!(
            stdin,
            "{}",
            json!({"jsonrpc":"2.0","id":id,"method":method,"params":params})
        )
        .unwrap();
    }
    writeln!(stdin, "bad JSON").unwrap();
    stdin.write_all(&[0xff, b'\n']).unwrap();
    writeln!(
        stdin,
        "{}",
        json!({"jsonrpc":"2.0","id":"after-error","method":"ping"})
    )
    .unwrap();
    drop(stdin);
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let lines: Vec<Value> = std::str::from_utf8(&out.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(lines.len(), 6);
    for (i, response) in lines.iter().enumerate() {
        assert_eq!(response["jsonrpc"], "2.0");
        if i < 3 {
            assert_eq!(response["id"], i + 1);
        }
    }
    assert_eq!(lines[0]["result"]["protocolVersion"], "2024-11-05");
    assert_eq!(lines[1]["result"]["tools"].as_array().unwrap().len(), 25);
    let validation: Value =
        serde_json::from_str(lines[2]["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(validation["valid"], true);
    assert_eq!(lines[3]["error"]["code"], -32700);
    assert_eq!(lines[4]["error"]["code"], -32700);
    assert_eq!(lines[5]["id"], "after-error");
    assert_eq!(lines[5]["result"], json!({}));
}

#[test]
fn cli_help_version_and_usage_errors_leave_stdout_empty() {
    for (arg, success) in [
        ("--help", true),
        ("-h", true),
        ("--version", true),
        ("-V", true),
        ("--audit-log", false),
        ("--unknown", false),
    ] {
        let out = Command::new(BIN).arg(arg).output().unwrap();
        assert_eq!(out.status.success(), success);
        assert!(!out.stderr.is_empty());
        assert!(out.stdout.is_empty());
    }
}

#[test]
fn missing_directory_does_not_consume_a_mode_switch() {
    let out = Command::new(BIN)
        .args(["--data-dir", "--read-only"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(out.stdout.is_empty());
}
