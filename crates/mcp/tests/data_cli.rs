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
            .env_remove("ARKNIGHTS_GAMEDATA_DIR")
            .env_remove("ARKNIGHTS_INTEL_MANIFEST_URL")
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

    fn map(&self, command: Command, id: &str) -> Value {
        self.call_tool(command, "stage_map_info", json!({"stage_id":id}))
    }

    fn call_tool(&self, mut command: Command, name: &str, args: Value) -> Value {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let request = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{
            "name":name,"arguments":args
        }});
        writeln!(child.stdin.take().unwrap(), "{request}").unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let response: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_ne!(response["result"]["isError"], true, "{response}");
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

#[test]
fn pack_intel_filters_and_sync_intel_installs_with_sha256_verification() {
    let f = Fixture::new("intel-cli");
    let gd = f.0.join("src_gd").join("zh_CN").join("gamedata");
    let excel = gd.join("excel");
    let levels = gd.join("levels");
    fs::create_dir_all(levels.join("obt/main")).unwrap();
    fs::create_dir_all(levels.join("enemydata")).unwrap();
    fs::create_dir_all(&excel).unwrap();

    fs::write(
        excel.join("range_table.json"),
        json!({"1-1":{"grids":[{"row":0,"col":0},{"row":0,"col":1}]}}).to_string(),
    )
    .unwrap();
    fs::write(
        excel.join("character_table.json"),
        json!({
            "char_151_myrtle": {
                "name": "桃金娘",
                "profession": "PIONEER",
                "rarity": "TIER_4",
                "phases": [{"rangeId":"1-1","maxLevel":70,"attributesKeyFrames":[{"level":1,"data":{"maxHp":1000,"atk":300,"def":150,"cost":10,"blockCnt":1,"baseAttackTime":1.3,"respawnTime":70}}]}],
                "skills": [{"skillId":"skchr_myrtle_1"}]
            },
            "token_10000": {
                "name": "召唤物",
                "profession": "TOKEN",
                "rarity": "TIER_1",
                "phases": []
            }
        })
        .to_string(),
    )
    .unwrap();
    fs::write(
        excel.join("skill_table.json"),
        json!({
            "skchr_myrtle_1": {
                "levels": [{"name":"支援号令","description":"回复{cost}点费用","skillType":"MANUAL","duration":8.0,"spData":{"spType":"INCREASE_WITH_TIME","spCost":22,"initSp":13,"maxChargeTime":1},"blackboard":[{"key":"cost","value":14.0}]}]
            }
        })
        .to_string(),
    )
    .unwrap();
    fs::write(
        excel.join("enemy_handbook_table.json"),
        json!({"enemyData":{"enemy_1000_gopro":{"enemyIndex":"O1","name":"源石虫","enemyLevel":"NORMAL"}}}).to_string(),
    )
    .unwrap();
    fs::write(
        levels.join("enemydata/enemy_database.json"),
        json!({"enemies":[{"Key":"enemy_1000_gopro","Value":[{"level":0,"enemyData":{"name":{"m_defined":true,"m_value":"源石虫"},"attributes":{"maxHp":{"m_defined":true,"m_value":550.0}}}}]}]}).to_string(),
    )
    .unwrap();
    fs::write(
        excel.join("stage_table.json"),
        json!({
            "stages": {
                "main_01-07": {"stageId":"main_01-07","levelId":"Obt/Main/level_main_01-07","code":"1-7","name":"暴君","apCost":6},
                "roguelike_01": {"stageId":"roguelike_01","levelId":"Obt/Main/level_main_01-07","code":"RL-1","name":"肉鸽","apCost":0}
            }
        })
        .to_string(),
    )
    .unwrap();
    fs::write(
        levels.join("obt/main/level_main_01-07.json"),
        json!({
            "options":{"characterLimit":8,"maxLifePoint":3,"initialCost":10,"maxCost":99,"costIncreaseTime":1.0},
            "mapData":{"map":[[0,1],[0,1]]},
            "enemyDbRefs":[{"id":"enemy_1000_gopro","level":0}],
            "routes":[],
            "waves":[]
        })
        .to_string(),
    )
    .unwrap();

    f.run(
        &[
            "pack-intel",
            "--input",
            "src_gd",
            "--output",
            "intel-pack.json.gz",
            "--manifest",
            "intel-manifest.json",
            "--stage-prefixes",
            "main_",
            "--source",
            "test-gd",
        ],
        true,
    );
    let manifest: Value =
        serde_json::from_slice(&fs::read(f.0.join("intel-manifest.json")).unwrap()).unwrap();
    assert_eq!(manifest["stage_count"], 1);
    assert_eq!(manifest["operator_count"], 1);
    assert_eq!(manifest["enemy_count"], 1);
    let hash = manifest["sha256"].as_str().unwrap();

    // Wrong SHA-256 is rejected.
    f.run(
        &[
            "sync-intel",
            "--from-file",
            "intel-pack.json.gz",
            "--sha256",
            &"0".repeat(64),
            "--output",
            "intel_cache",
        ],
        false,
    );
    assert!(!f.0.join("intel_cache").join("intel-pack.json.gz").exists());

    // Valid SHA-256 installs cleanly.
    f.run(
        &[
            "sync-intel",
            "--from-file",
            "intel-pack.json.gz",
            "--sha256",
            hash,
            "--output",
            "intel_cache",
        ],
        true,
    );
    assert!(f.0.join("intel_cache").join("intel-pack.json.gz").is_file());
    assert!(f.0.join("intel_cache").join("manifest.json").is_file());

    // Install into the default per-user intel cache (no --output), then verify native MCP
    // auto-discovers it over stdio without any --gamedata-dir or env vars.
    f.run(
        &[
            "sync-intel",
            "--from-file",
            "intel-pack.json.gz",
            "--sha256",
            hash,
        ],
        true,
    );
    let stage = f.call_tool(f.cmd(), "intel_stage", json!({"stage_id":"1-7"}));
    assert_eq!(stage["detail_level"], "full");
    assert_eq!(stage["stage_id"], "main_01-07");
    assert_eq!(stage["enemies"][0]["name"], "源石虫");

    // Passing a stage map pack via --data-dir must NOT shadow the default intel cache.
    let mut with_map_pack = f.cmd();
    with_map_pack.args(["--data-dir", "maps.json.gz"]);
    let op = f.call_tool(
        with_map_pack,
        "intel_operator",
        json!({"operator":"桃金娘"}),
    );
    assert_eq!(op["detail_level"], "full");
    assert_eq!(op["id"], "char_151_myrtle");
    assert_eq!(op["skills"][0]["description"], "回复14点费用");

    // Explicit --gamedata-dir pointing directly to a pack file also works.
    let mut explicit = f.cmd();
    explicit.args(["--gamedata-dir", "intel-pack.json.gz"]);
    let enemy = f.call_tool(explicit, "intel_enemy", json!({"enemy":"源石虫"}));
    assert_eq!(enemy["stats"]["max_hp"], 550);
}
