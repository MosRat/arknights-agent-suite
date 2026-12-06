use arknights_observe::data::sha256_hex;
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    path::PathBuf,
    process::{Command, Output, Stdio},
    sync::{Arc, Mutex},
    thread,
};

struct Fixture(PathBuf);
impl Fixture {
    fn new(label: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("arknights-sync-{label}-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let fixture = Self(root);
        fixture.source("stage");
        fixture.run(
            &[
                "pack-data",
                "--input",
                ".",
                "--output",
                "maps.json.gz",
                "--manifest",
                "manifest.json",
                "--source",
                "test",
            ],
            true,
        );
        fixture
    }

    fn source(&self, id: &str) {
        let data = json!([{"stageId":id,"levelId":"nested/map","code":"T-1","name":null,
            "width":1,"height":1,"tiles":[[{"tileKey":"tile_end","heightType":0,"buildableType":0}]],
            "view":[[0,-5,-8],[1,-5,-9]]}]);
        fs::write(self.0.join("levels.json"), data.to_string()).unwrap();
    }

    fn cmd(&self) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_arknights-mcp"));
        cmd.current_dir(&self.0)
            .env_remove("ARKNIGHTS_DATA_DIR")
            .env_remove("ARKNIGHTS_DATA_MANIFEST_URL")
            .env("LOCALAPPDATA", &self.0)
            .env("XDG_DATA_HOME", &self.0)
            .env("HOME", &self.0)
            .env("NO_PROXY", "127.0.0.1")
            .env("no_proxy", "127.0.0.1");
        cmd
    }

    fn run(&self, args: &[&str], success: bool) -> Output {
        let result = self.cmd().args(args).output().unwrap();
        assert_eq!(
            result.status.success(),
            success,
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(result.stdout.is_empty());
        result
    }

    fn map(&self, mut command: Command, id: &str) -> Value {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let request = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{
            "name":"stage_map_info","arguments":{"stage_id":id}
        }});
        writeln!(child.stdin.take().unwrap(), "{request}").unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success());
        let response: Value = serde_json::from_slice(&output.stdout).unwrap();
        serde_json::from_str(response["result"]["content"][0]["text"].as_str().unwrap()).unwrap()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn offline_pack_sync_is_idempotent_and_rejects_wrong_hash() {
    let fixture = Fixture::new("offline");
    let bytes = fs::read(fixture.0.join("maps.json.gz")).unwrap();
    let hash = sha256_hex(&bytes);
    let cache = fixture.0.join("arknights-agent-suite/data");
    let path = cache.join("stage-pack.json.gz");
    let args = [
        "sync-data",
        "--from-file",
        "maps.json.gz",
        "--sha256",
        &hash,
    ];
    fixture.run(&args, true);
    let modified = fs::metadata(&path).unwrap().modified().unwrap();
    fixture.run(&args, true);
    assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), modified);
    let result = fixture.run(
        &[
            "sync-data",
            "--from-file",
            "maps.json.gz",
            "--sha256",
            &"0".repeat(64),
        ],
        false,
    );
    assert!(String::from_utf8_lossy(&result.stderr).contains("SHA-256"));
    assert_eq!(fs::read(path).unwrap(), bytes);
    let manifest: Value =
        serde_json::from_slice(&fs::read(cache.join("manifest.json")).unwrap()).unwrap();
    assert_eq!(manifest["sha256"], hash);
}

#[test]
fn native_mcp_finds_cache_and_respects_data_overrides() {
    let fixture = Fixture::new("locations");
    fixture.run(&["sync-data", "--from-file", "maps.json.gz"], true);
    assert_eq!(fixture.map(fixture.cmd(), "stage")["width"], 1);
    fixture.source("override");
    fixture.run(
        &["pack-data", "--input", ".", "--output", "override.json"],
        true,
    );
    let mut env = fixture.cmd();
    env.env("ARKNIGHTS_DATA_DIR", "override.json");
    assert_eq!(fixture.map(env, "override")["width"], 1);
    let mut cli = fixture.cmd();
    cli.env("ARKNIGHTS_DATA_DIR", "override.json")
        .args(["--data-dir", "maps.json.gz"]);
    assert_eq!(fixture.map(cli, "stage")["width"], 1);
    #[cfg(unix)]
    {
        let out = fixture
            .cmd()
            .env_remove("XDG_DATA_HOME")
            .args(["sync-data", "--from-file", "maps.json.gz"])
            .output()
            .unwrap();
        assert!(out.status.success());
        assert!(
            fixture
                .0
                .join(".local/share/arknights-agent-suite/data/stage-pack.json.gz")
                .is_file()
        );
    }
}

#[test]
fn online_sync_verifies_download_skips_current_and_repairs_corrupt_cache() {
    let fixture = Fixture::new("online");
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let address = listener.local_addr().unwrap();
    let paths = Arc::new(Mutex::new(Vec::new()));
    let requests = Arc::clone(&paths);
    let directory = fixture.0.clone();
    let server = thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut request = String::new();
            BufReader::new(&stream).read_line(&mut request).unwrap();
            if request.is_empty() {
                break;
            }
            let path = request.split_whitespace().nth(1).unwrap();
            requests.lock().unwrap().push(path.to_owned());
            let (status, body) = match path {
                "/release/manifest.json" => {
                    ("200 OK", fs::read(directory.join("manifest.json")).unwrap())
                }
                "/release/maps.json.gz" => {
                    ("200 OK", fs::read(directory.join("maps.json.gz")).unwrap())
                }
                _ => ("404 Not Found", Vec::new()),
            };
            write!(
                stream,
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            )
            .unwrap();
            stream.write_all(&body).unwrap();
        }
    });
    let mirror = format!("http://{address}/release");
    let args = ["sync-data", "--mirror", &mirror, "--output", "cache"];
    fixture.run(&args, true);
    fixture.run(&args, true);
    let manifest_url = format!("{mirror}/manifest.json");
    fixture.run(
        &[
            "sync-data",
            "--manifest-url",
            &manifest_url,
            "--output",
            "cache",
            "--force",
        ],
        true,
    );
    let cached = fixture.0.join("cache/stage-pack.json.gz");
    let original = fs::read(&cached).unwrap();
    fs::write(&cached, b"damaged cache").unwrap();
    fixture.run(&args, true);
    assert_eq!(fs::read(&cached).unwrap(), original);
    fs::write(fixture.0.join("maps.json.gz"), b"damaged download").unwrap();
    let mut force = args.to_vec();
    force.push("--force");
    fixture.run(&force, false);
    assert_eq!(fs::read(&cached).unwrap(), original);
    drop(TcpStream::connect(address).unwrap());
    server.join().unwrap();
    let paths = paths.lock().unwrap();
    assert_eq!(
        paths
            .iter()
            .filter(|p| p.ends_with("manifest.json"))
            .count(),
        5
    );
    assert_eq!(
        paths.iter().filter(|p| p.ends_with("maps.json.gz")).count(),
        4
    );
}
