//! 应用自身更新：查询 GitHub Release、按运行方式下载 deb / AppImage 并安装。

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use serde::Deserialize;

/// 当前应用版本（workspace 统一版本号）。
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

const REPO: &str = "enneket/frp-gui-linux";

/// 当前运行方式对应的更新包类型。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PackageKind {
    Deb,
    AppImage,
}

/// 如果当前以 AppImage 方式运行，返回 AppImage 文件路径（由 AppImage 运行时设置）。
pub fn running_as_appimage() -> Option<PathBuf> {
    std::env::var_os("APPIMAGE")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// 当前运行方式对应的更新包类型。
pub fn current_package_kind() -> PackageKind {
    if running_as_appimage().is_some() {
        PackageKind::AppImage
    } else {
        PackageKind::Deb
    }
}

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
    /// 当前运行方式对应的安装包类型。
    pub kind: PackageKind,
    /// 当前平台安装包的下载地址。
    pub asset_url: String,
    /// 当前平台安装包文件名。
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

/// 当前 CPU 架构对应的 AppImage 架构名。
pub fn appimage_arch() -> Result<&'static str> {
    match std::env::consts::ARCH {
        "x86_64" => Ok("x86_64"),
        "aarch64" => Ok("aarch64"),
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

fn pick_appimage_asset<'a>(
    assets: &'a [GhAsset],
    version: &str,
    arch: &str,
) -> Option<&'a GhAsset> {
    let expected = format!("frp-gui-linux-{version}-{arch}.AppImage");
    if let Some(asset) = assets
        .iter()
        .find(|a| !a.browser_download_url.is_empty() && a.name == expected)
    {
        return Some(asset);
    }
    let suffix = format!("-{arch}.AppImage");
    assets.iter().find(|a| {
        !a.browser_download_url.is_empty()
            && a.name.starts_with("frp-gui-linux")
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
    let version = tag.trim_start_matches(['v', 'V']).to_string();
    if version.is_empty() {
        bail!("GitHub Release 缺少版本号");
    }
    let kind = current_package_kind();
    let asset = match kind {
        PackageKind::Deb => {
            let arch = deb_arch()?;
            pick_deb_asset(&gh.assets, &version, arch).ok_or_else(|| {
                anyhow!("最新版本 v{version} 未提供适合当前架构（{arch}）的 deb 安装包")
            })?
        }
        PackageKind::AppImage => {
            let arch = appimage_arch()?;
            pick_appimage_asset(&gh.assets, &version, arch).ok_or_else(|| {
                anyhow!("最新版本 v{version} 未提供适合当前架构（{arch}）的 AppImage")
            })?
        }
    };
    Ok(ReleaseInfo {
        version,
        tag,
        notes: gh.body,
        html_url: gh.html_url,
        kind,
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

fn is_elf_file(path: &Path) -> bool {
    use std::io::Read;
    let Ok(mut f) = std::fs::File::open(path) else {
        return false;
    };
    let mut magic = [0u8; 4];
    f.read_exact(&mut magic).is_ok() && &magic == b"\x7fELF"
}

/// 下载更新安装包到 `dir`，返回本地路径。已下载且文件有效时直接复用。
pub fn download_package(info: &ReleaseInfo, dir: &Path) -> Result<PathBuf> {
    download_package_with_progress(info, dir, &mut |_, _| {})
}

/// 带下载进度的版本：`progress(已下载字节, 总字节)`；
/// 总字节在服务端未提供 Content-Length 时为 `None`。
pub fn download_package_with_progress(
    info: &ReleaseInfo,
    dir: &Path,
    progress: &mut dyn FnMut(u64, Option<u64>),
) -> Result<PathBuf> {
    if info.asset_url.is_empty() {
        bail!("更新包下载地址为空");
    }
    let (ext, is_valid): (&str, fn(&Path) -> bool) = match info.kind {
        PackageKind::Deb => (".deb", is_deb_file),
        PackageKind::AppImage => (".AppImage", is_elf_file),
    };
    let file_name = Path::new(&info.asset_name)
        .file_name()
        .and_then(|s| s.to_str())
        .filter(|s| s.ends_with(ext))
        .ok_or_else(|| anyhow!("更新包文件名非法：{}", info.asset_name))?
        .to_string();
    std::fs::create_dir_all(dir).with_context(|| format!("创建更新目录 {} 失败", dir.display()))?;
    let dest = dir.join(&file_name);
    if is_valid(&dest) {
        if let Ok(meta) = std::fs::metadata(&dest) {
            progress(meta.len(), Some(meta.len()));
        }
        return Ok(dest);
    }
    let _ = std::fs::remove_file(&dest);
    crate::binary::download_to_with_progress(&info.asset_url, &dest, progress)
        .with_context(|| format!("下载 {}", file_name))?;
    if !is_valid(&dest) {
        let _ = std::fs::remove_file(&dest);
        match info.kind {
            PackageKind::Deb => bail!("下载的文件不是有效的 deb 安装包"),
            PackageKind::AppImage => bail!("下载的文件不是有效的 AppImage"),
        }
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

/// 按运行方式安装更新包：deb 走系统包管理器，AppImage 替换当前 AppImage 文件。
pub fn install_package(info: &ReleaseInfo, package: &Path) -> Result<()> {
    match info.kind {
        PackageKind::Deb => install_deb(package),
        PackageKind::AppImage => install_appimage(package),
    }
}

/// 用下载好的 AppImage 替换当前正在运行的 AppImage 文件。
pub fn install_appimage(appimage: &Path) -> Result<()> {
    let target = running_as_appimage().ok_or_else(|| anyhow!("未检测到当前 AppImage 路径"))?;
    replace_appimage(appimage, &target)
}

/// 把 `package` 原子替换到 `target`：先复制到同目录临时文件再 rename，
/// 避免写一半把原文件弄坏；目标在用户目录下，不需要管理员权限。
fn replace_appimage(package: &Path, target: &Path) -> Result<()> {
    let package = package
        .canonicalize()
        .with_context(|| format!("找不到安装包 {}", package.display()))?;
    if !is_elf_file(&package) {
        bail!("{} 不是有效的 AppImage 文件", package.display());
    }
    let target = target
        .canonicalize()
        .unwrap_or_else(|_| target.to_path_buf());
    let parent = target
        .parent()
        .ok_or_else(|| anyhow!("AppImage 路径非法：{}", target.display()))?;
    let file_name = target
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| anyhow!("AppImage 路径非法：{}", target.display()))?;
    let tmp = parent.join(format!(".{file_name}.new-{}", std::process::id()));
    std::fs::copy(&package, &tmp).with_context(|| format!("写入 {}", tmp.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755))
            .with_context(|| format!("设置权限 {}", tmp.display()))?;
    }
    if let Err(e) = std::fs::rename(&tmp, &target) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e).with_context(|| format!("替换 AppImage {} 失败", target.display()));
    }
    Ok(())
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

    #[test]
    fn 选择当前架构的_appimage_资产() {
        let assets = vec![
            GhAsset {
                name: "frp-gui-linux-0.2.0-aarch64.AppImage".into(),
                browser_download_url: "https://example.com/aarch64.AppImage".into(),
            },
            GhAsset {
                name: "frp-gui-linux-0.2.0-x86_64.AppImage".into(),
                browser_download_url: "https://example.com/x86_64.AppImage".into(),
            },
        ];
        let picked = pick_appimage_asset(&assets, "0.2.0", "x86_64").unwrap();
        assert_eq!(picked.name, "frp-gui-linux-0.2.0-x86_64.AppImage");
        assert!(pick_appimage_asset(&assets, "0.2.0", "riscv64").is_none());
    }

    #[test]
    fn 替换_appimage_会原子覆盖目标文件() {
        let dir = tempfile::tempdir().unwrap();
        let package = dir.path().join("new.AppImage");
        let target = dir.path().join("app.AppImage");
        std::fs::write(&package, b"\x7fELF-new").unwrap();
        std::fs::write(&target, b"\x7fELF-old").unwrap();

        replace_appimage(&package, &target).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"\x7fELF-new");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&target).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o755);
        }
        let leftovers: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().contains(".new-"))
            .collect();
        assert!(leftovers.is_empty());
    }
}
