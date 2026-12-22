//! 数据模型：服务器实例、隧道、应用配置。

use serde::{Deserialize, Serialize};

/// frp 支持的代理类型。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProxyType {
    Tcp,
    Udp,
    Http,
    Https,
    Stcp,
    Xtcp,
    Sudp,
    Tcpmux,
}

impl ProxyType {
    pub fn as_str(self) -> &'static str {
        match self {
            ProxyType::Tcp => "tcp",
            ProxyType::Udp => "udp",
            ProxyType::Http => "http",
            ProxyType::Https => "https",
            ProxyType::Stcp => "stcp",
            ProxyType::Xtcp => "xtcp",
            ProxyType::Sudp => "sudp",
            ProxyType::Tcpmux => "tcpmux",
        }
    }

    #[allow(clippy::should_implement_trait)]
    pub fn from_str(s: &str) -> Option<Self> {
        Some(match s {
            "tcp" => ProxyType::Tcp,
            "udp" => ProxyType::Udp,
            "http" => ProxyType::Http,
            "https" => ProxyType::Https,
            "stcp" => ProxyType::Stcp,
            "xtcp" => ProxyType::Xtcp,
            "sudp" => ProxyType::Sudp,
            "tcpmux" => ProxyType::Tcpmux,
            _ => return None,
        })
    }

    pub fn all() -> &'static [ProxyType] {
        &[
            ProxyType::Tcp,
            ProxyType::Udp,
            ProxyType::Http,
            ProxyType::Https,
            ProxyType::Stcp,
            ProxyType::Xtcp,
            ProxyType::Sudp,
            ProxyType::Tcpmux,
        ]
    }

    /// 该类型是否需要域名（subdomain / customDomains）。
    pub fn needs_domain(self) -> bool {
        matches!(self, ProxyType::Http | ProxyType::Https)
    }

    /// 该类型是否需要 secretKey（stcp / xtcp）。
    pub fn needs_secret(self) -> bool {
        matches!(self, ProxyType::Stcp | ProxyType::Xtcp)
    }

    /// 该类型是否需要 remotePort。
    pub fn needs_remote_port(self) -> bool {
        matches!(
            self,
            ProxyType::Tcp | ProxyType::Udp | ProxyType::Sudp | ProxyType::Tcpmux
        )
    }
}

fn default_true() -> bool {
    true
}

fn default_local_ip() -> String {
    "127.0.0.1".to_string()
}

/// 单条隧道的传输选项（对应 frp 的 `[proxies.transport]`）。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TunnelTransport {
    #[serde(default, skip_serializing_if = "is_false")]
    pub use_encryption: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub use_compression: bool,
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// 一条隧道（一条 frpc proxy）。
///
/// 字段命名与 frp 的 JSON 表示保持一致，便于直接转成 store API 载荷。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tunnel {
    pub name: String,
    #[serde(rename = "type")]
    pub proxy_type: ProxyType,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(rename = "localIP", default = "default_local_ip")]
    pub local_ip: String,
    #[serde(rename = "localPort")]
    pub local_port: u16,
    #[serde(
        rename = "remotePort",
        alias = "remote_port",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub remote_port: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subdomain: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub custom_domains: Vec<String>,
    #[serde(rename = "secretKey", default, skip_serializing_if = "Option::is_none")]
    pub secret_key: Option<String>,
    #[serde(rename = "allowUsers", default, skip_serializing_if = "Vec::is_empty")]
    pub allow_users: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub locations: Vec<String>,
    #[serde(rename = "httpUser", default, skip_serializing_if = "Option::is_none")]
    pub http_user: Option<String>,
    #[serde(
        rename = "httpPassword",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub http_password: Option<String>,
    #[serde(default)]
    pub transport: TunnelTransport,
}

