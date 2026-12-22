//! 表单校验：把界面输入转成可保存的数据，并给出逐字段错误提示。

use std::net::IpAddr;

use crate::state::{ServerForm, TunnelForm};

/// frpc 支持的传输协议。
const TRANSPORT_PROTOCOLS: &[&str] = &["tcp", "kcp", "quic", "websocket", "wss"];

/// 逐字段错误提示，保持插入顺序，便于取第一条作为提示条内容。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FieldErrors {
    items: Vec<(&'static str, String)>,
}

impl FieldErrors {
    pub fn add(&mut self, field: &'static str, message: impl Into<String>) {
        self.items.push((field, message.into()));
    }

    /// 取某个字段的错误提示（同一字段只保留第一条）。
    pub fn get(&self, field: &str) -> Option<&str> {
        self.items
            .iter()
            .find(|(f, _)| *f == field)
            .map(|(_, m)| m.as_str())
    }

    /// 第一条错误提示，用于顶部提示条。
    pub fn first(&self) -> Option<&str> {
        self.items.first().map(|(_, m)| m.as_str())
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// 用户修改某字段后清除该字段的错误提示。
    pub fn clear(&mut self, field: &str) {
        self.items.retain(|(f, _)| *f != field);
    }
}

/// 校验通过的服务器表单数据。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerInput {
    pub name: String,
    pub addr: String,
    pub port: u16,
    /// 新增时必填；编辑时留空为 None，表示保持原 Token 不变。
    pub token: Option<String>,
    pub protocol: String,
    pub user: Option<String>,
    pub login_fail_exit: bool,
    pub admin_port: u16,
    pub metrics_port: u16,
    pub tls: bool,
}

/// 校验服务器表单。
///
/// 必填：frps 地址、端口、新增时的 Token；名称可留空（保存时退回用地址展示），
/// 传输协议留空默认 tcp，admin 端口留空默认 7400，metrics 端口留空默认 0（关闭）。
pub fn validate_server(form: &ServerForm, editing: bool) -> Result<ServerInput, FieldErrors> {
    let mut errors = FieldErrors::default();

    let addr = form.addr.text.trim().to_string();
    if addr.is_empty() {
        errors.add("addr", "请填写 frps 地址");
    } else if addr.chars().any(char::is_whitespace) || addr.contains("://") {
        errors.add("addr", "frps 地址格式不正确，请填 IP 或域名");
    }

    let port_text = form.port.text.trim();
    let port = if port_text.is_empty() {
        errors.add("port", "请填写端口");
        0
    } else {
        match parse_port(port_text) {
            Some(p) => p,
            None => {
                errors.add("port", "端口需为 1-65535 的整数");
                0
            }
        }
    };

    let token_text = form.token.text.trim().to_string();
    let token = if editing && token_text.is_empty() {
        None
    } else {
        Some(token_text)
    };
    if !editing && token.as_deref().unwrap_or_default().is_empty() {
        errors.add("token", "请填写 Token");
    }

    let protocol_text = form.protocol.text.trim().to_ascii_lowercase();
    let protocol = if protocol_text.is_empty() {
        "tcp".to_string()
    } else {
        protocol_text
    };
    if !TRANSPORT_PROTOCOLS.contains(&protocol.as_str()) {
        errors.add(
            "protocol",
            "传输协议仅支持 tcp / kcp / quic / websocket / wss",
        );
    }

    let user = non_empty(form.user.text.trim());

    let admin_port_text = form.admin_port.text.trim();
    let admin_port = if admin_port_text.is_empty() {
        7400
    } else {
        match parse_port(admin_port_text) {
            Some(p) => p,
            None => {
                errors.add("admin_port", "admin 端口需为 1-65535 的整数");
                0
            }
        }
    };

    let metrics_port_text = form.metrics_port.text.trim();
    let metrics_port = if metrics_port_text.is_empty() {
        0
    } else {
        match metrics_port_text.parse::<u16>() {
            Ok(p) => p,
            Err(_) => {
                errors.add(
                    "metrics_port",
                    "metrics 端口需为 0-65535 的整数（0 表示关闭）",
                );
                0
            }
        }
    };

    if admin_port != 0 && metrics_port != 0 && admin_port == metrics_port {
        errors.add("admin_port", "admin 端口与 metrics 端口不能相同");
    }

    if errors.is_empty() {
        Ok(ServerInput {
            name: form.name.text.trim().to_string(),
            addr,
            port,
            token,
            protocol,
            user,
            login_fail_exit: form.login_fail_exit,
            admin_port,
            metrics_port,
            tls: form.tls,
        })
    } else {
        Err(errors)
    }
}

