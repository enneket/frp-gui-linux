//! 应用自身更新：查询 GitHub Release、下载 deb、调用系统包管理器安装。

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use serde::Deserialize;

/// 当前应用版本（workspace 统一版本号）。
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

const REPO: &str = "enneket/frp-gui-linux";

/// 新版本信息。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseInfo {
    /// 去掉前缀 v 的版本号，例如 `0.2.0`。
    pub version: String,
    /// 原始 tag，例如 `v0.2.0`。
    pub tag: String,
    /// Release 正文（更新说明）。
    pub notes: String,
    /// Release 页面地址。
    pub html_url: String,
    /// 当前平台 deb 安装包的下载地址。
    pub asset_url: String,
    /// 当前平台 deb 安装包文件名。
    pub asset_name: String,
}

#[derive(Deserialize)]
struct GhRelease {
    #[serde(default)]
    tag_name: String,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    body: String,
    #[serde(default)]
    assets: Vec<GhAsset>,
}

#[derive(Deserialize)]
struct GhAsset {
    #[serde(default)]
    name: String,
    #[serde(default)]
    browser_download_url: String,
}

/// 解析主版本号（忽略 v 前缀与 `-beta` / `+build` 后缀）。
pub fn parse_version(value: &str) -> Option<(u64, u64, u64)> {
    let value = value.trim();
    let value = value
        .strip_prefix('v')
        .or_else(|| value.strip_prefix('V'))
        .unwrap_or(value);
    let core = value.split(['-', '+']).next()?;
    if core.is_empty() {
        return None;
    }
    let mut nums = [0u64; 3];
    let mut count = 0usize;
    for part in core.split('.') {
        if count >= 3 || part.is_empty() || !part.chars().all(|c| c.is_ascii_digit()) {
            return None;
        }
        nums[count] = part.parse().ok()?;
        count += 1;
    }
    (count > 0).then_some((nums[0], nums[1], nums[2]))
}

/// 比较两个版本号，任一方无法解析时返回 None。
pub fn compare_versions(a: &str, b: &str) -> Option<std::cmp::Ordering> {
    Some(parse_version(a)?.cmp(&parse_version(b)?))
}

/// `latest` 是否比 `current` 新。
pub fn is_newer(latest: &str, current: &str) -> bool {
    compare_versions(latest, current) == Some(std::cmp::Ordering::Greater)
}

/// 当前 CPU 架构对应的 deb 架构名。
pub fn deb_arch() -> Result<&'static str> {
    match std::env::consts::ARCH {
        "x86_64" => Ok("amd64"),
        "aarch64" => Ok("arm64"),
        "arm" => Ok("armhf"),
        other => bail!("当前架构 {other} 暂不支持自动更新"),
    }
}

fn pick_deb_asset<'a>(assets: &'a [GhAsset], version: &str, arch: &str) -> Option<&'a GhAsset> {
    let expected = format!("frp-gui-linux_{version}_{arch}.deb");
    if let Some(asset) = assets
        .iter()
        .find(|a| !a.browser_download_url.is_empty() && a.name == expected)
    {
        return Some(asset);
    }
    let suffix = format!("_{arch}.deb");
    assets.iter().find(|a| {
        !a.browser_download_url.is_empty()
            && a.name.starts_with("frp-gui-linux_")
            && a.name.ends_with(&suffix)
    })
}

/// 查询 GitHub 上最新的正式 Release。
pub fn fetch_latest_release() -> Result<ReleaseInfo> {
    let agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(20)))
        .timeout_connect(Some(Duration::from_secs(10)))
        .build()
        .new_agent();
    let api_url = format!("https://api.github.com/repos/{REPO}/releases/latest");
    let resp = agent
        .get(&api_url)
        .header("User-Agent", "frp-gui-linux")
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| anyhow!("请求 GitHub Release 失败：{e}"))?;
    let status = resp.status().as_u16();
    let text = resp.into_body().read_to_string().unwrap_or_default();
    if status != 200 {
        if let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) {
            if let Some(msg) = value.get("message").and_then(|m| m.as_str()) {
                bail!("GitHub API 返回 {status}：{msg}");
            }
        }
        bail!("GitHub API 返回 {status}");
    }
    let gh: GhRelease = serde_json::from_str(&text).context("解析 GitHub Release 响应失败")?;
    let tag = gh.tag_name.trim().to_string();
    let version = tag
        .trim_start_matches(|c| c == 'v' || c == 'V')
        .to_string();
    if version.is_empty() {
        bail!("GitHub Release 缺少版本号");
    }
    let arch = deb_arch()?;
    let asset = pick_deb_asset(&gh.assets, &version, arch).ok_or_else(|| {
        anyhow!("最新版本 v{version} 未提供适合当前架构（{arch}）的 deb 安装包")
    })?;
    Ok(ReleaseInfo {
        version,
        tag,
        notes: gh.body,
        html_url: gh.html_url,
        asset_url: asset.browser_download_url.clone(),
        asset_name: asset.name.clone(),
    })
}

/// 检查是否有比 `current` 更新的版本；返回 `Ok(None)` 表示已是最新。
pub fn check_update(current: &str) -> Result<Option<ReleaseInfo>> {
    let latest = fetch_latest_release()?;
    if parse_version(&latest.version).is_none() {
        bail!("无法识别最新版本号 {}", latest.tag);
    }
    Ok(if is_newer(&latest.version, current) {
        Some(latest)
    } else {
        None
    })
}

fn is_deb_file(path: &Path) -> bool {
    use std::io::Read;
    let Ok(mut f) = std::fs::File::open(path) else {
        return false;
    };
    let mut magic = [0u8; 8];
    f.read_exact(&mut magic).is_ok() && &magic == b"!<arch>\n"
}