impl Tunnel {
    /// 新建一条默认隧道。
    pub fn new(name: impl Into<String>, proxy_type: ProxyType, local_port: u16) -> Self {
        Self {
            name: name.into(),
            proxy_type,
            enabled: true,
            local_ip: default_local_ip(),
            local_port,
            remote_port: None,
            subdomain: None,
            custom_domains: Vec::new(),
            secret_key: None,
            allow_users: Vec::new(),
            locations: Vec::new(),
            http_user: None,
            http_password: None,
            transport: TunnelTransport::default(),
        }
    }

    /// 转成 frp 的**扁平** proxy JSON（与 `TypedProxyConfig` 的 JSON 形态一致）。
    ///
    /// 这是 `store.json` 文件里每个元素、以及 `frpc` 解码时依赖的形态：
    /// 顶层一个 `type` 判别字段决定用哪种代理配置。
    ///
    /// 关键点：`type` 是 frp 解码时的判别字段；`enabled` 必须显式给出，
    /// 否则 frp 侧的 `*bool` 语义会让 `false` 丢失。
    pub fn to_flat_json(&self) -> serde_json::Value {
        let mut map = serde_json::Map::new();
        map.insert("type".into(), self.proxy_type.as_str().into());
        map.insert("name".into(), self.name.clone().into());
        map.insert("enabled".into(), self.enabled.into());
        map.insert("localIP".into(), self.local_ip.clone().into());
        map.insert("localPort".into(), self.local_port.into());

        if let Some(p) = self.remote_port {
            map.insert("remotePort".into(), p.into());
        }
        if self.proxy_type.needs_domain() {
            if let Some(sub) = &self.subdomain {
                if !sub.is_empty() {
                    map.insert("subdomain".into(), sub.clone().into());
                }
            }
            if !self.custom_domains.is_empty() {
                map.insert(
                    "customDomains".into(),
                    serde_json::to_value(&self.custom_domains).unwrap_or_default(),
                );
            }
        }
        if self.proxy_type.needs_secret() {
            if let Some(k) = &self.secret_key {
                if !k.is_empty() {
                    map.insert("secretKey".into(), k.clone().into());
                }
            }
            if !self.allow_users.is_empty() {
                map.insert(
                    "allowUsers".into(),
                    serde_json::to_value(&self.allow_users).unwrap_or_default(),
                );
            }
        }
        if self.proxy_type == ProxyType::Http || self.proxy_type == ProxyType::Https {
            if !self.locations.is_empty() {
                map.insert(
                    "locations".into(),
                    serde_json::to_value(&self.locations).unwrap_or_default(),
                );
            }
            if let Some(u) = &self.http_user {
                if !u.is_empty() {
                    map.insert("httpUser".into(), u.clone().into());
                }
            }
            if let Some(p) = &self.http_password {
                if !p.is_empty() {
                    map.insert("httpPassword".into(), p.clone().into());
                }
            }
        }
        if self.transport.use_encryption || self.transport.use_compression {
            let mut t = serde_json::Map::new();
            if self.transport.use_encryption {
                t.insert("useEncryption".into(), true.into());
            }
            if self.transport.use_compression {
                t.insert("useCompression".into(), true.into());
            }
            map.insert("transport".into(), serde_json::Value::Object(t));
        }
        serde_json::Value::Object(map)
    }

    /// 转成 store **API** 的载荷形态 `ProxyDefinition`。
    ///
    /// 与文件里的扁平形态不同：API 要求顶层是 `{name, type, "<type>": {…}}`，
    /// 且恰好一个类型块、块名与 `type` 一致（源码 `client/http/model/proxy_definition.go`）。
    pub fn to_store_api_json(&self) -> serde_json::Value {
        let mut map = serde_json::Map::new();
        map.insert("name".into(), self.name.clone().into());
        map.insert("type".into(), self.proxy_type.as_str().into());
        map.insert(self.proxy_type.as_str().to_string(), self.to_flat_json());
        serde_json::Value::Object(map)
    }