/// 校验通过的隧道表单数据。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TunnelInput {
    pub name: String,
    pub local_ip: String,
    pub local_port: u16,
    pub remote_port: Option<u16>,
    pub subdomain: Option<String>,
    pub custom_domains: Vec<String>,
    pub locations: Vec<String>,
    pub http_user: Option<String>,
    pub http_password: Option<String>,
    pub secret: Option<String>,
    pub allow_users: Vec<String>,
    pub use_encryption: bool,
    pub use_compression: bool,
}

/// 校验隧道表单。
///
/// 必填：名称（新增时，且不能与现有隧道重名）、本地端口，以及按代理类型而异的公网端口
/// （tcp/udp/sudp/tcpmux）、子域名或自定义域名（http/https）、SecretKey（stcp/xtcp）。
/// 本地 IP 留空默认 127.0.0.1；多个值用逗号或换行分隔。
pub fn validate_tunnel(
    form: &TunnelForm,
    editing_name: Option<&str>,
    existing_names: &[String],
) -> Result<TunnelInput, FieldErrors> {
    let mut errors = FieldErrors::default();

    let name = match editing_name {
        Some(old) => old.to_string(),
        None => {
            let n = form.name.text.trim().to_string();
            if n.is_empty() {
                errors.add("name", "请填写隧道名称");
            } else if existing_names.iter().any(|existing| existing == &n) {
                errors.add("name", "隧道名称已存在，请换一个名称");
            }
            n
        }
    };

    let local_ip_text = form.local_ip.text.trim();
    let local_ip = if local_ip_text.is_empty() {
        "127.0.0.1".to_string()
    } else {
        local_ip_text.to_string()
    };
    if local_ip.parse::<IpAddr>().is_err() {
        errors.add("local_ip", "本地 IP 格式不正确（例如 127.0.0.1）");
    }

    let local_port_text = form.local_port.text.trim();
    let local_port = if local_port_text.is_empty() {
        errors.add("local_port", "请填写本地端口");
        0
    } else {
        match parse_port(local_port_text) {
            Some(p) => p,
            None => {
                errors.add("local_port", "本地端口需为 1-65535 的整数");
                0
            }
        }
    };

    let kind = form.kind;
    let remote_port = if kind.needs_remote_port() {
        let text = form.remote_port.text.trim();
        if text.is_empty() {
            errors.add("remote_port", "请填写公网端口");
            None
        } else {
            match parse_port(text) {
                Some(p) => Some(p),
                None => {
                    errors.add("remote_port", "公网端口需为 1-65535 的整数");
                    None
                }
            }
        }
    } else {
        None
    };

    let custom_domains = parse_list(&form.custom_domains.text);
    if kind.needs_domain()
        && custom_domains
            .iter()
            .any(|d| d.chars().any(char::is_whitespace) || d.contains('/') || d.contains(':'))
    {
        errors.add("custom_domains", "自定义域名格式不正确（多个用逗号分隔）");
    }

    let subdomain_text = form.subdomain.text.trim().to_string();
    if kind.needs_domain() {
        if subdomain_text.is_empty() {
            if custom_domains.is_empty() {
                errors.add("subdomain", "请填写子域名或自定义域名");
            }
        } else if subdomain_text.chars().any(char::is_whitespace)
            || subdomain_text.contains('/')
            || subdomain_text.contains(':')
        {
            errors.add("subdomain", "子域名格式不正确");
        }
    }
    let subdomain = if subdomain_text.is_empty() {
        None
    } else {
        Some(subdomain_text)
    };

    let locations = parse_list(&form.locations.text);
    if kind.needs_domain() && locations.iter().any(|l| !l.starts_with('/')) {
        errors.add("locations", "路由路径需以 / 开头（多个用逗号分隔）");
    }

    let http_user = non_empty(form.http_user.text.trim());
    let http_password = non_empty(form.http_password.text.trim());

    let secret_text = form.secret.text.trim().to_string();
    if kind.needs_secret() && secret_text.is_empty() {
        errors.add("secret", "请填写 SecretKey");
    }
    let secret = if secret_text.is_empty() {
        None
    } else {
        Some(secret_text)
    };

    let allow_users = parse_list(&form.allow_users.text);
    if kind.needs_secret()
        && allow_users
            .iter()
            .any(|u| u.chars().any(char::is_whitespace))
    {
        errors.add("allow_users", "允许访问的用户格式不正确（多个用逗号分隔）");
    }

    if errors.is_empty() {
        Ok(TunnelInput {
            name,
            local_ip,
            local_port,
            remote_port,
            subdomain,
            custom_domains,
            locations,
            http_user,
            http_password,
            secret,
            allow_users,
            use_encryption: form.use_encryption,
            use_compression: form.use_compression,
        })
    } else {
        Err(errors)
    }
}

