//! store 载荷形态：文件用扁平 JSON，API 用嵌套 ProxyDefinition。

use frpc_ctl::model::{ProxyType, Tunnel};

#[test]
fn 扁平形态带_type_判别字段() {
    let tunnel = Tunnel::new("ssh", ProxyType::Tcp, 22);
    let v = tunnel.to_flat_json();
    assert_eq!(v["type"].as_str(), Some("tcp"));
    assert_eq!(v["name"].as_str(), Some("ssh"));
    assert_eq!(v["localIP"].as_str(), Some("127.0.0.1"));
    assert_eq!(v["localPort"].as_u64(), Some(22));
}

#[test]
fn 扁平形态总是显式带_enabled() {
    let mut tunnel = Tunnel::new("x", ProxyType::Tcp, 22);
    tunnel.enabled = false;
    let v = tunnel.to_flat_json();
    // frp 侧是 *bool + omitempty，false 必须显式给出才会生效
    assert_eq!(v["enabled"].as_bool(), Some(false));
    assert!(v.as_object().unwrap().contains_key("enabled"));
}

#[test]
fn api_形态是嵌套的_proxy_definition() {
    let tunnel = Tunnel::new("ssh", ProxyType::Tcp, 22);
    let v = tunnel.to_store_api_json();
    assert_eq!(v["name"].as_str(), Some("ssh"));
    assert_eq!(v["type"].as_str(), Some("tcp"));
    // 恰好一个类型块，且块名与 type 一致
    let obj = v.as_object().unwrap();
    let blocks: Vec<&String> = obj
        .keys()
        .filter(|k| k.as_str() != "name" && k.as_str() != "type")
        .collect();
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0], "tcp");
    assert_eq!(v["tcp"]["localPort"].as_u64(), Some(22));
}

#[test]
fn api_形态对每种类型都用对应块名() {
    for t in ProxyType::all() {
        let tunnel = Tunnel::new("p", *t, 80);
        let v = tunnel.to_store_api_json();
        assert!(
            v.as_object().unwrap().contains_key(t.as_str()),
            "{} 类型缺少 {} 块",
            t.as_str(),
            t.as_str()
        );
    }
}

#[test]
fn 扁平_json_可以还原成隧道() {
    let mut tunnel = Tunnel::new("web", ProxyType::Http, 8080);
    tunnel.subdomain = Some("web".into());
    tunnel.custom_domains = vec!["a.com".into()];
    tunnel.locations = vec!["/api".into()];
    tunnel.remote_port = Some(20001);
    tunnel.transport.use_encryption = true;

    let v = tunnel.to_flat_json();
    let back = Tunnel::from_flat_json(&v).expect("应能还原");
    assert_eq!(back, tunnel);
}

#[test]
fn 非法的_json_返回_none() {
    let v = serde_json::json!({"name": "x"});
    assert!(Tunnel::from_flat_json(&v).is_none());
    let v = serde_json::json!({"name": "x", "type": "nope"});
    assert!(Tunnel::from_flat_json(&v).is_none());
}
