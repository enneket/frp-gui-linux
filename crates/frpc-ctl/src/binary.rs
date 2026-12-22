//! frpc 二进制管理：下载官方发行包、校验 SHA256、解包。

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use sha2::{Digest, Sha256};

/// 目标 frp 版本（升级需改这里并重跑集成测试）。
pub const FRP_VERSION: &str = "0.72.0";

const RELEASE_BASE: &str = "https://github.com/fatedier/frp/releases/download";

/// 当前平台对应的发行包名，例如 `frp_0.72.0_linux_amd64.tar.gz`。
pub fn asset_name(version: &str) -> Result<String> {
    let os = std::env::consts::OS;
    if os != "linux" {
        bail!("当前只支持 Linux，检测到 {os}");
    }
    let arch = match std::env::consts::ARCH {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        "arm" => "arm",
        other => bail!("不支持的架构 {other}"),
    };
    Ok(format!("frp_{version}_linux_{arch}.tar.gz"))
}

/// 校验和文件名。
pub fn checksum_file_name() -> String {
    "frp_sha256_checksums.txt".to_string()
}

/// 解析 `sha256sum` 风格的清单，返回 `文件名 -> 十六进制摘要`。
pub fn parse_checksums(text: &str) -> std::collections::BTreeMap<String, String> {
    let mut map = std::collections::BTreeMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        // 格式：<64位十六进制>  <文件名>（文件名可能以 * 开头，表示二进制模式）
        let mut parts = line.splitn(2, char::is_whitespace);
        let Some(sum) = parts.next() else { continue };
        let Some(name) = parts.next() else { continue };
        let name = name.trim().trim_start_matches('*').trim();
        if sum.len() != 64 || !sum.chars().all(|c| c.is_ascii_hexdigit()) {
            continue;
        }
        map.insert(name.to_string(), sum.to_ascii_lowercase());
    }
    map
}

