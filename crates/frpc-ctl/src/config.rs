//! 生成 `frpc.toml`，以及原子写文件工具。

use std::io::Write;
use std::path::Path;

use anyhow::{Context, Result};

use crate::model::{ProxyType, ServerInstance, Tunnel};

/// TOML 基本字符串转义。
pub fn escape_toml_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 || c as u32 == 0x7f => {
                out.push_str(&format!("\\u{:04X}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// 原子写文件：先写临时文件，再 rename，避免半截文件。
pub fn write_atomic(path: &Path, bytes: &[u8], mode: u32) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("创建目录 {}", parent.display()))?;
    }
    let tmp = path.with_extension(format!(
        "{}.tmp",
        path.extension().and_then(|e| e.to_str()).unwrap_or("")
    ));
    {
        let mut f = std::fs::File::create(&tmp)
            .with_context(|| format!("创建临时文件 {}", tmp.display()))?;
        f.write_all(bytes)?;
        f.flush()?;
    }
    set_mode(&tmp, mode)?;
    std::fs::rename(&tmp, path)
        .with_context(|| format!("重命名 {} -> {}", tmp.display(), path.display()))?;
    Ok(())
}

#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let perms = std::fs::Permissions::from_mode(mode);
    std::fs::set_permissions(path, perms)
        .with_context(|| format!("设置权限 {}", path.display()))?;
    Ok(())
}

#[cfg(not(unix))]
fn set_mode(_path: &Path, _mode: u32) -> Result<()> {
    Ok(())
}

/// 生成 frpc.toml 所需的输入。
pub struct FrpcConfig<'a> {
    pub server: &'a ServerInstance,
    pub token: Option<&'a str>,
    pub admin_password: &'a str,
    pub store_path: &'a Path,
    /// 写进静态配置的隧道（store 里的隧道由 frpc 自己加载，不重复写）。
    pub static_proxies: &'a [Tunnel],
}

/// 渲染完整的 `frpc.toml`。
///
/// 键顺序有意为之：先所有顶层标量，再各张表（用点号键），最后 `[[proxies]]`，
/// 保证 TOML 解析时表上下文不会吞掉后面的标量。
pub fn render(cfg: &FrpcConfig<'_>) -> String {
    let s = cfg.server;
    let mut out = String::new();

    // ---- 顶层标量 ----
    out.push_str(&format!(
        "serverAddr = {}\n",
        escape_toml_string(&s.server_addr)
    ));
    out.push_str(&format!("serverPort = {}\n", s.server_port));
    if let Some(user) = s.user.as_ref().filter(|u| !u.is_empty()) {
        out.push_str(&format!("user = {}\n", escape_toml_string(user)));
    }
    // 托管场景下不让 frpc 首次登录失败就退出，否则网络抖动会直接杀掉隧道。
    out.push_str(&format!("loginFailExit = {}\n", s.login_fail_exit));

    // ---- 表 ----
    out.push_str("\nlog.to = \"console\"\n");
    out.push_str("log.level = \"info\"\n");

    out.push_str("\nauth.method = \"token\"\n");
    if let Some(token) = cfg.token.filter(|t| !t.is_empty()) {
        out.push_str(&format!("auth.token = {}\n", escape_toml_string(token)));
    }

    out.push_str(&format!(
        "\ntransport.protocol = {}\n",
        escape_toml_string(&s.transport_protocol)
    ));
    out.push_str(&format!("transport.tls.enable = {}\n", s.transport_tls));
    out.push_str("transport.poolCount = 5\n");
    out.push_str("transport.heartbeatInterval = 30\n");
    out.push_str("transport.heartbeatTimeout = 90\n");

    out.push_str("\nwebServer.addr = \"127.0.0.1\"\n");
    out.push_str(&format!("webServer.port = {}\n", s.admin_port));
    out.push_str("webServer.user = \"frp-gui-linux\"\n");
    out.push_str(&format!(
        "webServer.password = {}\n",
        escape_toml_string(cfg.admin_password)
    ));

    out.push_str(&format!(
        "\nstore.path = {}\n",
        escape_toml_string(&cfg.store_path.to_string_lossy())
    ));

    out.push_str("\nmetricsServer.addr = \"127.0.0.1\"\n");
    out.push_str(&format!("metricsServer.port = {}\n", s.metrics_port));

    // ---- 静态隧道 ----
    for tunnel in cfg.static_proxies {
        out.push('\n');
        out.push_str(&render_proxy_toml(tunnel));
    }

    out
}