    /// 从 frp 的扁平 JSON 还原隧道（用于读 store.json、解析 API 返回）。
    pub fn from_flat_json(value: &serde_json::Value) -> Option<Tunnel> {
        let obj = value.as_object()?;
        let proxy_type = ProxyType::from_str(obj.get("type")?.as_str()?)?;
        let name = obj.get("name")?.as_str()?.to_string();
        let local_port = obj.get("localPort").and_then(|v| v.as_u64()).unwrap_or(0) as u16;
        let mut t = Tunnel::new(name, proxy_type, local_port);
        if let Some(ip) = obj.get("localIP").and_then(|v| v.as_str()) {
            t.local_ip = ip.to_string();
        }
        if let Some(e) = obj.get("enabled").and_then(|v| v.as_bool()) {
            t.enabled = e;
        }
        if let Some(p) = obj.get("remotePort").and_then(|v| v.as_u64()) {
            t.remote_port = Some(p as u16);
        }
        if let Some(s) = obj.get("subdomain").and_then(|v| v.as_str()) {
            t.subdomain = Some(s.to_string());
        }
        if let Some(d) = obj.get("customDomains").and_then(|v| v.as_array()) {
            t.custom_domains = d
                .iter()
                .filter_map(|v| v.as_str().map(|s| s.to_string()))
                .collect();
        }
        if let Some(k) = obj.get("secretKey").and_then(|v| v.as_str()) {
            t.secret_key = Some(k.to_string());
        }
        if let Some(u) = obj.get("allowUsers").and_then(|v| v.as_array()) {
            t.allow_users = u
                .iter()
                .filter_map(|v| v.as_str().map(|s| s.to_string()))
                .collect();
        }
        if let Some(l) = obj.get("locations").and_then(|v| v.as_array()) {
            t.locations = l
                .iter()
                .filter_map(|v| v.as_str().map(|s| s.to_string()))
                .collect();
        }
        if let Some(u) = obj.get("httpUser").and_then(|v| v.as_str()) {
            t.http_user = Some(u.to_string());
        }
        if let Some(p) = obj.get("httpPassword").and_then(|v| v.as_str()) {
            t.http_password = Some(p.to_string());
        }
        if let Some(tr) = obj.get("transport").and_then(|v| v.as_object()) {
            t.transport.use_encryption = tr
                .get("useEncryption")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            t.transport.use_compression = tr
                .get("useCompression")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
        }
        Some(t)
    }
}

/// 一个 frps 服务器实例。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ServerInstance {
    pub id: String,
    pub name: String,
    #[serde(rename = "serverAddr")]
    pub server_addr: String,
    #[serde(rename = "serverPort")]
    pub server_port: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
    /// 传输协议：tcp / kcp / quic / websocket / wss。
    #[serde(default = "default_protocol")]
    pub transport_protocol: String,
    #[serde(rename = "transportTls", default = "default_true")]
    pub transport_tls: bool,
    #[serde(rename = "loginFailExit", default = "default_true")]
    pub login_fail_exit: bool,
    /// frpc admin API 监听端口（127.0.0.1）。
    #[serde(default = "default_admin_port")]
    pub admin_port: u16,
    /// frpc metricsServer 端口，0 表示关闭。
    #[serde(default)]
    pub metrics_port: u16,
    #[serde(default)]
    pub tunnels: Vec<Tunnel>,
}

fn default_protocol() -> String {
    "tcp".to_string()
}

fn default_admin_port() -> u16 {
    7400
}

impl ServerInstance {
    pub fn new(id: impl Into<String>, name: impl Into<String>, addr: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            server_addr: addr.into(),
            server_port: 7000,
            user: None,
            transport_protocol: default_protocol(),
            transport_tls: true,
            login_fail_exit: false,
            admin_port: default_admin_port(),
            metrics_port: 0,
            tunnels: Vec::new(),
        }
    }

    /// 生成一个稳定的实例 id（基于地址与端口）。
    pub fn derive_id(server_addr: &str, server_port: u16) -> String {
        let raw = format!("{server_addr}:{server_port}");
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for b in raw.as_bytes() {
            hash ^= *b as u64;
            hash = hash.wrapping_mul(0x0000_0100_0000_01B3);
        }
        format!("{:016x}", hash)
    }
}

