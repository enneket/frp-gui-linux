//! 调用 `frpc verify` 做配置预校验。
//!
//! GUI 在保存隧道前先把「静态隧道 + store 内容」合并成一份完整配置，
//! 交给官方校验器把关，避免手改 TOML 导致 frpc 启动失败。

use std::path::Path;
use std::process::Command;

use anyhow::{bail, Context, Result};

/// 用 frpc 自带的校验器检查配置文件。
pub fn verify_config(binary: &Path, config_path: &Path) -> Result<()> {
    let output = Command::new(binary)
        .arg("verify")
        .arg("-c")
        .arg(config_path)
        .output()
        .with_context(|| format!("执行 {} verify", binary.display()))?;

    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let msg = if stderr.trim().is_empty() {
        stdout.trim().to_string()
    } else {
        stderr.trim().to_string()
    };
    bail!("配置校验未通过：{msg}")
}

/// 用 frpc 跑一次短时登录探测，区分「端口不通 / token 不符 / TLS 失败」。
///
/// 走的是真实登录流程，因此能反映鉴权结果；配置里的 `loginFailExit` 不影响本探测，
/// 因为我们主动给它一个很短的超时。
pub fn probe_login(binary: &Path, config_path: &Path, timeout_secs: u64) -> Result<ProbeOutcome> {
    let mut child = Command::new(binary)
        .arg("-c")
        .arg(config_path)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .with_context(|| format!("启动 {} 进行探测", binary.display()))?;

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(timeout_secs);
    // 进程在超时前没有退出，说明登录成功并保持着连接。
    let mut outcome = ProbeOutcome::StillRunning;
    while std::time::Instant::now() < deadline {
        match child.try_wait()? {
            Some(status) => {
                outcome = ProbeOutcome::Exited(status.code().unwrap_or(-1));
                break;
            }
            None => std::thread::sleep(std::time::Duration::from_millis(200)),
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    Ok(outcome)
}

/// 登录探测的粗粒度结果。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProbeOutcome {
    /// 在超时前仍未退出，说明登录成功并保持连接。
    StillRunning,
    /// 进程提前退出，退出码见内层。
    Exited(i32),
    /// 超时前没有任何结论。
    Timeout,
}