/// 渲染单个 `[[proxies]]` 段。
pub fn render_proxy_toml(t: &Tunnel) -> String {
    let mut out = String::new();
    out.push_str("[[proxies]]\n");
    out.push_str(&format!("name = {}\n", escape_toml_string(&t.name)));
    out.push_str(&format!(
        "type = {}\n",
        escape_toml_string(t.proxy_type.as_str())
    ));
    out.push_str(&format!("enabled = {}\n", t.enabled));
    out.push_str(&format!("localIP = {}\n", escape_toml_string(&t.local_ip)));
    out.push_str(&format!("localPort = {}\n", t.local_port));

    if t.proxy_type.needs_remote_port() {
        if let Some(p) = t.remote_port {
            out.push_str(&format!("remotePort = {p}\n"));
        }
    }
    if t.proxy_type.needs_domain() {
        if let Some(sub) = t.subdomain.as_ref().filter(|s| !s.is_empty()) {
            out.push_str(&format!("subdomain = {}\n", escape_toml_string(sub)));
        }
        if !t.custom_domains.is_empty() {
            let items: Vec<String> = t
                .custom_domains
                .iter()
                .map(|d| escape_toml_string(d))
                .collect();
            out.push_str(&format!("customDomains = [{}]\n", items.join(", ")));
        }
    }
    if t.proxy_type.needs_secret() {
        if let Some(k) = t.secret_key.as_ref().filter(|s| !s.is_empty()) {
            out.push_str(&format!("secretKey = {}\n", escape_toml_string(k)));
        }
        if !t.allow_users.is_empty() {
            let items: Vec<String> = t
                .allow_users
                .iter()
                .map(|u| escape_toml_string(u))
                .collect();
            out.push_str(&format!("allowUsers = [{}]\n", items.join(", ")));
        }
    }
    if matches!(t.proxy_type, ProxyType::Http | ProxyType::Https) {
        if !t.locations.is_empty() {
            let items: Vec<String> = t.locations.iter().map(|l| escape_toml_string(l)).collect();
            out.push_str(&format!("locations = [{}]\n", items.join(", ")));
        }
        if let Some(u) = t.http_user.as_ref().filter(|s| !s.is_empty()) {
            out.push_str(&format!("httpUser = {}\n", escape_toml_string(u)));
        }
        if let Some(p) = t.http_password.as_ref().filter(|s| !s.is_empty()) {
            out.push_str(&format!("httpPassword = {}\n", escape_toml_string(p)));
        }
    }
    if t.transport.use_encryption {
        out.push_str("transport.useEncryption = true\n");
    }
    if t.transport.use_compression {
        out.push_str("transport.useCompression = true\n");
    }
    out
}

/// 合并「静态隧道 + store 中的隧道」，生成一份可供 `frpc verify` 校验的完整配置。
pub fn render_for_verify(
    server: &ServerInstance,
    token: Option<&str>,
    admin_password: &str,
    store_path: &Path,
    store_proxies: &[Tunnel],
) -> String {
    let mut all: Vec<Tunnel> = Vec::new();
    all.extend(store_proxies.iter().cloned());
    let cfg = FrpcConfig {
        server,
        token,
        admin_password,
        store_path,
        static_proxies: &all,
    };
    render(&cfg)
}
