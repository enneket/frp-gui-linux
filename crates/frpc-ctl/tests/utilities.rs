//! 二进制校验、凭据存储、store 文件读写等周边工具。

use frpc_ctl::admin::base64_encode;
use frpc_ctl::binary::{asset_name, parse_checksums, sha256_file, verify_sha256};
use frpc_ctl::credentials::Credentials;
use frpc_ctl::model::{ProxyType, Tunnel};
use frpc_ctl::store::StoreFile;

#[test]
fn 发行包名符合官方命名() {
    let name = asset_name("0.72.0").expect("当前平台应受支持");
    assert!(name.starts_with("frp_0.72.0_linux_"));
    assert!(name.ends_with(".tar.gz"));
}

#[test]
fn 解析_sha256_清单() {
    let text = "\
096ef4ab7c89ce8893713eaad644fa1b6462ac97d2ae97b5a47890e0780ba3d4  frp_0.72.0_linux_amd64.tar.gz
d1e2f3a4b5c6d7e8f9a0b1c2d3e4f5a6b7c8d9e0f1a2b3c4d5e6f7a8b9c0d1e2  frp_0.72.0_linux_arm64.tar.gz
# 注释行
";
    let table = parse_checksums(text);
    assert_eq!(table.len(), 2);
    assert_eq!(
        table.get("frp_0.72.0_linux_amd64.tar.gz").map(|s| s.len()),
        Some(64)
    );
    assert!(table.contains_key("frp_0.72.0_linux_arm64.tar.gz"));
}

#[test]
fn 清单支持二进制模式的星号前缀() {
    let text = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef *frp_x.tar.gz\n";
    let table = parse_checksums(text);
    assert!(table.contains_key("frp_x.tar.gz"));
}

#[test]
fn 忽略格式非法的行() {
    let text = "notahash frp_x.tar.gz\ndeadbeef frp_y.tar.gz\n";
    let table = parse_checksums(text);
    assert!(table.is_empty());
}

#[test]
fn sha256_校验成功与失败() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("payload.bin");
    std::fs::write(&file, b"hello frp").unwrap();

    let sum = sha256_file(&file).unwrap();
    assert_eq!(sum.len(), 64);
    verify_sha256(&file, &sum).expect("摘要一致时应通过");

    let err = verify_sha256(&file, &"0".repeat(64)).unwrap_err();
    assert!(err.to_string().contains("SHA256"));
}

#[test]
fn base64_编码符合标准() {
    assert_eq!(base64_encode(b""), "");
    assert_eq!(base64_encode(b"f"), "Zg==");
    assert_eq!(base64_encode(b"fo"), "Zm8=");
    assert_eq!(base64_encode(b"foo"), "Zm9v");
    assert_eq!(base64_encode(b"foob"), "Zm9vYg==");
    assert_eq!(base64_encode(b"fooba"), "Zm9vYmE=");
    assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
}

#[test]
fn 凭据文件以_0600_落盘并能读回() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("credentials");

    let mut creds = Credentials::default();
    creds.set("srv1", "token-a");
    creds.save(&path).unwrap();

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "凭据文件必须是 0600");
    }

    let loaded = Credentials::load(&path).unwrap();
    assert_eq!(loaded.get("srv1"), Some("token-a"));
}

#[test]
fn 凭据文件不存在时返回空集合() {
    let dir = tempfile::tempdir().unwrap();
    let creds = Credentials::load(&dir.path().join("nope")).unwrap();
    assert!(creds.tokens.is_empty());
}

#[test]
fn store_文件能增删改并读回() {
    let dir = tempfile::tempdir().unwrap();
    let store = StoreFile::new(dir.path().join("store.json"));

    assert!(store.read().unwrap().is_empty());

    let mut a = Tunnel::new("a", ProxyType::Tcp, 1000);
    a.remote_port = Some(20000);
    store.upsert(&a).unwrap();

    let mut b = Tunnel::new("b", ProxyType::Udp, 2000);
    b.remote_port = Some(20001);
    store.upsert(&b).unwrap();

    let all = store.read().unwrap();
    assert_eq!(all.len(), 2);

    // 改 a 的本地端口
    let mut a2 = a.clone();
    a2.local_port = 1234;
    store.upsert(&a2).unwrap();
    let all = store.read().unwrap();
    assert_eq!(all.len(), 2, "同名应覆盖而不是新增");
    assert_eq!(all.iter().find(|t| t.name == "a").unwrap().local_port, 1234);

    store.remove("a").unwrap();
    let all = store.read().unwrap();
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].name, "b");
}

#[test]
fn store_文件内容是_frp_能读的扁平形态() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.json");
    let store = StoreFile::new(&path);
    store.upsert(&Tunnel::new("x", ProxyType::Tcp, 22)).unwrap();

    let text = std::fs::read_to_string(&path).unwrap();
    let raw: serde_json::Value = serde_json::from_str(&text).unwrap();
    let proxies = raw["proxies"].as_array().unwrap();
    assert_eq!(proxies.len(), 1);
    assert_eq!(proxies[0]["type"].as_str(), Some("tcp"));
    assert_eq!(proxies[0]["name"].as_str(), Some("x"));
    assert_eq!(proxies[0]["localPort"].as_u64(), Some(22));
}

#[test]
fn 波浪号路径会被展开成主目录() {
    // XDG 变量没设置时，配置目录必须落在 $HOME 底下，
    // 而不是字面量 "~/.config/..." 这种相对路径。
    let expanded = frpc_ctl::paths::expand_home(std::path::Path::new("~/.config/frp-gui-linux"));
    let home = frpc_ctl::paths::home_dir();
    assert!(
        !expanded.to_string_lossy().contains('~'),
        "波浪号没展开: {expanded:?}"
    );
    assert_eq!(expanded, home.join(".config").join("frp-gui-linux"));

    // 不带波浪号的路径原样返回
    let plain = std::path::Path::new("/tmp/x");
    assert_eq!(frpc_ctl::paths::expand_home(plain), plain);
}
