//! 数据目录布局（XDG 约定）。

use std::path::{Path, PathBuf};

/// 应用名，用于所有目录与配置的命名。
pub const APP_NAME: &str = "frp-gui-linux";

fn env_dir(key: &str, fallback: &str) -> PathBuf {
    match std::env::var_os(key) {
        Some(v) if !v.is_empty() => PathBuf::from(v),
        _ => expand_home(Path::new(fallback)),
    }
}

/// 用户主目录。
pub fn home_dir() -> PathBuf {
    match std::env::var_os("HOME") {
        Some(v) if !v.is_empty() => PathBuf::from(v),
        _ => PathBuf::from("/"),
    }
}

/// 把路径开头的 `~` 展开成主目录。
///
/// XDG 变量没设置时必须做这一步，否则 `~/.config/frp-gui-linux` 会被当成
/// 相对路径（字面量带波浪号），配置就写到当前目录底下去了。
pub fn expand_home(path: &Path) -> PathBuf {
    if let Ok(rest) = path.strip_prefix("~") {
        let rest = rest.to_string_lossy();
        let rest = rest.trim_start_matches('/');
        let mut out = home_dir();
        if !rest.is_empty() {
            out = out.join(rest);
        }
        return out;
    }
    path.to_path_buf()
}

/// 配置目录：`$XDG_CONFIG_HOME/frp-gui-linux`（默认 `~/.config/frp-gui-linux`）。
pub fn config_dir() -> PathBuf {
    env_dir("XDG_CONFIG_HOME", "~/.config").join(APP_NAME)
}

/// 数据目录：`$XDG_DATA_HOME/frp-gui-linux`（默认 `~/.local/share/frp-gui-linux`）。
pub fn data_dir() -> PathBuf {
    env_dir("XDG_DATA_HOME", "~/.local/share").join(APP_NAME)
}

/// GUI 自身元数据（服务器列表、UI 偏好）。
pub fn app_config_path() -> PathBuf {
    config_dir().join("app.json")
}

/// token 兜底存储（系统 keyring 不可用时才创建）。
pub fn credentials_path() -> PathBuf {
    config_dir().join("credentials")
}

/// 某个服务器实例的工作目录。
pub fn server_dir(server_id: &str) -> PathBuf {
    config_dir().join("servers").join(server_id)
}

/// 某实例生成的 `frpc.toml`。
pub fn server_config_path(server_id: &str) -> PathBuf {
    server_dir(server_id).join("frpc.toml")
}

/// 某实例的 frpc store 源文件（由 frpc 自己原子写）。
pub fn server_store_path(server_id: &str) -> PathBuf {
    server_dir(server_id).join("store.json")
}

/// 下载的 frpc 二进制根目录。
pub fn binary_root() -> PathBuf {
    data_dir().join("bin")
}

/// 某版本的 frpc 二进制路径。
pub fn binary_path(version: &str) -> PathBuf {
    binary_root().join(version).join("frpc")
}

/// 日志目录。
pub fn log_root() -> PathBuf {
    data_dir().join("logs")
}

/// 某实例的历史日志目录：每次启动 frpc 生成一份按时间戳命名的会话日志。
pub fn logs_dir(server_id: &str) -> PathBuf {
    log_root().join(server_id)
}

/// 确保目录存在（幂等）。
pub fn ensure_dir(path: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(path)
}
