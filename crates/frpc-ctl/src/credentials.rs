//! token 存储。
//!
//! 优先使用系统 keyring（由 GUI 层 `rune::credentials` 负责）；当 keyring 不可用时，
//! 退化为 `~/.config/frp-gui-linux/credentials`（0600）明文文件，并在 UI 上明示。

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

/// server_id -> token 的映射。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Credentials {
    #[serde(default)]
    pub tokens: BTreeMap<String, String>,
}

impl Credentials {
    /// 从磁盘读取；文件不存在时返回空集合。
    pub fn load(path: &Path) -> Result<Self> {
        match std::fs::read_to_string(path) {
            Ok(text) if !text.trim().is_empty() => serde_json::from_str(&text)
                .with_context(|| format!("解析凭据文件 {}", path.display())),
            _ => Ok(Credentials::default()),
        }
    }

    /// 以 0600 权限原子保存。
    pub fn save(&self, path: &Path) -> Result<()> {
        let text = serde_json::to_string_pretty(self)?;
        crate::config::write_atomic(path, text.as_bytes(), 0o600)
    }

    pub fn get(&self, server_id: &str) -> Option<&str> {
        self.tokens.get(server_id).map(|s| s.as_str())
    }

    pub fn set(&mut self, server_id: &str, token: &str) {
        self.tokens.insert(server_id.to_string(), token.to_string());
    }

    pub fn remove(&mut self, server_id: &str) {
        self.tokens.remove(server_id);
    }
}

/// 生成一个随机的 admin API 密码（frpc webServer 用）。
pub fn random_admin_password() -> String {
    // 不用 rand crate：读 /dev/urandom 足够，且避免为一个字符串引入额外依赖。
    let mut buf = [0u8; 24];
    if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
        use std::io::Read;
        let _ = f.read_exact(&mut buf);
    } else {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0);
        buf[..8].copy_from_slice(&nanos.to_le_bytes());
    }
    buf.iter().map(|b| format!("{b:02x}")).collect()
}
