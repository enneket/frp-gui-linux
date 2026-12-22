//! frpc 子进程守护：启动、状态观测、优雅停止。

use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result};

use crate::logs::{self, LogBuffer, LogHub};

/// 进程状态。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProcessState {
    /// 未运行。
    Stopped,
    /// 运行中。
    Running,
    /// 已异常退出（携带退出码）。
    Crashed(i32),
}

/// 一个受管的 frpc 进程。
pub struct FrpcProcess {
    child: Child,
    state: ProcessState,
    buffer: Arc<Mutex<LogBuffer>>,
    hub: LogHub,
}

impl FrpcProcess {
    /// 启动 frpc，并把 stdout/stderr 接到日志管道上。
    pub fn spawn(
        binary: &Path,
        config_path: &Path,
        buffer: Arc<Mutex<LogBuffer>>,
        hub: LogHub,
        log_dir: Option<&Path>,
    ) -> Result<Self> {
        let mut cmd = Command::new(binary);
        cmd.arg("-c")
            .arg(config_path)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .stdin(Stdio::null());
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            // 独立进程组：停止时能把整组一起收掉，不留孤儿。
            cmd.process_group(0);
            // 父进程（GUI）无论怎么退出——正常退出、被 SIGKILL、崩溃——
            // 内核都会给 frpc 发 SIGTERM，不留占着端口的孤儿。
            unsafe {
                cmd.pre_exec(|| {
                    if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM) == 0 {
                        Ok(())
                    } else {
                        Err(std::io::Error::last_os_error())
                    }
                });
            }
        }

        let mut child = cmd
            .spawn()
            .with_context(|| format!("启动 frpc: {}", binary.display()))?;

        // stdout / stderr 都落到当天的归档日志文件；两路共享一个句柄，按行加锁写入。
        let log_file = Arc::new(Mutex::new(logs::LogFile::open(log_dir)));
        if let Some(out) = child.stdout.take() {
            logs::pump(out, "out", hub.clone(), buffer.clone(), log_file.clone());
        }
        if let Some(err) = child.stderr.take() {
            logs::pump(err, "err", hub.clone(), buffer.clone(), log_file.clone());
        }

        Ok(Self {
            child,
            state: ProcessState::Running,
            buffer,
            hub,
        })
    }

    /// 查询当前状态（同时检测崩溃）。
    pub fn state(&mut self) -> ProcessState {
        if matches!(self.state, ProcessState::Running) {
            match self.child.try_wait() {
                Ok(Some(status)) => {
                    self.state = ProcessState::Crashed(status.code().unwrap_or(-1));
                }
                Ok(None) => {}
                Err(_) => {
                    self.state = ProcessState::Crashed(-1);
                }
            }
        }
        self.state.clone()
    }

    /// 进程 pid。
    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    /// 日志缓冲句柄。
    pub fn buffer(&self) -> Arc<Mutex<LogBuffer>> {
        self.buffer.clone()
    }

    /// 日志订阅句柄。
    pub fn hub(&self) -> LogHub {
        self.hub.clone()
    }

    /// 停止进程：先 SIGTERM 整个进程组，5 秒后 SIGKILL 兜底。
    pub fn stop(&mut self) {
        if matches!(self.state, ProcessState::Stopped) {
            return;
        }
        // Crashed 说明子进程已经被 wait 回收，无需再发信号（避免 pid 复用时误伤）。
        if matches!(self.state, ProcessState::Crashed(_)) {
            self.state = ProcessState::Stopped;
            return;
        }
        #[cfg(unix)]
        {
            let pid = self.child.id() as i32;
            // 负 pid = 整个进程组。
            unsafe {
                libc::kill(-pid, libc::SIGTERM);
            }
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            while std::time::Instant::now() < deadline {
                match self.child.try_wait() {
                    Ok(Some(_)) => {
                        self.state = ProcessState::Stopped;
                        return;
                    }
                    Ok(None) => std::thread::sleep(std::time::Duration::from_millis(100)),
                    Err(_) => break,
                }
            }
            unsafe {
                libc::kill(-pid, libc::SIGKILL);
            }
            let _ = self.child.wait();
            self.state = ProcessState::Stopped;
        }
        #[cfg(not(unix))]
        {
            let _ = self.child.kill();
            let _ = self.child.wait();
            self.state = ProcessState::Stopped;
        }
    }
}

impl Drop for FrpcProcess {
    fn drop(&mut self) {
        self.stop();
    }
}

/// pid 文件路径：与配置文件同目录，`<配置>.pid`。
pub fn pid_path(config_path: &Path) -> std::path::PathBuf {
    let mut name = config_path
        .file_name()
        .map(|s| s.to_os_string())
        .unwrap_or_else(|| "frpc".into());
    name.push(".pid");
    config_path.with_file_name(name)
}

/// 记录 pid，便于下次启动时清理残留进程。
pub fn write_pid(config_path: &Path, pid: u32) -> Result<()> {
    let path = pid_path(config_path);
    crate::config::write_atomic(&path, pid.to_string().as_bytes(), 0o600)?;
    Ok(())
}

/// 清理 pid 文件。
pub fn clear_pid(config_path: &Path) {
    let _ = std::fs::remove_file(pid_path(config_path));
}

/// 杀掉上一次遗留的 frpc 进程。
///
/// GUI 被强杀（SIGKILL / 进程退出）时析构函数不会执行，frpc 会变成孤儿，
/// 占着 admin 端口，导致下次启动直接失败。这里按 pid 文件定位，
/// 并且**再核对一次 cmdline**确实指向同一个配置文件才动手，
/// 避免 pid 复用时误杀无关进程。
pub fn kill_stale(config_path: &Path) -> Result<()> {
    let path = pid_path(config_path);
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Ok(());
    };
    let Ok(pid) = text.trim().parse::<u32>() else {
        let _ = std::fs::remove_file(&path);
        return Ok(());
    };
    if pid == std::process::id() {
        let _ = std::fs::remove_file(&path);
        return Ok(());
    }

    // 确认这个 pid 真的是我们起的 frpc
    let cmdline = std::fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
    let cmdline = String::from_utf8_lossy(&cmdline).replace('\0', " ");
    let expect = config_path.to_string_lossy().to_string();
    if cmdline.is_empty() || !cmdline.contains(&expect) {
        // 进程早没了，或者 pid 被别的程序复用了：只清 pid 文件。
        let _ = std::fs::remove_file(&path);
        return Ok(());
    }

    #[cfg(unix)]
    {
        let pgid = pid as i32;
        unsafe {
            libc::kill(-pgid, libc::SIGTERM);
            libc::kill(pid as i32, libc::SIGTERM);
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            if !std::path::Path::new(&format!("/proc/{pid}")).exists() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        if std::path::Path::new(&format!("/proc/{pid}")).exists() {
            unsafe {
                libc::kill(-pgid, libc::SIGKILL);
                libc::kill(pid as i32, libc::SIGKILL);
            }
        }
    }
    let _ = std::fs::remove_file(&path);
    Ok(())
}