/// 下载更新 deb 到 `dir`，返回本地路径。已下载且文件有效时直接复用。
pub fn download_deb(info: &ReleaseInfo, dir: &Path) -> Result<PathBuf> {
    if info.asset_url.is_empty() {
        bail!("更新包下载地址为空");
    }
    let file_name = Path::new(&info.asset_name)
        .file_name()
        .and_then(|s| s.to_str())
        .filter(|s| s.ends_with(".deb"))
        .ok_or_else(|| anyhow!("更新包文件名非法：{}", info.asset_name))?
        .to_string();
    std::fs::create_dir_all(dir)
        .with_context(|| format!("创建更新目录 {} 失败", dir.display()))?;
    let dest = dir.join(&file_name);
    if is_deb_file(&dest) {
        return Ok(dest);
    }
    let _ = std::fs::remove_file(&dest);
    crate::binary::download_to(&info.asset_url, &dest)
        .with_context(|| format!("下载 {}", file_name))?;
    if !is_deb_file(&dest) {
        let _ = std::fs::remove_file(&dest);
        bail!("下载的文件不是有效的 deb 安装包");
    }
    Ok(dest)
}

fn find_program(name: &str) -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("PATH") {
        if let Some(found) = std::env::split_paths(&path)
            .map(|dir| dir.join(name))
            .find(|p| p.is_file())
        {
            return Some(found);
        }
    }
    let fallback = PathBuf::from("/usr/bin").join(name);
    fallback.is_file().then_some(fallback)
}

#[cfg(unix)]
fn is_root() -> bool {
    // SAFETY: geteuid 只读取进程有效用户 ID，无副作用。
    unsafe { libc::geteuid() == 0 }
}

#[cfg(not(unix))]
fn is_root() -> bool {
    false
}

/// 安装 deb：普通用户走 pkexec 弹图形授权，失败/不存在时尝试 sudo -n。
pub fn install_deb(deb: &Path) -> Result<()> {
    let deb = deb
        .canonicalize()
        .with_context(|| format!("找不到安装包 {}", deb.display()))?;
    if !is_deb_file(&deb) {
        bail!("{} 不是有效的 deb 安装包", deb.display());
    }
    let dpkg = find_program("dpkg").unwrap_or_else(|| PathBuf::from("/usr/bin/dpkg"));

    if is_root() {
        let out = std::process::Command::new(&dpkg)
            .arg("-i")
            .arg(&deb)
            .output()
            .context("启动 dpkg 失败")?;
        if out.status.success() {
            return Ok(());
        }
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        bail!(
            "{}",
            if stderr.is_empty() {
                format!("dpkg 退出码 {}", out.status.code().unwrap_or(-1))
            } else {
                stderr
            }
        );
    }

    if let Some(pkexec) = find_program("pkexec") {
        let out = std::process::Command::new(&pkexec)
            .arg(&dpkg)
            .arg("-i")
            .arg(&deb)
            .output()
            .context("启动 pkexec 失败")?;
        if out.status.success() {
            return Ok(());
        }
        let code = out.status.code().unwrap_or(-1);
        if code == 126 {
            bail!("已取消管理员授权");
        }
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        if code == 127 {
            bail!(
                "无法弹出系统授权窗口（pkexec 未获授权或缺少 polkit 代理）。请手动安装：sudo dpkg -i {}",
                deb.display()
            );
        }
        bail!(
            "安装失败{}。请手动安装：sudo dpkg -i {}",
            if stderr.is_empty() {
                format!("（退出码 {code}）")
            } else {
                format!("：{stderr}")
            },
            deb.display()
        );
    }

    if let Some(sudo) = find_program("sudo") {
        let out = std::process::Command::new(&sudo)
            .arg("-n")
            .arg(&dpkg)
            .arg("-i")
            .arg(&deb)
            .output()
            .context("启动 sudo 失败")?;
        if out.status.success() {
            return Ok(());
        }
    }
    bail!(
        "未找到 pkexec，无法弹出图形授权窗口。请手动安装：sudo dpkg -i {}",
        deb.display()
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cmp::Ordering;

    #[test]
    fn 解析与比较版本号() {
        assert_eq!(parse_version("0.1.2"), Some((0, 1, 2)));
        assert_eq!(parse_version("v0.2.0"), Some((0, 2, 0)));
        assert_eq!(parse_version("V1.2.3-beta.1+build"), Some((1, 2, 3)));
        assert_eq!(parse_version("1.2"), Some((1, 2, 0)));
        assert_eq!(parse_version("abc"), None);
        assert_eq!(compare_versions("0.2.0", "0.1.9"), Some(Ordering::Greater));
        assert_eq!(compare_versions("0.1.2", "v0.1.2"), Some(Ordering::Equal));
        assert!(is_newer("0.1.3", "0.1.2"));
        assert!(!is_newer("0.1.2", "0.1.2"));
        assert!(!is_newer("0.1.1", "0.1.2"));
    }

    #[test]
    fn 选择当前架构的_deb_资产() {
        let assets = vec![
            GhAsset {
                name: "frp-gui-linux_0.2.0_arm64.deb".into(),
                browser_download_url: "https://example.com/arm64.deb".into(),
            },
            GhAsset {
                name: "frp-gui-linux_0.2.0_amd64.deb".into(),
                browser_download_url: "https://example.com/amd64.deb".into(),
            },
        ];
        let picked = pick_deb_asset(&assets, "0.2.0", "amd64").unwrap();
        assert_eq!(picked.name, "frp-gui-linux_0.2.0_amd64.deb");
        assert!(pick_deb_asset(&assets, "0.2.0", "riscv64").is_none());
    }
}
