//! frpc admin API 客户端。
//!
//! 对应 frp v0.72 的路由（源码 `client/api_router.go`）：
//! `GET /healthz`（免鉴权）、`GET /api/status`、`GET /api/reload`、`POST /api/stop`、
//! `GET|PUT /api/config`，以及启用 store 时的 `/api/store/proxies` 增删改查。

use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};

/// 单条代理的运行状态。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ProxyStatus {
    pub name: String,
    #[serde(rename = "type")]
    pub proxy_type: String,
    pub status: String,
    #[serde(default)]
    pub err: String,
    #[serde(rename = "local_addr", default)]
    pub local_addr: String,
    #[serde(default)]
    pub plugin: String,
    #[serde(rename = "remote_addr", default)]
    pub remote_addr: String,
    /// "store" 或 "config"，即这条隧道来自哪一层配置。
    #[serde(default)]
    pub source: String,
}

impl ProxyStatus {
    /// 是否处于运行中。
    pub fn is_running(&self) -> bool {
        self.status.eq_ignore_ascii_case("running")
    }
}

/// admin API 客户端。
#[derive(Clone)]
pub struct AdminClient {
    base: String,
    auth: Option<String>,
    agent: ureq::Agent,
}

impl std::fmt::Debug for AdminClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AdminClient")
            .field("base", &self.base)
            .field("auth", &self.auth.is_some())
            .finish()
    }
}

impl AdminClient {
    pub fn new(port: u16, user: &str, password: &str) -> Self {
        let auth = if user.is_empty() && password.is_empty() {
            None
        } else {
            Some(format!(
                "Basic {}",
                base64_encode(format!("{user}:{password}").as_bytes())
            ))
        };
        let agent = ureq::Agent::config_builder()
            // 关掉「非 2xx 即错误」，这样能把服务端返回的错误正文带出来，
            // 用于区分 token 不匹配 / 配置非法等具体原因。
            .http_status_as_error(false)
            // 本地 admin 接口也要有上限，异常时不能无限拖住调用方。
            .timeout_connect(Some(Duration::from_secs(1)))
            .timeout_global(Some(Duration::from_secs(3)))
            .build()
            .new_agent();
        Self {
            base: format!("http://127.0.0.1:{port}"),
            auth,
            agent,
        }
    }

    pub(crate) fn request(&self, method: &str, path: &str, body: Option<&str>) -> Result<String> {
        let url = format!("{}{}", self.base, path);

        macro_rules! auth {
            ($b:expr) => {{
                let mut b = $b;
                if let Some(a) = &self.auth {
                    b = b.header("Authorization", a);
                }
                b
            }};
        }

        let resp = match (method, body) {
            ("GET", _) => auth!(self.agent.get(&url)).call(),
            ("DELETE", _) => auth!(self.agent.delete(&url)).call(),
            ("POST", Some(b)) => auth!(self.agent.post(&url)).send(b),
            ("POST", None) => auth!(self.agent.post(&url)).send_empty(),
            ("PUT", Some(b)) => auth!(self.agent.put(&url)).send(b),
            ("PUT", None) => auth!(self.agent.put(&url)).send_empty(),
            (m, _) => bail!("不支持的 HTTP 方法 {m}"),
        };

        let resp = match resp {
            Ok(r) => r,
            Err(e) => {
                return Err(anyhow!("{e}")).context(format!("admin API {method} {path} 请求失败"))
            }
        };

        let status = resp.status().as_u16();
        let text = resp.into_body().read_to_string().unwrap_or_default();
        if !(200..300).contains(&status) {
            bail!("admin API {method} {path} 返回 {status}: {text}");
        }
        Ok(text)
    }

    /// 健康检查（不需要鉴权）。
    pub fn healthz(&self) -> Result<bool> {
        let url = format!("{}/healthz", self.base);
        match self.agent.get(&url).call() {
            Ok(r) => Ok(r.status().as_u16() == 200),
            Err(e) => Err(anyhow!("{e}")).context("healthz 请求失败"),
        }
    }

    /// 所有代理的状态。
    pub fn status(&self) -> Result<Vec<ProxyStatus>> {
        let text = self.request("GET", "/api/status", None)?;
        let raw: serde_json::Value = serde_json::from_str(&text)
            .with_context(|| format!("解析 /api/status 响应失败: {text}"))?;
        let mut out = Vec::new();
        if let Some(map) = raw.as_object() {
            for (kind, list) in map {
                let Some(items) = list.as_array() else {
                    continue;
                };
                for item in items {
                    let mut st: ProxyStatus = serde_json::from_value(item.clone())
                        .with_context(|| format!("解析代理状态失败: {item}"))?;
                    if st.proxy_type.is_empty() {
                        st.proxy_type = kind.clone();
                    }
                    out.push(st);
                }
            }
        }
        out.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(out)
    }

    /// 热重载配置。
    pub fn reload(&self) -> Result<()> {
        self.request("GET", "/api/reload?strictConfig=true", None)?;
        Ok(())
    }

    /// 让 frpc 自行退出。
    pub fn stop(&self) -> Result<()> {
        self.request("POST", "/api/stop", None)?;
        Ok(())
    }

    /// 读取当前生效的配置文本。
    pub fn get_config(&self) -> Result<String> {
        self.request("GET", "/api/config", None)
    }

    /// 覆盖当前配置。
    pub fn put_config(&self, content: &str) -> Result<()> {
        self.request("PUT", "/api/config", Some(content))?;
        Ok(())
    }
}

/// 连通性预检的结果。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reachability {
    /// TCP 可达。
    Reachable,
    /// DNS 解析失败。
    DnsFailure(String),
    /// 连接被拒绝 / 超时 / 不可达。
    ConnectFailure(String),
}

/// 只做 TCP 层的连通性判断（不涉及 token 与 TLS 握手）。
pub fn probe_tcp(host: &str, port: u16, timeout: Duration) -> Reachability {
    let addrs: Vec<SocketAddr> = match (host, port).to_socket_addrs() {
        Ok(it) => it.collect(),
        Err(e) => return Reachability::DnsFailure(e.to_string()),
    };
    let Some(addr) = addrs.first() else {
        return Reachability::DnsFailure("没有解析到任何地址".to_string());
    };
    match TcpStream::connect_timeout(addr, timeout) {
        Ok(_) => Reachability::Reachable,
        Err(e) => Reachability::ConnectFailure(e.to_string()),
    }
}

/// 探测本机某个端口是否空闲。
pub fn is_port_free(port: u16) -> bool {
    TcpStream::connect_timeout(
        &format!("127.0.0.1:{port}").parse().expect("valid addr"),
        Duration::from_millis(200),
    )
    .is_err()
}

/// 找一个空闲端口，从 `start` 起顺延。
pub fn find_free_port(start: u16, tries: u32) -> Option<u16> {
    (0..tries).find_map(|i| {
        let p = start.checked_add(i as u16)?;
        if is_port_free(p) {
            Some(p)
        } else {
            None
        }
    })
}

/// 标准 Base64 编码（仅用于 Basic Auth，避免额外依赖）。
pub fn base64_encode(data: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(TABLE[(n >> 18) as usize & 63] as char);
        out.push(TABLE[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            TABLE[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}