/// 把逗号或换行分隔的文本拆成列表，去掉空白项。
fn parse_list(text: &str) -> Vec<String> {
    text.split([',', '，', '\n'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

fn non_empty(text: &str) -> Option<String> {
    if text.is_empty() {
        None
    } else {
        Some(text.to_string())
    }
}

/// 解析端口号：1-65535 的整数，其余返回 None。
fn parse_port(text: &str) -> Option<u16> {
    text.parse::<u16>().ok().filter(|p| *p > 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use frpc_ctl::model::ProxyType;
    use rune::TextEdit;

    fn server_form(addr: &str, port: &str, token: &str, protocol: &str) -> ServerForm {
        ServerForm {
            name: TextEdit::new("name".to_string()),
            addr: TextEdit::new(addr.to_string()),
            port: TextEdit::new(port.to_string()),
            token: TextEdit::new(token.to_string()),
            protocol: TextEdit::new(protocol.to_string()),
            tls: true,
            ..ServerForm::default()
        }
    }

    fn tunnel_form(kind: ProxyType) -> TunnelForm {
        TunnelForm {
            name: TextEdit::new("web".to_string()),
            kind,
            local_port: TextEdit::new("8080".to_string()),
            ..TunnelForm::default()
        }
    }

    #[test]
    fn 服务器新增校验必填项() {
        let errs = validate_server(&server_form("", "", "", ""), false).unwrap_err();
        assert!(errs.get("addr").is_some());
        assert!(errs.get("port").is_some());
        assert!(errs.get("token").is_some());
        assert!(errs.get("protocol").is_none());
    }

    #[test]
    fn 服务器编辑时_token_留空保持原值() {
        let input =
            validate_server(&server_form("frps.example.com", "7000", "", "TCP"), true).unwrap();
        assert_eq!(input.token, None);
        assert_eq!(input.protocol, "tcp");
        assert_eq!(input.port, 7000);
    }

    #[test]
    fn 服务器校验端口与协议范围() {
        let errs = validate_server(&server_form("1.2.3.4", "0", "t", "udp"), false).unwrap_err();
        assert!(errs.get("port").is_some());
        assert!(errs.get("protocol").is_some());

        let errs =
            validate_server(&server_form("1.2.3.4", "70000", "t", "tcp"), false).unwrap_err();
        assert!(errs.get("port").is_some());

        let errs =
            validate_server(&server_form("http://1.2.3.4", "7000", "t", "tcp"), false).unwrap_err();
        assert!(errs.get("addr").is_some());
    }

    #[test]
    fn 服务器高级字段解析并校验() {
        let mut form = server_form("frps.example.com", "7000", "t", "tcp");
        form.user = TextEdit::new("team".to_string());
        form.login_fail_exit = true;
        form.admin_port = TextEdit::new("7500".to_string());
        form.metrics_port = TextEdit::new("7600".to_string());
        let input = validate_server(&form, false).unwrap();
        assert_eq!(input.user.as_deref(), Some("team"));
        assert!(input.login_fail_exit);
        assert_eq!(input.admin_port, 7500);
        assert_eq!(input.metrics_port, 7600);

        // 留空回落默认值
        let mut form = server_form("frps.example.com", "7000", "t", "tcp");
        form.admin_port = TextEdit::default();
        form.metrics_port = TextEdit::default();
        let input = validate_server(&form, false).unwrap();
        assert_eq!(input.admin_port, 7400);
        assert_eq!(input.metrics_port, 0);

        let mut form = server_form("frps.example.com", "7000", "t", "tcp");
        form.admin_port = TextEdit::new("7400".to_string());
        form.metrics_port = TextEdit::new("7400".to_string());
        let errs = validate_server(&form, false).unwrap_err();
        assert!(errs.get("admin_port").is_some());

        let mut form = server_form("frps.example.com", "7000", "t", "tcp");
        form.admin_port = TextEdit::new("0".to_string());
        form.metrics_port = TextEdit::new("70000".to_string());
        let errs = validate_server(&form, false).unwrap_err();
        assert!(errs.get("admin_port").is_some());
        assert!(errs.get("metrics_port").is_some());
    }

    #[test]
    fn 隧道_tcp_校验必填项并默认本地_ip() {
        let mut form = tunnel_form(ProxyType::Tcp);
        form.name = TextEdit::default();
        form.local_port = TextEdit::default();
        let errs = validate_tunnel(&form, None, &[]).unwrap_err();
        assert!(errs.get("name").is_some());
        assert!(errs.get("local_port").is_some());
        assert!(errs.get("remote_port").is_some());

        let mut form = tunnel_form(ProxyType::Tcp);
        form.remote_port = TextEdit::new("60022".to_string());
        let input = validate_tunnel(&form, None, &[]).unwrap();
        assert_eq!(input.local_ip, "127.0.0.1");
        assert_eq!(input.remote_port, Some(60022));
        assert_eq!(input.subdomain, None);
        assert_eq!(input.secret, None);
    }

    #[test]
    fn 隧道按类型校验子域名与_secret() {
        let http = tunnel_form(ProxyType::Http);
        let errs = validate_tunnel(&http, None, &[]).unwrap_err();
        assert!(errs.get("subdomain").is_some());
        // 填写自定义域名时子域名可留空
        let mut http = tunnel_form(ProxyType::Http);
        http.custom_domains = TextEdit::new("a.example.com".to_string());
        assert!(validate_tunnel(&http, Some("web"), &[]).is_ok());

        let mut http = tunnel_form(ProxyType::Http);
        http.subdomain = TextEdit::new("demo".to_string());
        assert!(validate_tunnel(&http, None, &[]).is_ok());

        let stcp = tunnel_form(ProxyType::Stcp);
        let errs = validate_tunnel(&stcp, None, &[]).unwrap_err();
        assert!(errs.get("secret").is_some());
        assert!(errs.get("remote_port").is_none());
    }

    #[test]
    fn 隧道校验本地_ip_格式() {
        let mut form = tunnel_form(ProxyType::Tcp);
        form.remote_port = TextEdit::new("60022".to_string());
        form.local_ip = TextEdit::new("not-an-ip".to_string());
        let errs = validate_tunnel(&form, None, &[]).unwrap_err();
        assert!(errs.get("local_ip").is_some());
    }

    #[test]
    fn 隧道新增校验重名() {
        let mut form = tunnel_form(ProxyType::Tcp);
        form.remote_port = TextEdit::new("60022".to_string());
        let existing = vec!["web".to_string()];
        let errs = validate_tunnel(&form, None, &existing).unwrap_err();
        assert!(errs.get("name").is_some());
        // 编辑时名称不可改，不触发重名校验
        assert!(validate_tunnel(&form, Some("web"), &existing).is_ok());
    }

    #[test]
    fn 隧道高级字段解析并校验() {
        let mut form = tunnel_form(ProxyType::Http);
        form.subdomain = TextEdit::new("demo".to_string());
        form.custom_domains = TextEdit::new("a.example.com, b.example.com".to_string());
        form.locations = TextEdit::new("/api, /".to_string());
        form.http_user = TextEdit::new("alice".to_string());
        form.http_password = TextEdit::new("pw".to_string());
        form.use_encryption = true;
        form.use_compression = true;
        let input = validate_tunnel(&form, None, &[]).unwrap();
        assert_eq!(input.custom_domains, vec!["a.example.com", "b.example.com"]);
        assert_eq!(input.locations, vec!["/api", "/"]);
        assert_eq!(input.http_user.as_deref(), Some("alice"));
        assert_eq!(input.http_password.as_deref(), Some("pw"));
        assert!(input.use_encryption);
        assert!(input.use_compression);

        let mut bad = tunnel_form(ProxyType::Http);
        bad.custom_domains = TextEdit::new("bad domain".to_string());
        bad.locations = TextEdit::new("api".to_string());
        let errs = validate_tunnel(&bad, None, &[]).unwrap_err();
        assert!(errs.get("custom_domains").is_some());
        assert!(errs.get("locations").is_some());
    }

    #[test]
    fn 隧道_stcp_解析允许用户() {
        let mut form = tunnel_form(ProxyType::Stcp);
        form.secret = TextEdit::new("sk".to_string());
        form.allow_users = TextEdit::new("alice, bob".to_string());
        let input = validate_tunnel(&form, None, &[]).unwrap();
        assert_eq!(input.allow_users, vec!["alice", "bob"]);
    }
}