fn default_log_retention_days() -> u32 {
    7
}

/// 应用级配置（持久化到 `app.json`）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AppConfig {
    #[serde(default)]
    pub servers: Vec<ServerInstance>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected_server: Option<String>,
    /// 上次运行中的服务器 id；应用（含开机自启）启动时据此恢复 frpc 运行状态。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_running_server: Option<String>,
    #[serde(default = "default_true")]
    pub auto_reconnect: bool,
    #[serde(default = "default_true")]
    pub start_on_login: bool,
    #[serde(default = "default_true")]
    pub minimize_to_tray: bool,
    #[serde(default = "default_true")]
    pub close_to_tray: bool,
    /// 归档日志保留天数；0 表示永久保留。
    #[serde(default = "default_log_retention_days")]
    pub log_retention_days: u32,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            servers: Vec::new(),
            selected_server: None,
            last_running_server: None,
            auto_reconnect: true,
            start_on_login: true,
            minimize_to_tray: true,
            close_to_tray: true,
            log_retention_days: default_log_retention_days(),
        }
    }
}

/// 读取应用配置；不存在时返回默认配置。
///
/// 配置文件损坏时先改名备份（`app.json.corrupt-<时间戳>`）再回退默认值，
/// 避免后续保存把用户原始配置覆盖掉。
pub fn load_app_config() -> AppConfig {
    load_app_config_from(&crate::paths::app_config_path())
}

fn load_app_config_from(path: &std::path::Path) -> AppConfig {
    match std::fs::read_to_string(path) {
        Ok(text) => match serde_json::from_str(&text) {
            Ok(cfg) => cfg,
            Err(e) => {
                match backup_corrupt_config(path) {
                    Some(backup) => tracing::warn!(
                        "解析配置 {} 失败：{e}；已备份为 {} 并使用默认配置",
                        path.display(),
                        backup.display()
                    ),
                    None => tracing::warn!(
                        "解析配置 {} 失败：{e}；备份失败，使用默认配置",
                        path.display()
                    ),
                }
                AppConfig::default()
            }
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => AppConfig::default(),
        Err(e) => {
            tracing::warn!("读取配置 {} 失败：{e}；使用默认配置", path.display());
            AppConfig::default()
        }
    }
}

/// 把损坏的配置文件改名保留下来，返回备份路径。
fn backup_corrupt_config(path: &std::path::Path) -> Option<std::path::PathBuf> {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let mut name = path.file_name()?.to_os_string();
    name.push(format!(".corrupt-{secs}"));
    let backup = path.with_file_name(name);
    std::fs::rename(path, &backup).ok().map(|_| backup)
}

/// 保存应用配置（原子写）。
pub fn save_app_config(cfg: &AppConfig) -> anyhow::Result<()> {
    let path = crate::paths::app_config_path();
    crate::paths::ensure_dir(path.parent().expect("config path has parent"))?;
    let text = serde_json::to_string_pretty(cfg)?;
    crate::config::write_atomic(&path, text.as_bytes(), 0o600)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 默认配置与反序列化缺省值一致() {
        let from_empty_json: AppConfig = serde_json::from_str("{}").unwrap();
        assert_eq!(AppConfig::default(), from_empty_json);
    }

    #[test]
    fn 损坏配置会备份并回落默认值() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("app.json");
        let corrupt = "{ not valid json";
        std::fs::write(&path, corrupt).unwrap();

        let cfg = load_app_config_from(&path);
        assert_eq!(cfg, AppConfig::default());
        assert!(!path.exists());

        let backups: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .map(|entry| entry.path())
            .filter(|p| {
                p.file_name()
                    .map(|n| n.to_string_lossy().starts_with("app.json.corrupt-"))
                    .unwrap_or(false)
            })
            .collect();
        assert_eq!(backups.len(), 1);
        assert_eq!(std::fs::read_to_string(&backups[0]).unwrap(), corrupt);
    }
}
