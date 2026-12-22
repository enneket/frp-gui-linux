//! frpc store 源：动态增删隧道（免重启 frpc）。
//!
//! 两条路径：
//! 1. **store API**（首选）：`/api/store/proxies` 的 POST/PUT/DELETE，由 frpc 自己
//!    原子落盘到 `store.json`，并即时生效。
//! 2. **直写文件 + reload**（降级）：store API 不可用时，直接改 `store.json`
//!    再调 `/api/reload`。

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use crate::admin::AdminClient;
use crate::model::Tunnel;

/// store API 客户端。
#[derive(Clone, Debug)]
pub struct StoreClient {
    admin: AdminClient,
}

impl StoreClient {
    pub fn new(admin: AdminClient) -> Self {
        Self { admin }
    }

    /// 列出 store 中已有的代理定义（返回嵌套形态的原始 JSON）。
    pub fn list(&self) -> Result<Vec<serde_json::Value>> {
        let text = self.admin.request("GET", "/api/store/proxies", None)?;
        let raw: serde_json::Value =
            serde_json::from_str(&text).with_context(|| format!("解析 store 列表失败: {text}"))?;
        Ok(raw
            .get("proxies")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default())
    }

    /// 新增一条隧道。
    pub fn create(&self, tunnel: &Tunnel) -> Result<()> {
        let body = serde_json::to_string(&tunnel.to_store_api_json())?;
        self.admin
            .request("POST", "/api/store/proxies", Some(&body))?;
        Ok(())
    }

    /// 更新一条已存在的隧道（名字需与 URL 一致）。
    pub fn update(&self, tunnel: &Tunnel) -> Result<()> {
        let body = serde_json::to_string(&tunnel.to_store_api_json())?;
        let path = format!("/api/store/proxies/{}", url_encode(&tunnel.name));
        self.admin.request("PUT", &path, Some(&body))?;
        Ok(())
    }

    /// 删除一条隧道。
    pub fn delete(&self, name: &str) -> Result<()> {
        let path = format!("/api/store/proxies/{}", url_encode(name));
        self.admin.request("DELETE", &path, None)?;
        Ok(())
    }

    /// 新增或更新（按名字判断是否已存在）。
    pub fn upsert(&self, tunnel: &Tunnel) -> Result<()> {
        let existing = self.list()?;
        let found = existing.iter().any(|p| {
            p.get("name")
                .and_then(|v| v.as_str())
                .map(|n| n == tunnel.name)
                == Some(true)
        });
        if found {
            self.update(tunnel)
        } else {
            self.create(tunnel)
        }
    }
}

/// 本地 `store.json`（降级路径）。
#[derive(Clone, Debug)]
pub struct StoreFile {
    path: PathBuf,
}

impl StoreFile {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// 读取全部隧道；文件不存在时返回空列表。
    pub fn read(&self) -> Result<Vec<Tunnel>> {
        let text = match std::fs::read_to_string(&self.path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e).context(format!("读取 {}", self.path.display())),
        };
        if text.trim().is_empty() {
            return Ok(Vec::new());
        }
        let raw: serde_json::Value = serde_json::from_str(&text)
            .with_context(|| format!("解析 {} 失败", self.path.display()))?;
        let items = raw
            .get("proxies")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        Ok(items.iter().filter_map(Tunnel::from_flat_json).collect())
    }

    /// 覆盖写入全部隧道（原子写）。
    pub fn write(&self, tunnels: &[Tunnel]) -> Result<()> {
        let proxies: Vec<serde_json::Value> = tunnels.iter().map(|t| t.to_flat_json()).collect();
        let mut root = serde_json::Map::new();
        root.insert("proxies".into(), serde_json::Value::Array(proxies));
        let text = serde_json::to_string_pretty(&serde_json::Value::Object(root))?;
        crate::config::write_atomic(&self.path, text.as_bytes(), 0o600)
    }

    /// 新增或更新一条。
    pub fn upsert(&self, tunnel: &Tunnel) -> Result<()> {
        let mut all = self.read()?;
        match all.iter_mut().find(|t| t.name == tunnel.name) {
            Some(slot) => *slot = tunnel.clone(),
            None => all.push(tunnel.clone()),
        }
        self.write(&all)
    }

    /// 删除一条。
    pub fn remove(&self, name: &str) -> Result<()> {
        let mut all = self.read()?;
        all.retain(|t| t.name != name);
        self.write(&all)
    }
}

/// 极简 URL 路径编码（隧道名一般是字母数字，这里只处理必要字符）。
fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}
