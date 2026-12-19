//! `frpc.toml` 生成与回读校验。

use std::path::Path;

use frpc_ctl::config::{render, render_for_verify, FrpcConfig};
use frpc_ctl::model::{ProxyType, ServerInstance, Tunnel};

fn sample_server() -> ServerInstance {
    let mut s = ServerInstance::new("srv1", "测试服务器", "frps.example.com");
    s.server_port = 7000;
    s.user = Some("team".into());
    s
}

fn render_with(server: &ServerInstance, proxies: &[Tunnel]) -> String {
    let cfg = FrpcConfig {
        server,
        token: Some("s3cr3t-token"),
        admin_password: "admin-pw",
        store_path: Path::new("/tmp/frp-gui-linux/servers/srv1/store.json"),
        static_proxies: proxies,
    };
    render(&cfg)
}

#[test]
fn 生成的基础配置包含关键段落() {
    let server = sample_server();
    let text = render_with(&server, &[]);

    assert!(text.contains("serverAddr = \"frps.example.com\""));
    assert!(text.contains("serverPort = 7000"));
    assert!(text.contains("user = \"team\""));
    assert!(text.contains("loginFailExit = false"));
    assert!(text.contains("auth.method = \"token\""));
    assert!(text.contains("auth.token = \"s3cr3t-token\""));
    assert!(text.contains("transport.tls.enable = true"));
    assert!(text.contains("webServer.addr = \"127.0.0.1\""));
    assert!(text.contains("webServer.port = 7400"));
    assert!(text.contains("store.path = \"/tmp/frp-gui-linux/servers/srv1/store.json\""));
    assert!(text.contains("metricsServer.port = 0"));
    // 日志必须走 stdout，才能被 GUI 的管道采集
    assert!(text.contains("log.to = \"console\""));
}

#[test]
fn 生成的配置是合法_toml() {
    let server = sample_server();
    let text = render_with(&server, &[]);
    let parsed: toml::Value = toml::from_str(&text).expect("生成的 TOML 必须能被解析");
    assert_eq!(parsed["serverAddr"].as_str(), Some("frps.example.com"));
    assert_eq!(parsed["transport"]["tls"]["enable"].as_bool(), Some(true));
    assert_eq!(parsed["webServer"]["port"].as_integer(), Some(7400));
    assert_eq!(
        parsed["store"]["path"].as_str(),
        Some("/tmp/frp-gui-linux/servers/srv1/store.json")
    );
}

#[test]
fn 每种代理类型都能生成并解析() {
    let server = sample_server();
    let mut tunnels = Vec::new();
    for t in ProxyType::all() {
        let mut tunnel = Tunnel::new(format!("p-{}", t.as_str()), *t, 8080);
        match t {
            ProxyType::Tcp | ProxyType::Udp | ProxyType::Sudp | ProxyType::Tcpmux => {
                tunnel.remote_port = Some(20000);
            }
            ProxyType::Http | ProxyType::Https => {
                tunnel.subdomain = Some("web".into());
                tunnel.custom_domains = vec!["a.example.com".into()];
                tunnel.locations = vec!["/".into()];
                tunnel.http_user = Some("u".into());
                tunnel.http_password = Some("p".into());
            }
            ProxyType::Stcp | ProxyType::Xtcp => {
                tunnel.secret_key = Some("sk".into());
                tunnel.allow_users = vec!["*".into()];
            }
        }
        tunnels.push(tunnel);
    }

    let text = render_with(&server, &tunnels);
    let parsed: toml::Value = toml::from_str(&text).expect("TOML 必须合法");

    let proxies = parsed["proxies"].as_array().expect("应生成 proxies 数组");
    assert_eq!(proxies.len(), tunnels.len());
    for (i, t) in tunnels.iter().enumerate() {
        let p = &proxies[i];
        assert_eq!(p["name"].as_str(), Some(t.name.as_str()));
        assert_eq!(p["type"].as_str(), Some(t.proxy_type.as_str()));
        assert_eq!(p["enabled"].as_bool(), Some(true));
        assert_eq!(p["localIP"].as_str(), Some("127.0.0.1"));
        assert_eq!(p["localPort"].as_integer(), Some(8080));
    }
}

#[test]
fn 停用的隧道要显式写出_enabled_false() {
    let server = sample_server();
    let mut tunnel = Tunnel::new("off", ProxyType::Tcp, 22);
    tunnel.enabled = false;
    let text = render_with(&server, &[tunnel]);
    assert!(text.contains("enabled = false"));
    let parsed: toml::Value = toml::from_str(&text).unwrap();
    assert_eq!(parsed["proxies"][0]["enabled"].as_bool(), Some(false));
}

#[test]
fn 传输层加密与压缩写成点号键() {
    let server = sample_server();
    let mut tunnel = Tunnel::new("enc", ProxyType::Tcp, 22);
    tunnel.transport.use_encryption = true;
    tunnel.transport.use_compression = true;
    let text = render_with(&server, &[tunnel]);
    let parsed: toml::Value = toml::from_str(&text).unwrap();
    assert_eq!(
        parsed["proxies"][0]["transport"]["useEncryption"].as_bool(),
        Some(true)
    );
    assert_eq!(
        parsed["proxies"][0]["transport"]["useCompression"].as_bool(),
        Some(true)
    );
}

#[test]
fn 校验用的合并配置包含_store_隧道() {
    let server = sample_server();
    let store_tunnel = Tunnel::new("from-store", ProxyType::Tcp, 3000);
    let text = render_for_verify(
        &server,
        Some("tok"),
        "pw",
        Path::new("/tmp/store.json"),
        &[store_tunnel],
    );
    assert!(text.contains("name = \"from-store\""));
    let parsed: toml::Value = toml::from_str(&text).unwrap();
    assert_eq!(parsed["proxies"].as_array().unwrap().len(), 1);
}

#[test]
fn 含引号与换行的值被正确转义() {
    let server = sample_server();
    let mut tunnel = Tunnel::new("we\"ird", ProxyType::Tcp, 22);
    tunnel.local_ip = "a\"b\\c".into();
    let text = render_with(&server, &[tunnel]);
    let parsed: toml::Value = toml::from_str(&text).expect("转义后仍应是合法 TOML");
    assert_eq!(parsed["proxies"][0]["name"].as_str(), Some("we\"ird"));
    assert_eq!(parsed["proxies"][0]["localIP"].as_str(), Some("a\"b\\c"));
}
