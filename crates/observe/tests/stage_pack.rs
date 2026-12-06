use arknights_observe::data::{
    ExternalMaaResourceProvider, ResourceProvider, StagePack, StagePackManifest,
    install_stage_pack, pack_stage_directory, sha256_hex,
};
use serde_json::{Value, json};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

struct Fixture(PathBuf);
impl Fixture {
    fn new(name: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("arknights-map-{name}-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let maps = root.join("Arknights-Tile-Pos");
        fs::create_dir(&maps).unwrap();
        let entry = json!({"stageId":"stage","filename":"map.json","code":"T-1"});
        fs::write(
            maps.join("overview.json"),
            json!({"stage":entry,"alias":entry}).to_string(),
        )
        .unwrap();
        fs::write(
            maps.join("map.json"),
            json!({
                "width":1,"height":1,"view":[[0,-5,-8],[1,-5,-9]],
                "tiles":[[{"tileKey":"tile_road","heightType":0,"buildableType":1}]],
                "upstreamExtra":{"preserved":true}
            })
            .to_string(),
        )
        .unwrap();
        Self(root)
    }

    fn pack(&self, name: &str) -> (Vec<u8>, StagePackManifest) {
        let out = self.0.join(name);
        let manifest =
            pack_stage_directory(&self.0, &out, Some(&self.0.join("manifest.json")), "test")
                .unwrap();
        (fs::read(out).unwrap(), manifest)
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn nist_sha256_vectors_cover_padding_and_multiple_blocks() {
    for (input, expected) in [
        (
            &b""[..],
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
        ),
        (
            b"abc",
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        ),
        (
            b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq",
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1",
        ),
        (
            &vec![b'a'; 1_000_000],
            "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0",
        ),
    ] {
        assert_eq!(sha256_hex(input), expected);
    }
}

fn check_stage(path: &Path) {
    let mut provider = ExternalMaaResourceProvider::new(path);
    assert_eq!(provider.stage_index().unwrap().len(), 2);
    assert_eq!(provider.stage("T-1").unwrap().map.width, 1);
    assert_eq!(provider.stage("alias").unwrap().view[1], [1., -5., -9.]);
}

#[test]
fn deterministic_pack_and_all_provider_layouts() {
    let fixture = Fixture::new("layouts");
    let root = &fixture.0;
    let maps = root.join("Arknights-Tile-Pos");
    check_stage(root);
    check_stage(&maps);
    let (plain, _) = fixture.pack("stage-pack.json");
    // Library callers can still edit Value fields. Preserve the v1 serializer's
    // compact sorted objects even when the source file uses a different order.
    let legacy: StagePack = serde_json::from_slice(&plain).unwrap();
    let source = &legacy.levels["map.json"];
    let reordered = format!(
        "{{\n  \"width\": {}, \"tiles\": {}, \"height\": {}, \"view\": {}, \"upstreamExtra\": {}\n}}",
        source["width"], source["tiles"], source["height"], source["view"], source["upstreamExtra"]
    );
    fs::write(maps.join("map.json"), reordered).unwrap();
    assert_eq!(
        fixture.pack("stage-pack.json").0,
        serde_json::to_vec(&legacy).unwrap()
    );
    let duplicate = String::from_utf8(plain.clone())
        .unwrap()
        .replace("\"width\":1", "\"width\":0,\"width\":1");
    let hand_authored = root.join("duplicate.json");
    fs::write(&hand_authored, duplicate).unwrap();
    check_stage(&hand_authored);
    let raw: Value = serde_json::from_slice(&plain).unwrap();
    assert_eq!(
        raw["levels"]["map.json"]["upstreamExtra"]["preserved"],
        true
    );
    check_stage(root);
    check_stage(&root.join("stage-pack.json"));
    let (bytes, manifest) = fixture.pack("stage-pack.json.gz");
    assert_eq!(manifest.stage_count, 2);
    assert_eq!(manifest.level_count, 1);
    assert_eq!(manifest.sha256, sha256_hex(&bytes));
    assert_eq!(manifest.size_bytes, bytes.len() as u64);
    assert_eq!(bytes[4..8], [0; 4]);
    let out = root.join("stage-pack.json.gz");
    let sidecar = root.join("manifest.json");
    let first_manifest = fs::read(&sidecar).unwrap();
    pack_stage_directory(&maps, &out, Some(&sidecar), "test").unwrap();
    assert_eq!(bytes, fs::read(&out).unwrap());
    assert_eq!(first_manifest, fs::read(sidecar).unwrap());
    check_stage(&out);
    check_stage(root);
}

#[test]
fn invalid_inputs_leave_cached_pack_and_manifest_intact() {
    let fixture = Fixture::new("install");
    let (bytes, manifest) = fixture.pack("stage-pack.json.gz");
    let sidecar = serde_json::to_vec(&manifest).unwrap();
    let cache = fixture.0.join("cache");
    assert_eq!(
        install_stage_pack(&bytes, Some(&manifest.sha256), Some(&sidecar), &cache).unwrap(),
        manifest
    );
    let check_rejection = |bytes: &[u8], hash: Option<&str>, manifest: Option<&[u8]>| {
        assert_eq!(
            install_stage_pack(bytes, hash, manifest, &cache)
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidData
        );
    };
    check_rejection(&bytes, Some(&"0".repeat(64)), None);
    check_rejection(&bytes[..bytes.len() - 3], None, None);
    let mut damaged = bytes.clone();
    damaged.extend_from_slice(b"junk");
    check_rejection(&damaged, None, None);
    let mut wrong: Value = serde_json::from_slice(&sidecar).unwrap();
    wrong["level_count"] = 99.into();
    check_rejection(&bytes, None, Some(&serde_json::to_vec(&wrong).unwrap()));
    let (plain, _) = fixture.pack("pack.json");
    let original: Value = serde_json::from_slice(&plain).unwrap();
    for (pointer, change) in [
        ("/schema_version", json!(2)),
        ("/source_license", json!("unknown")),
        ("/overview", json!({})),
        ("/overview/alias/filename", json!("missing.json")),
        ("/levels/map.json/width", json!(2)),
        ("/levels/map.json/view", json!([])),
    ] {
        let mut raw = original.clone();
        *raw.pointer_mut(pointer).unwrap() = change;
        check_rejection(&serde_json::to_vec(&raw).unwrap(), None, None);
    }
    assert_eq!(fs::read(cache.join("stage-pack.json.gz")).unwrap(), bytes);
    assert_eq!(
        serde_json::from_slice::<StagePackManifest>(
            &fs::read(cache.join("manifest.json")).unwrap()
        )
        .unwrap(),
        manifest
    );
    let plain_install =
        install_stage_pack(&plain, Some(&sha256_hex(&plain)), None, &cache).unwrap();
    let installed = fs::read(cache.join("stage-pack.json.gz")).unwrap();
    assert_eq!(&installed[..2], &[0x1f, 0x8b]);
    assert_eq!(sha256_hex(&installed), plain_install.sha256);
    check_stage(&cache);
}

#[test]
fn split_pack_rejects_path_traversal_and_unusable_geometry() {
    let fixture = Fixture::new("paths");
    let maps = fixture.0.join("Arknights-Tile-Pos");
    let path = maps.join("overview.json");
    for name in [
        "../outside.json",
        r"..\outside.json",
        "/nested/map.json",
        "map.json:stream",
        "map.json",
    ] {
        fs::write(
            &path,
            json!({"stage":{"stageId":"stage","filename":name}}).to_string(),
        )
        .unwrap();
        fs::write(maps.join("map.json"), "{}").unwrap();
        let out = fixture.0.join("out.gz");
        assert_eq!(
            pack_stage_directory(&maps, &out, None, "test")
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidData
        );
        assert!(!out.exists());
    }
}

#[test]
fn competing_installs_publish_matching_files_and_failed_replace_restores_manifest() {
    let fixture = Fixture::new("transaction");
    let (first, _) = fixture.pack("first.gz");
    let second_path = fixture.0.join("second.gz");
    pack_stage_directory(&fixture.0, &second_path, None, "second source").unwrap();
    let second = fs::read(second_path).unwrap();
    let cache = fixture.0.join("cache");
    let start = std::sync::Barrier::new(2);
    std::thread::scope(|scope| {
        for bytes in [&first, &second] {
            scope.spawn(|| {
                start.wait();
                install_stage_pack(bytes, None, None, &cache).unwrap();
            });
        }
    });
    let pack = cache.join("stage-pack.json.gz");
    let manifest = cache.join("manifest.json");
    let original = fs::read(&manifest).unwrap();
    let parsed: StagePackManifest = serde_json::from_slice(&original).unwrap();
    assert_eq!(parsed.sha256, sha256_hex(&fs::read(&pack).unwrap()));

    fs::remove_file(&pack).unwrap();
    fs::create_dir(&pack).unwrap();
    assert!(install_stage_pack(&first, None, None, &cache).is_err());
    assert_eq!(fs::read(manifest).unwrap(), original);
    assert!(
        fs::read_dir(cache).unwrap().all(|e| !e
            .unwrap()
            .file_name()
            .to_string_lossy()
            .ends_with(".tmp"))
    );
}
