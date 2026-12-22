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
}

/// 校验服务器表单。
///
/// 必填：frps 地址、端口、新增时的 Token；名称可留空（保存时退回用地址展示），
/// 传输协议留空默认 tcp。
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

    if errors.is_empty() {
        Ok(ServerInput {
            name: form.name.text.trim().to_string(),
            addr,
            port,
            token,
            protocol,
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
    pub secret: Option<String>,
}

/// 校验隧道表单。
///
/// 必填：名称（新增时，且不能与现有隧道重名）、本地端口，以及按代理类型而异的公网端口
/// （tcp/udp/sudp/tcpmux）、子域名（http/https，编辑已有自定义域名时除外）、
/// SecretKey（stcp/xtcp）。本地 IP 留空默认 127.0.0.1。
pub fn validate_tunnel(
    form: &TunnelForm,
    editing_name: Option<&str>,
    has_custom_domains: bool,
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

    let subdomain_text = form.subdomain.text.trim().to_string();
    if kind.needs_domain() {
        if subdomain_text.is_empty() {
            if !has_custom_domains {
                errors.add("subdomain", "请填写子域名");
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

    let secret_text = form.secret.text.trim().to_string();
    if kind.needs_secret() && secret_text.is_empty() {
        errors.add("secret", "请填写 SecretKey");
    }
    let secret = if secret_text.is_empty() {
        None
    } else {
        Some(secret_text)
    };

    if errors.is_empty() {
        Ok(TunnelInput {
            name,
            local_ip,
            local_port,
            remote_port,
            subdomain,
            secret,
        })
    } else {
        Err(errors)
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
    fn 隧道_tcp_校验必填项并默认本地_ip() {
        let mut form = tunnel_form(ProxyType::Tcp);
        form.name = TextEdit::default();
        form.local_port = TextEdit::default();
        let errs = validate_tunnel(&form, None, false, &[]).unwrap_err();
        assert!(errs.get("name").is_some());
        assert!(errs.get("local_port").is_some());
        assert!(errs.get("remote_port").is_some());

        let mut form = tunnel_form(ProxyType::Tcp);
        form.remote_port = TextEdit::new("60022".to_string());
        let input = validate_tunnel(&form, None, false, &[]).unwrap();
        assert_eq!(input.local_ip, "127.0.0.1");
        assert_eq!(input.remote_port, Some(60022));
        assert_eq!(input.subdomain, None);
        assert_eq!(input.secret, None);
    }

    #[test]
    fn 隧道按类型校验子域名与_secret() {
        let http = tunnel_form(ProxyType::Http);
        let errs = validate_tunnel(&http, None, false, &[]).unwrap_err();
        assert!(errs.get("subdomain").is_some());
        // 已有自定义域名时子域名可留空
        assert!(validate_tunnel(&http, Some("web"), true, &[]).is_ok());

        let mut http = tunnel_form(ProxyType::Http);
        http.subdomain = TextEdit::new("demo".to_string());
        assert!(validate_tunnel(&http, None, false, &[]).is_ok());

        let stcp = tunnel_form(ProxyType::Stcp);
        let errs = validate_tunnel(&stcp, None, false, &[]).unwrap_err();
        assert!(errs.get("secret").is_some());
        assert!(errs.get("remote_port").is_none());
    }

    #[test]
    fn 隧道校验本地_ip_格式() {
        let mut form = tunnel_form(ProxyType::Tcp);
        form.remote_port = TextEdit::new("60022".to_string());
        form.local_ip = TextEdit::new("not-an-ip".to_string());
        let errs = validate_tunnel(&form, None, false, &[]).unwrap_err();
        assert!(errs.get("local_ip").is_some());
    }

    #[test]
    fn 隧道新增校验重名() {
        let mut form = tunnel_form(ProxyType::Tcp);
        form.remote_port = TextEdit::new("60022".to_string());
        let existing = vec!["web".to_string()];
        let errs = validate_tunnel(&form, None, false, &existing).unwrap_err();
        assert!(errs.get("name").is_some());
        // 编辑时名称不可改，不触发重名校验
        assert!(validate_tunnel(&form, Some("web"), false, &existing).is_ok());
    }
}