/// 计算文件的 SHA256（十六进制小写）。
pub fn sha256_file(path: &Path) -> Result<String> {
    let mut f = std::fs::File::open(path).with_context(|| format!("打开 {}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

/// 校验文件的 SHA256 是否与期望一致。
pub fn verify_sha256(path: &Path, expected: &str) -> Result<()> {
    let actual = sha256_file(path)?;
    if actual != expected.to_ascii_lowercase() {
        bail!(
            "SHA256 校验失败：{} 期望 {} 实际 {}",
            path.display(),
            expected,
            actual
        );
    }
    Ok(())
}

/// 随应用包分发的 frpc 路径（deb 装在 `/usr/lib/frp-gui-linux/frpc`，
/// AppImage / 开发构建放在可执行文件同目录）。
///
/// 放在安装目录而非 `/usr/bin`，避免与系统自带的 `frpc` 命令冲突。
pub fn bundled_path() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    bundled_path_for(&exe)
}

/// 按可执行文件路径推导随包 frpc 位置（便于单元测试）。
fn bundled_path_for(exe: &Path) -> Option<PathBuf> {
    let dir = exe.parent()?;
    let mut candidates = vec![dir.join("frpc")];
    if let Some(prefix) = dir.parent() {
        candidates.push(prefix.join("lib").join("frp-gui-linux").join("frpc"));
    }
    candidates.into_iter().find(|p| p.is_file())
}

/// frpc 二进制管理器。
pub struct BinaryManager {
    root: PathBuf,
}

impl BinaryManager {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// 某版本二进制的目标路径。
    pub fn target_path(&self, version: &str) -> PathBuf {
        self.root.join(version).join("frpc")
    }

    /// 若目标已存在且可执行，直接返回。
    pub fn cached(&self, version: &str) -> Option<PathBuf> {
        let p = self.target_path(version);
        if p.is_file() {
            Some(p)
        } else {
            None
        }
    }

    /// 在 PATH 中查找系统已安装的 frpc。
    pub fn find_system(&self) -> Option<PathBuf> {
        let path = std::env::var_os("PATH")?;
        for dir in std::env::split_paths(&path) {
            let candidate = dir.join("frpc");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
        None
    }

    /// 下载并解压指定版本的 frpc，返回二进制路径。
    ///
    /// 流程：下载发行包 → 用官方 `frp_sha256_checksums.txt` 校验 → 解出 `frpc`。
    pub fn download(&self, version: &str) -> Result<PathBuf> {
        let asset = asset_name(version)?;
        let base = format!("{RELEASE_BASE}/v{version}");
        // 下载目录固定（不放临时目录），这样应用重启后还能从断点继续。
        let tmp_dir = crate::paths::data_dir().join("download");
        std::fs::create_dir_all(&tmp_dir)?;

        let archive = tmp_dir.join(&asset);
        let sums = tmp_dir.join(checksum_file_name());

        download_to(&format!("{base}/{asset}"), &archive)?;
        download_to(&format!("{base}/{}", checksum_file_name()), &sums)?;

        let sums_text = std::fs::read_to_string(&sums)
            .with_context(|| format!("读取校验和文件 {}", sums.display()))?;
        let table = parse_checksums(&sums_text);
        let expected = table
            .get(&asset)
            .with_context(|| format!("校验和清单里没有 {asset}"))?
            .clone();
        verify_sha256(&archive, &expected)?;

        let target = self.target_path(version);
        std::fs::create_dir_all(target.parent().expect("binary parent"))?;
        extract_frpc(&archive, &target)?;
        set_executable(&target)?;
        let _ = std::fs::remove_file(&archive);
        let _ = std::fs::remove_file(&sums);
        Ok(target)
    }

    /// 拿到可用的 frpc：优先已缓存，其次系统安装，最后才下载。
    pub fn ensure(&self, version: &str) -> Result<PathBuf> {
        if let Some(p) = self.cached(version) {
            return Ok(p);
        }
        if let Some(p) = self.find_system() {
            return Ok(p);
        }
        self.download(version)
    }
}

/// 下载文件到 `dest`，支持**断点续传**与自动重试。
///
/// 网络抖动、连接被重置时保留已下载的字节并从断点继续，
/// 而不是每次从头再来（发行包十几兆，弱网下从头下代价很大）。
pub(crate) fn download_to(url: &str, dest: &Path) -> Result<()> {
    download_to_with_progress(url, dest, &mut |_, _| {})
}

/// 带下载进度的版本：`progress(已下载字节, 总字节)`；
/// 服务端未提供 Content-Length 时总字节为 `None`。
pub(crate) fn download_to_with_progress(
    url: &str,
    dest: &Path,
    progress: &mut dyn FnMut(u64, Option<u64>),
) -> Result<()> {
    const MAX_ATTEMPTS: usize = 8;
    const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);

    let agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        // 不设全局超时，改用「每次读超时」：连接卡死时能及时中断并续传。
        .timeout_global(None)
        .timeout_per_read(Some(Duration::from_secs(20)))
        .timeout_connect(Some(Duration::from_secs(20)))
        .build()
        .new_agent();

    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("创建目录 {}", parent.display()))?;
    }
    let part = dest.with_extension("part");

    let mut last_err = String::new();
    for attempt in 1..=MAX_ATTEMPTS {
        let have = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
        let mut req = agent.get(url);
        if have > 0 {
            req = req.header("Range", &format!("bytes={have}-"));
        }
        let resp = match req.call() {
            Ok(r) => r,
            Err(e) => {
                last_err = e.to_string();
                tracing::warn!("下载 {url} 第 {attempt} 次失败：{e}（已保留 {have} 字节）");
                sleep_backoff(attempt);
                continue;
            }
        };
        let status = resp.status().as_u16();
        if !(200..300).contains(&status) {
            bail!("下载 {url} 返回 {status}");
        }
        // 206 = 服务端接受了 Range；200 = 忽略了 Range，只能从头下
        let resume = status == 206 && have > 0;
        if have > 0 && !resume {
            let _ = std::fs::remove_file(&part);
        }
        let base = if resume { have } else { 0 };
        let total = resp
            .headers()
            .get("content-length")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.trim().parse::<u64>().ok())
            .map(|len| base + len);
        progress(base, total);
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .append(resume)
            .open(&part)
            .with_context(|| format!("打开 {}", part.display()))?;
        let copy_result = (|| -> std::io::Result<u64> {
            let mut reader = resp.into_body().into_reader();
            let mut buf = [0u8; 64 * 1024];
            let mut downloaded = base;
            let mut last_report = Instant::now();
            loop {
                let n = reader.read(&mut buf)?;
                if n == 0 {
                    return Ok(downloaded);
                }
                f.write_all(&buf[..n])?;
                downloaded += n as u64;
                if last_report.elapsed() >= PROGRESS_INTERVAL {
                    progress(downloaded, total);
                    last_report = Instant::now();
                }
            }
        })();
        match copy_result {
            Ok(downloaded) => {
                drop(f);
                progress(downloaded, total);
                std::fs::rename(&part, dest)
                    .with_context(|| format!("重命名 {} -> {}", part.display(), dest.display()))?;
                return Ok(());
            }
            Err(e) => {
                last_err = e.to_string();
                let got = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
                tracing::warn!("下载 {url} 中断：{e}（已下载 {got} 字节，下次从断点继续）");
                sleep_backoff(attempt);
            }
        }
    }
    bail!("下载 {url} 失败（重试 {MAX_ATTEMPTS} 次）：{last_err}")
}

