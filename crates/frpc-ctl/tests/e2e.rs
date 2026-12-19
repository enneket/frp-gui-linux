//! 端到端集成测试：本机起一个 frps + 一个 frpc，走 admin / store API。
//!
//! 需要 frp 二进制。找不到就跳过（不算失败），便于在没有二进制的机器上跑 CI。
//!
//! 二进制查找顺序：
//!   1. 环境变量 `FRP_BIN_DIR` 指向的目录
//!   2. 常见的本地解包目录
//!   3. PATH
//!
//! 覆盖：
//!   - frpc 能连上 frps，admin API 可用
//!   - 静态隧道（写进 frpc.toml）随进程启动生效
//!   - 通过 store API 新增 / 删除隧道后，**不重启 frpc** 就能在 /api/status 里看到

use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use frpc_ctl::admin::AdminClient;
use frpc_ctl::config::{self, FrpcConfig};
use frpc_ctl::model::{ProxyType, ServerInstance, Tunnel};
use frpc_ctl::store::StoreClient;

const TOKEN: &str = "e2e-token";
const ADMIN_PASS: &str = "e2e-pass";

/// 找一个可用的 frp 二进制；找不到返回 None（测试跳过）。
fn find_frp(name: &str) -> Option<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Ok(d) = std::env::var("FRP_BIN_DIR") {
        dirs.push(PathBuf::from(d));
    }
    dirs.push(PathBuf::from("/tmp/frp-e2e/frp_0.72.0_linux_amd64"));
    for dir in dirs {
        let p = dir.join(name);
        if p.is_file() {
            return Some(p);
        }
    }
    let path = std::env::var("PATH").unwrap_or_default();
    for dir in path.split(':') {
        let p = Path::new(dir).join(name);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

/// 找一个空闲端口。
fn free_port() -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = l.local_addr().unwrap().port();
    drop(l);
    port
}

/// 端口是否已经被监听。
fn port_open(port: u16) -> bool {
    let addr: SocketAddr = format!("127.0.0.1:{port}").parse().expect("addr");
    TcpStream::connect_timeout(&addr, Duration::from_millis(300)).is_ok()
}

fn wait_for<F: FnMut() -> bool>(timeout: Duration, mut f: F) -> bool {
    let start = Instant::now();
    while start.elapsed() < timeout {
        if f() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    false
}

/// 进程清理：退出测试时把子进程收掉。
struct Guard(Child);

impl Drop for Guard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn frpc_connects_and_store_adds_tunnel_live() {
    let (Some(frpc_bin), Some(frps_bin)) = (find_frp("frpc"), find_frp("frps")) else {
        eprintln!("跳过：没找到 frpc / frps 二进制（设 FRP_BIN_DIR 指向解包后的目录即可）");
        return;
    };
    eprintln!("frpc = {}", frpc_bin.display());
    eprintln!("frps = {}", frps_bin.display());

    let tmp = tempfile::tempdir().expect("tempdir");
    let dir = tmp.path();

    // ---- 起 frps ----
    let frps_port = free_port();
    let frps_toml = dir.join("frps.toml");
    let frps_conf = format!(
        "bindAddr = \"127.0.0.1\"\nbindPort = {frps_port}\n\
         auth.method = \"token\"\nauth.token = \"{TOKEN}\"\n\
         log.level = \"info\"\nlog.to = \"console\"\n"
    );
    std::fs::write(&frps_toml, frps_conf).expect("写 frps.toml");

    let frps = Command::new(&frps_bin)
        .arg("-c")
        .arg(&frps_toml)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("启动 frps");
    let _frps_guard = Guard(frps);
    assert!(
        wait_for(Duration::from_secs(30), || port_open(frps_port)),
        "frps 没有在 {frps_port} 上监听"
    );

    // ---- 起 frpc ----
    let admin_port = free_port();
    let mut instance = ServerInstance::new(
        ServerInstance::derive_id("127.0.0.1", frps_port),
        "e2e",
        "127.0.0.1",
    );
    instance.server_port = frps_port;
    instance.admin_port = admin_port;

    let store_path = dir.join("store.json");
    let frpc_toml = dir.join("frpc.toml");

    // 静态隧道写进配置，验证「配置里写的隧道」这条路
    let mut static_tunnel = Tunnel::new("static-tcp", ProxyType::Tcp, 9001);
    static_tunnel.remote_port = Some(free_port());

    let text = config::render(&FrpcConfig {
        server: &instance,
        token: Some(TOKEN),
        admin_password: ADMIN_PASS,
        store_path: &store_path,
        static_proxies: std::slice::from_ref(&static_tunnel),
    });
    config::write_atomic(&frpc_toml, text.as_bytes(), 0o600).expect("写 frpc.toml");

    let frpc = Command::new(&frpc_bin)
        .arg("-c")
        .arg(&frpc_toml)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("启动 frpc");
    let pid_before = frpc.id();
    let _frpc_guard = Guard(frpc);

    let admin = AdminClient::new(admin_port, "frp-gui-linux", ADMIN_PASS);

    // admin 接口起来 = frpc 已经连上 frps
    assert!(
        wait_for(Duration::from_secs(40), || admin.status().is_ok()),
        "frpc 连不上 frps（或 admin 接口没起来）"
    );

    let statuses = admin.status().expect("读状态");
    assert!(
        statuses.iter().any(|s| s.name == "static-tcp"),
        "静态隧道没出现：{statuses:?}"
    );

    // ---- store API 热新增隧道（不重启 frpc）----
    let store = StoreClient::new(AdminClient::new(admin_port, "frp-gui-linux", ADMIN_PASS));
    let mut live = Tunnel::new("live-tcp", ProxyType::Tcp, 9002);
    live.remote_port = Some(free_port());
    store.upsert(&live).expect("store API 新增隧道");

    let mut appeared = false;
    wait_for(Duration::from_secs(20), || {
        match admin.status() {
            Ok(list) => {
                appeared = list.iter().any(|s| s.name == "live-tcp");
                appeared
            }
            Err(_) => false,
        }
    });
    assert!(appeared, "store API 新增的隧道没有热生效");

    // 进程没被换掉（不是靠重启生效的）
    assert_eq!(pid_before, _frpc_guard.0.id(), "frpc 被重启了，热生效失败");

    // ---- 删除也走 store API ----
    store.delete("live-tcp").expect("store API 删除隧道");
    let mut gone = false;
    wait_for(Duration::from_secs(20), || {
        match admin.status() {
            Ok(list) => {
                gone = !list.iter().any(|s| s.name == "live-tcp");
                gone
            }
            Err(_) => false,
        }
    });
    assert!(gone, "store API 删除的隧道还在");
}