/// 指数退避：1s、2s、4s……最多 30s。
fn sleep_backoff(attempt: usize) {
    let secs = (1u64 << attempt.min(5)).min(30);
    std::thread::sleep(Duration::from_secs(secs));
}

/// 从 `.tar.gz` 中解出 `frpc` 到指定路径。
fn extract_frpc(archive: &Path, target: &Path) -> Result<()> {
    let file = std::fs::File::open(archive)?;
    let gz = flate2::read::GzDecoder::new(file);
    let mut tar = tar::Archive::new(gz);
    for entry in tar.entries()? {
        let mut entry = entry?;
        let path = entry.path()?.to_path_buf();
        let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
        if name != "frpc" {
            continue;
        }
        let mut out =
            std::fs::File::create(target).with_context(|| format!("创建 {}", target.display()))?;
        std::io::copy(&mut entry, &mut out)?;
        return Ok(());
    }
    bail!("发行包 {} 里没有 frpc", archive.display())
}

#[cfg(unix)]
fn set_executable(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mut perms = std::fs::metadata(path)?.permissions();
    perms.set_mode(0o755);
    std::fs::set_permissions(path, perms)?;
    Ok(())
}

#[cfg(not(unix))]
fn set_executable(_path: &Path) -> Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_path_prefers_sibling_then_usr_lib() {
        let tmp = tempfile::tempdir().unwrap();
        let bin = tmp.path().join("usr/bin");
        std::fs::create_dir_all(&bin).unwrap();
        let exe = bin.join("frp-gui-linux");

        assert_eq!(bundled_path_for(&exe), None);

        let lib = tmp.path().join("usr/lib/frp-gui-linux");
        std::fs::create_dir_all(&lib).unwrap();
        std::fs::write(lib.join("frpc"), b"x").unwrap();
        assert_eq!(bundled_path_for(&exe), Some(lib.join("frpc")));

        std::fs::write(bin.join("frpc"), b"x").unwrap();
        assert_eq!(bundled_path_for(&exe), Some(bin.join("frpc")));
    }

    #[test]
    fn 下载会回报进度() {
        use std::io::{BufRead, BufReader, Write};
        use std::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            loop {
                line.clear();
                if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                    break;
                }
            }
            stream
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 11\r\nConnection: close\r\n\r\nhello world",
                )
                .unwrap();
        });

        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("payload.bin");
        let mut reports = Vec::new();
        download_to_with_progress(
            &format!("http://{addr}/payload.bin"),
            &dest,
            &mut |downloaded, total| reports.push((downloaded, total)),
        )
        .unwrap();
        server.join().unwrap();

        assert_eq!(std::fs::read(&dest).unwrap(), b"hello world");
        assert_eq!(reports.first(), Some(&(0, Some(11))));
        assert_eq!(reports.last(), Some(&(11, Some(11))));
    }
}
