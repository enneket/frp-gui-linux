//! 应用状态（渲染用）与运行时控制器（副作用）。

use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use anyhow::{anyhow, Context, Result};
use frpc_ctl::admin::{AdminClient, ProxyStatus};
use frpc_ctl::binary::{BinaryManager, FRP_VERSION};
use frpc_ctl::config::{self, FrpcConfig};
use frpc_ctl::credentials::{random_admin_password, Credentials};
use frpc_ctl::logs::{LogBuffer, LogFileInfo, LogHub};
use frpc_ctl::metrics::{self, MetricsSnapshot};
use frpc_ctl::model::{AppConfig, ProxyType, ServerInstance, Tunnel};
use frpc_ctl::paths;
use frpc_ctl::process::{FrpcProcess, ProcessState};
use frpc_ctl::store::{StoreClient, StoreFile};
use frpc_ctl::update::{self, ReleaseInfo};
use rune::credentials::Credentials as Keyring;
use rune::{TextEdit, Tx};

use crate::validation::FieldErrors;

/// 左侧导航的四个页面。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tab {
    Overview,
    Servers,
    Tunnels,
    Logs,
}

/// 日志页的子视图：本次日志 / 归档日志。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LogView {
    Current,
    History,
}

/// 连接状态。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConnState {
    Stopped,
    Starting,
    Connected,
    Reconnecting,
    Failed(String),
}

impl ConnState {
    pub fn label(&self) -> String {
        match self {
            ConnState::Stopped => "未启动".to_string(),
            ConnState::Starting => "连接中".to_string(),
            ConnState::Connected => "已连接".to_string(),
            ConnState::Reconnecting => "重连中".to_string(),
            ConnState::Failed(e) => format!("失败：{e}"),
        }
    }

    pub fn is_running(&self) -> bool {
        matches!(
            self,
            ConnState::Starting | ConnState::Connected | ConnState::Reconnecting
        )
    }
}

/// 一台 frps 服务器在界面上的呈现。
#[derive(Clone, Debug)]
pub struct ServerView {
    pub instance: ServerInstance,
    pub conn: ConnState,
    pub statuses: Vec<ProxyStatus>,
}

/// 新增/编辑服务器的表单。
pub struct ServerForm {
    pub name: TextEdit,
    pub addr: TextEdit,
    pub port: TextEdit,
    pub token: TextEdit,
    pub protocol: TextEdit,
    pub tls: bool,
    pub user: TextEdit,
    pub login_fail_exit: bool,
    pub admin_port: TextEdit,
    pub metrics_port: TextEdit,
    /// 保存校验产生的逐字段错误提示。
    pub errors: FieldErrors,
}

impl Default for ServerForm {
    fn default() -> Self {
        Self {
            name: TextEdit::default(),
            addr: TextEdit::default(),
            port: TextEdit::default(),
            token: TextEdit::default(),
            protocol: TextEdit::default(),
            tls: true,
            user: TextEdit::default(),
            login_fail_exit: false,
            admin_port: TextEdit::new("7400".to_string()),
            metrics_port: TextEdit::new("0".to_string()),
            errors: FieldErrors::default(),
        }
    }
}

/// 待二次确认的删除目标。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PendingDelete {
    /// 删除服务器（保留历史日志）。
    Server { id: String, name: String },
    /// 删除某台服务器下的隧道。
    Tunnel { server_id: String, name: String },
}

/// 新增/编辑隧道的表单。
pub struct TunnelForm {
    pub name: TextEdit,
    pub kind: ProxyType,
    pub local_ip: TextEdit,
    pub local_port: TextEdit,
    pub remote_port: TextEdit,
    pub subdomain: TextEdit,
    /// 自定义域名，多个用逗号分隔。
    pub custom_domains: TextEdit,
    /// 路由路径，多个用逗号分隔。
    pub locations: TextEdit,
    pub http_user: TextEdit,
    pub http_password: TextEdit,
    pub secret: TextEdit,
    /// 允许访问的用户，多个用逗号分隔。
    pub allow_users: TextEdit,
    pub use_encryption: bool,
    pub use_compression: bool,
    /// 保存校验产生的逐字段错误提示。
    pub errors: FieldErrors,
}

impl Default for TunnelForm {
    fn default() -> Self {
        Self {
            name: TextEdit::default(),
            kind: ProxyType::Tcp,
            local_ip: TextEdit::default(),
            local_port: TextEdit::default(),
            remote_port: TextEdit::default(),
            subdomain: TextEdit::default(),
            custom_domains: TextEdit::default(),
            locations: TextEdit::default(),
            http_user: TextEdit::default(),
            http_password: TextEdit::default(),
            secret: TextEdit::default(),
            allow_users: TextEdit::default(),
            use_encryption: false,
            use_compression: false,
            errors: FieldErrors::default(),
        }
    }
}

/// 应用更新流程所处阶段。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdatePhase {
    Idle,
    Checking,
    UpToDate,
    /// 发现新版本，等待用户确认更新。
    Available(ReleaseInfo),
    Downloading(ReleaseInfo),
    Installing(ReleaseInfo),
    /// 已安装完成，等待重启应用。
    Installed(ReleaseInfo),
    Failed {
        info: ReleaseInfo,
        message: String,
    },
}

/// 更新包下载进度。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DownloadProgress {
    pub downloaded: u64,
    /// 服务端未提供 Content-Length 时为 `None`。
    pub total: Option<u64>,
}

/// 后台更新线程发回界面的事件。
pub enum UpdateEvent {
    Check(Result<Option<ReleaseInfo>, String>),
    Phase(UpdatePhase),
    Progress(DownloadProgress),
}

/// 后台任务（网络请求等耗时操作）发回界面线程的事件。
pub enum BgEvent {
    /// 一次 admin 状态轮询的结果。
    Status {
        server_id: String,
        /// 发起请求时的 frpc 会话序号，用于丢弃旧会话的迟到结果。
        session: u64,
        result: Result<Vec<ProxyStatus>, String>,
    },
    /// 后台停止 frpc 进程已完成。
    Stopped { server_id: String },
    /// 后台下载 frpc 已完成（成功时返回二进制路径）。
    BinaryReady {
        server_id: String,
        result: Result<PathBuf, String>,
    },
    /// 后台服务器连通性 / 登录探测已完成。
    ServerProbe { result: ServerProbe },
    /// 后台指标采集已完成。
    Metrics {
        server_id: String,
        session: u64,
        result: Result<MetricsSnapshot, String>,
    },
}

/// 服务器连接测试状态。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ServerProbe {
    #[default]
    Idle,
    Running,
    Ok(String),
    Failed(String),
}

/// 配置预览弹窗状态。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfigPreview {
    pub server_id: String,
    pub server_name: String,
    pub text: String,
    /// 校验或导出结果提示：(是否成功, 文案)。
    pub feedback: Option<(bool, String)>,
}

/// 启动请求的处理结果。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartOutcome {
    /// 已启动。
    Started,
    /// 本机没有可用的 frpc，已在后台下载，完成后自动启动。
    Downloading,
    /// 前一个 frpc 还在退出（或正在下载），已排队，稍后自动启动。
    Queued,
}

/// 界面状态。
pub struct AppState {
    pub tab: Tab,
    pub servers: Vec<ServerView>,
    pub logs: Vec<String>,
    pub notice: Option<String>,
    /// 提示条计时：已安排自动消失的提示文本与截止时刻（秒，取窗口时钟）。
    pub notice_timer: Option<(String, f64)>,
    pub server_form: ServerForm,
    pub tunnel_form: TunnelForm,
    /// 服务器表单的连接测试状态。
    pub server_probe: ServerProbe,
    /// 配置预览弹窗；为 None 时不展示。
    pub config_preview: Option<ConfigPreview>,
    /// 当前运行中服务器的指标快照。
    pub metrics: Option<MetricsSnapshot>,
    /// 指标采集失败信息。
    pub metrics_error: Option<String>,
    /// 已同步的指标会话序号。
    pub metrics_session: u64,
    pub show_server_form: bool,
    pub show_tunnel_form: bool,
    /// 正在编辑的服务器 id；为空表示表单用于新增。
    pub editing_server: Option<String>,
    /// 正在编辑的隧道名称（原名，作为主键）；为空表示表单用于新增。
    pub editing_tunnel: Option<String>,
    /// 等待二次确认的删除操作；仅在其为 Some 时展示确认对话框。
    pub pending_delete: Option<PendingDelete>,
    pub selected: Option<String>,
    /// 是否已安装开机自启单元。
    pub autostart: bool,
    /// frpc 异常退出后是否自动重启。
    pub auto_reconnect: bool,
    /// 最小化窗口时是否隐藏到托盘。
    pub minimize_to_tray: bool,
    /// 关闭窗口时是否隐藏到托盘（否则直接退出应用）。
    pub close_to_tray: bool,
    /// 无头截图的演示状态：置位后不再被运行时同步覆盖。
    pub demo: bool,
    /// 日志页当前展示「本次日志」还是「归档日志」。
    pub log_view: LogView,
    /// 当前服务器按天归档的日志文件列表（新→旧）。
    pub history_files: Vec<LogFileInfo>,
    /// 归档日志中选中的文件名。
    pub selected_history: Option<String>,
    /// 选中归档日志的内容（尾部若干行）。
    pub history_lines: Vec<String>,
    /// 归档日志保留天数的输入框。
    pub retention_input: TextEdit,
    /// 已同步的 frpc 会话序号；与运行时不符时清空本次日志。
    pub logs_session: u64,
    /// 应用更新阶段。
    pub update: UpdatePhase,
    /// 更新包下载进度。
    pub update_progress: DownloadProgress,
    /// 更新后台线程的事件通道；没有进行中的后台任务时为 None。
    pub update_rx: Option<Receiver<UpdateEvent>>,
    /// 是否展示更新弹窗（发现新版本、下载/安装进度、错误或完成提示）。
    pub show_update: bool,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            tab: Tab::Overview,
            servers: Vec::new(),
            logs: Vec::new(),
            notice: None,
            notice_timer: None,
            server_form: ServerForm::default(),
            tunnel_form: TunnelForm::default(),
            server_probe: ServerProbe::Idle,
            config_preview: None,
            metrics: None,
            metrics_error: None,
            metrics_session: 0,
            show_server_form: false,
            show_tunnel_form: false,
            editing_server: None,
            editing_tunnel: None,
            pending_delete: None,
            selected: None,
            autostart: autostart_enabled(),
            auto_reconnect: true,
            minimize_to_tray: true,
            close_to_tray: true,
            demo: false,
            log_view: LogView::Current,
            history_files: Vec::new(),
            selected_history: None,
            history_lines: Vec::new(),
            retention_input: TextEdit::new("7".to_string()),
            logs_session: 0,
            update: UpdatePhase::Idle,
            update_progress: DownloadProgress::default(),
            update_rx: None,
            show_update: false,
        }
    }
}

impl AppState {
    /// 当前选中的服务器（未显式选中时取第一台）。
    pub fn current(&self) -> Option<&ServerView> {
        match &self.selected {
            Some(id) => self.servers.iter().find(|s| &s.instance.id == id),
            None => self.servers.first(),
        }
    }

    /// 关闭服务器表单并清除编辑态。
    pub fn close_server_form(&mut self) {
        self.show_server_form = false;
        self.editing_server = None;
        self.server_form.errors = FieldErrors::default();
        self.server_probe = ServerProbe::Idle;
    }

    /// 打开空白的新增服务器表单。
    pub fn open_new_server_form(&mut self) {
        let mut form = ServerForm::default();
        let taken: Vec<u16> = runtime()
            .lock()
            .map(|rt| {
                rt.app
                    .servers
                    .iter()
                    .flat_map(|s| [s.admin_port, s.metrics_port])
                    .filter(|p| *p != 0)
                    .collect()
            })
            .unwrap_or_default();
        let admin_port = pick_admin_port(7400, &taken);
        let mut metrics_taken = taken;
        metrics_taken.push(admin_port);
        let metrics_port = pick_admin_port(7500, &metrics_taken);
        form.admin_port = TextEdit::new(admin_port.to_string());
        form.metrics_port = TextEdit::new(metrics_port.to_string());
        self.server_form = form;
        self.editing_server = None;
        self.server_probe = ServerProbe::Idle;
        self.show_server_form = true;
    }

    /// 关闭隧道表单并清除编辑态。
    pub fn close_tunnel_form(&mut self) {
        self.show_tunnel_form = false;
        self.editing_tunnel = None;
        self.tunnel_form.errors = FieldErrors::default();
    }

    /// 打开空白的新增隧道表单。
    pub fn open_new_tunnel_form(&mut self) {
        self.tunnel_form = TunnelForm::default();
        self.editing_tunnel = None;
        self.show_tunnel_form = true;
    }

    /// 打开编辑隧道表单，按现有隧道预填字段。
    pub fn open_edit_tunnel_form(&mut self, tunnel: &frpc_ctl::model::Tunnel) {
        self.tunnel_form = TunnelForm {
            name: TextEdit::new(tunnel.name.clone()),
            kind: tunnel.proxy_type,
            local_ip: TextEdit::new(tunnel.local_ip.clone()),
            local_port: TextEdit::new(tunnel.local_port.to_string()),
            remote_port: TextEdit::new(
                tunnel
                    .remote_port
                    .map(|p| p.to_string())
                    .unwrap_or_default(),
            ),
            subdomain: TextEdit::new(tunnel.subdomain.clone().unwrap_or_default()),
            custom_domains: TextEdit::new(tunnel.custom_domains.join(", ")),
            locations: TextEdit::new(tunnel.locations.join(", ")),
            http_user: TextEdit::new(tunnel.http_user.clone().unwrap_or_default()),
            http_password: TextEdit::new(tunnel.http_password.clone().unwrap_or_default()),
            secret: TextEdit::new(tunnel.secret_key.clone().unwrap_or_default()),
            allow_users: TextEdit::new(tunnel.allow_users.join(", ")),
            use_encryption: tunnel.transport.use_encryption,
            use_compression: tunnel.transport.use_compression,
            errors: FieldErrors::default(),
        };
        self.editing_tunnel = Some(tunnel.name.clone());
        self.show_tunnel_form = true;
    }

    /// 当前选中服务器的隧道列表。
    #[allow(dead_code)]
    pub fn current_tunnels(&self) -> Vec<&frpc_ctl::model::Tunnel> {
        match self.current() {
            Some(v) => v.instance.tunnels.iter().collect(),
            None => Vec::new(),
        }
    }

    /// 取消待确认的删除操作。
    pub fn cancel_pending_delete(&mut self) {
        self.pending_delete = None;
    }

    /// 执行已确认的删除操作，并把结果写入提示条。
    pub fn confirm_pending_delete(&mut self) {
        let Some(pending) = self.pending_delete.take() else {
            return;
        };
        match pending {
            PendingDelete::Server { id, .. } => {
                let mut rt = runtime().lock().expect("runtime lock");
                match rt.remove_server(&id) {
                    Ok(()) => {
                        if self.selected.as_deref() == Some(id.as_str()) {
                            self.selected = None;
                        }
                        if self.editing_server.as_deref() == Some(id.as_str()) {
                            self.close_server_form();
                        }
                        self.notice = Some("服务器已删除".to_string());
                    }
                    Err(e) => self.notice = Some(format!("删除失败：{e}")),
                }
            }
            PendingDelete::Tunnel { server_id, name } => {
                let mut rt = runtime().lock().expect("runtime lock");
                match rt.remove_tunnel(&server_id, &name) {
                    Ok(()) => self.notice = Some("隧道已删除".to_string()),
                    Err(e) => self.notice = Some(format!("删除失败：{e}")),
                }
            }
        }
    }
}

/// 全局运行时：进程、admin 客户端、日志订阅等副作用都挂在这里。
pub struct Runtime {
    pub app: AppConfig,
    pub creds: Credentials,
    /// 系统钥匙串；不可用时降级到 0600 文件。
    pub keyring: Option<Keyring>,
    pub proc: Option<FrpcProcess>,
    pub admin: Option<AdminClient>,
    pub store: Option<StoreClient>,
    pub log_rx: Option<Receiver<String>>,
    pub buffer: Arc<Mutex<LogBuffer>>,
    pub admin_password: String,
    pub active_server: Option<String>,
    /// admin 接口最近一次是否应答成功——用来区分「进程活着」和「真连上了」。
    pub admin_ok: bool,
    pub last_poll: Instant,
    pub restart_at: Option<Instant>,
    pub backoff_secs: u32,
    /// frpc 会话序号：每次成功启动递增，界面据此判断何时清空「本次日志」。
    pub session_seq: u64,
    /// 后台任务事件通道（UI 线程通过它接收网络等耗时操作的结果）。
    pub bg_tx: Sender<BgEvent>,
    pub bg_rx: Receiver<BgEvent>,
    /// 是否已有 admin 状态轮询在后台进行，避免请求堆积。
    pub status_in_flight: bool,
    /// 正在后台停止的服务器 id（frpc 进程仍在退出中）。
    pub stopping: Option<String>,
    /// 停止完成后需要自动启动的服务器 id（例如保存服务器后的重启）。
    pub pending_start: Option<String>,
    /// 正在后台下载 frpc 的服务器 id。
    pub downloading: Option<String>,
    /// 是否有后台连接测试在进行。
    pub probing: bool,
    /// 是否有后台指标采集在进行。
    pub metrics_in_flight: bool,
    /// 上次采集指标的时刻。
    pub last_metrics_poll: Instant,
}

impl Runtime {
    fn new() -> Self {
        let app = frpc_ctl::model::load_app_config();
        let creds = Credentials::load(&paths::credentials_path()).unwrap_or_default();
        let keyring = {
            let k = Keyring::system();
            if k.is_persistent() {
                Some(k)
            } else {
                None
            }
        };
        let (bg_tx, bg_rx) = channel();
        let mut rt = Self {
            app,
            creds,
            keyring,
            proc: None,
            admin: None,
            store: None,
            log_rx: None,
            buffer: Arc::new(Mutex::new(LogBuffer::new(5000))),
            admin_password: random_admin_password(),
            active_server: None,
            admin_ok: false,
            last_poll: Instant::now() - Duration::from_secs(10),
            restart_at: None,
            backoff_secs: 1,
            session_seq: 0,
            bg_tx,
            bg_rx,
            status_in_flight: false,
            stopping: None,
            pending_start: None,
            downloading: None,
            probing: false,
            metrics_in_flight: false,
            last_metrics_poll: Instant::now() - Duration::from_secs(10),
        };
        // 恢复上次运行中的服务器（开机自启 / 重启应用）；已删除的服务器直接忽略。
        if let Some(id) = rt.app.last_running_server.clone() {
            if rt.app.servers.iter().any(|s| s.id == id) {
                if let Err(e) = rt.start(&id) {
                    tracing::warn!("恢复上次运行的服务器 {id} 失败：{e}");
                }
            }
        }
        rt
    }

    /// 记录 / 清除上次运行中的服务器并落盘。
    fn remember_running(&mut self, server_id: Option<&str>) {
        let next = server_id.map(str::to_string);
        if self.app.last_running_server == next {
            return;
        }
        self.app.last_running_server = next;
        if let Err(e) = frpc_ctl::model::save_app_config(&self.app) {
            tracing::warn!("保存运行状态失败：{e}");
        }
    }

    /// 读取某台服务器的 token：优先系统钥匙串，其次 0600 文件。
    pub fn token_for(&self, server_id: &str) -> Option<String> {
        if let Some(k) = &self.keyring {
            if let Ok(Some(c)) = k.read(&format!("frp-gui-linux/{server_id}")) {
                return Some(String::from_utf8_lossy(c.secret()).to_string());
            }
        }
        self.creds.get(server_id).map(str::to_string)
    }

    /// 写入某台服务器的 token。
    pub fn set_token(&mut self, server_id: &str, token: &str) {
        if token.is_empty() {
            if let Some(k) = &self.keyring {
                let _ = k.delete(&format!("frp-gui-linux/{server_id}"));
            }
            self.creds.remove(server_id);
            let _ = self.creds.save(&paths::credentials_path());
            return;
        }
        if let Some(k) = &self.keyring {
            if k.write(
                &format!("frp-gui-linux/{server_id}"),
                server_id,
                token.as_bytes(),
            )
            .is_ok()
            {
                return;
            }
        }
        self.creds.set(server_id, token);
        let _ = self.creds.save(&paths::credentials_path());
    }

    /// 当前运行中的服务器实例。
    #[allow(dead_code)]
    pub fn active_instance(&self) -> Option<&ServerInstance> {
        let id = self.active_server.as_ref()?;
        self.app.servers.iter().find(|s| &s.id == id)
    }

    /// 找到本地已有的 frpc 二进制：随包的优先，其次已下载的，再次系统 PATH。
    pub fn available_binary(&self) -> Option<PathBuf> {
        if let Some(p) = frpc_ctl::binary::bundled_path() {
            return Some(p);
        }
        let mgr = BinaryManager::new(paths::binary_root());
        if let Some(p) = mgr.cached(FRP_VERSION) {
            return Some(p);
        }
        mgr.find_system()
    }

    /// 在后台下载 frpc，完成后通过 BgEvent::BinaryReady 通知界面线程继续启动。
    fn begin_binary_download(&mut self, server_id: &str) {
        self.downloading = Some(server_id.to_string());
        let tx = self.bg_tx.clone();
        let sid = server_id.to_string();
        std::thread::spawn(move || {
            let mgr = BinaryManager::new(paths::binary_root());
            let result = mgr
                .download(FRP_VERSION)
                .map_err(|e| format!("下载 frpc v{FRP_VERSION} 失败：{e:#}"));
            let _ = tx.send(BgEvent::BinaryReady {
                server_id: sid,
                result,
            });
        });
    }

    /// 生成某台服务器当前会写入的 frpc.toml 文本。
    pub fn render_server_config(&self, instance: &ServerInstance) -> String {
        let token = self.token_for(&instance.id);
        let store_path = paths::server_store_path(&instance.id);
        config::render(&FrpcConfig {
            server: instance,
            token: token.as_deref(),
            admin_password: &self.admin_password,
            store_path: &store_path,
            static_proxies: &[],
        })
    }

    /// 启动指定服务器的 frpc。
    pub fn start(&mut self, server_id: &str) -> Result<StartOutcome> {
        let mut instance = self
            .app
            .servers
            .iter()
            .find(|s| s.id == server_id)
            .cloned()
            .ok_or_else(|| anyhow!("找不到服务器 {server_id}"))?;

        // 上一个 frpc 还在后台退出：等它退完再启动，避免抢 admin 端口。
        if self.stopping.is_some() {
            self.pending_start = Some(server_id.to_string());
            return Ok(StartOutcome::Queued);
        }

        // 本机没有 frpc：后台下载，不阻塞界面线程。
        let Some(binary) = self.available_binary() else {
            self.pending_start = Some(server_id.to_string());
            if self.downloading.is_some() {
                return Ok(StartOutcome::Queued);
            }
            self.begin_binary_download(server_id);
            return Ok(StartOutcome::Downloading);
        };

        let dir = paths::server_dir(server_id);
        std::fs::create_dir_all(&dir)?;
        let cfg_path = paths::server_config_path(server_id);
        let store_path = paths::server_store_path(server_id);

        // 先清掉上次可能残留的 frpc（GUI 被强杀时会留下孤儿，占着 admin 端口）。
        if let Err(e) = frpc_ctl::process::kill_stale(&cfg_path) {
            tracing::warn!("清理残留 frpc 失败：{e}");
        }

        // admin 端口被占用或与其他服务器冲突时自动顺延，避免启动失败。
        let taken: Vec<u16> = self
            .app
            .servers
            .iter()
            .filter(|s| s.id != server_id)
            .flat_map(|s| [s.admin_port, s.metrics_port])
            .filter(|p| *p != 0)
            .collect();
        if !frpc_ctl::admin::is_port_free(instance.admin_port)
            || taken.contains(&instance.admin_port)
        {
            let next = pick_admin_port(instance.admin_port, &taken);
            if next != instance.admin_port {
                tracing::info!(
                    "admin 端口 {} 已被占用，自动改用 {}",
                    instance.admin_port,
                    next
                );
                instance.admin_port = next;
                if let Some(slot) = self.app.servers.iter_mut().find(|s| s.id == server_id) {
                    slot.admin_port = next;
                }
                let _ = frpc_ctl::model::save_app_config(&self.app);
            }
        }

        // metrics 端口同样避让，避免 frpc 因 metricsServer 端口冲突启动失败。
        if instance.metrics_port != 0 {
            let mut metrics_taken = taken.clone();
            metrics_taken.push(instance.admin_port);
            if !frpc_ctl::admin::is_port_free(instance.metrics_port)
                || metrics_taken.contains(&instance.metrics_port)
            {
                let next = pick_admin_port(instance.metrics_port, &metrics_taken);
                if next != instance.metrics_port {
                    tracing::info!(
                        "metrics 端口 {} 已被占用，自动改用 {}",
                        instance.metrics_port,
                        next
                    );
                    instance.metrics_port = next;
                    if let Some(slot) = self.app.servers.iter_mut().find(|s| s.id == server_id) {
                        slot.metrics_port = next;
                    }
                    let _ = frpc_ctl::model::save_app_config(&self.app);
                }
            }
        }

        let text = self.render_server_config(&instance);
        config::write_atomic(&cfg_path, text.as_bytes(), 0o600)?;

        // frpc 启动时按 store.json 加载隧道（frpc.toml 不写静态代理），
        // 这里先把 app.json 中已有的隧道同步过去，避免历史/预置隧道从未进入 store。
        StoreFile::new(&store_path).write(&instance.tunnels)?;

        let buffer = Arc::new(Mutex::new(LogBuffer::new(5000)));
        let hub = LogHub::new();
        let rx = hub.subscribe();

        // 日志按天归档（同一天多次启动追加到同一份文件）；同时按保留天数清理过期归档。
        let log_dir = paths::logs_dir(server_id);
        let _ = frpc_ctl::logs::prune_older_than(&log_dir, self.app.log_retention_days, None);
        let proc = FrpcProcess::spawn(&binary, &cfg_path, buffer.clone(), hub, Some(&log_dir))?;
        let _ = frpc_ctl::process::write_pid(&cfg_path, proc.pid());

        self.proc = Some(proc);
        self.buffer = buffer;
        self.log_rx = Some(rx);
        self.admin = Some(AdminClient::new(
            instance.admin_port,
            "frp-gui-linux",
            &self.admin_password,
        ));
        self.store = Some(StoreClient::new(AdminClient::new(
            instance.admin_port,
            "frp-gui-linux",
            &self.admin_password,
        )));
        self.active_server = Some(server_id.to_string());
        self.admin_ok = false;
        self.restart_at = None;
        self.backoff_secs = 1;
        self.session_seq += 1;
        self.status_in_flight = false;
        self.metrics_in_flight = false;
        self.last_metrics_poll = Instant::now() - Duration::from_secs(10);
        self.remember_running(Some(server_id));
        Ok(StartOutcome::Started)
    }

    /// 停止 frpc（不阻塞界面线程：等待进程退出的工作在后台完成）。
    pub fn stop(&mut self) {
        self.stop_with_wait(false);
    }

    /// 停止 frpc 并等待进程真正退出（用于退出应用、删除服务器等必须收尾的场景）。
    pub fn stop_blocking(&mut self) {
        self.stop_with_wait(true);
    }

    fn stop_with_wait(&mut self, wait: bool) {
        let cfg_path = self
            .active_server
            .as_ref()
            .map(|id| paths::server_config_path(id));
        self.pending_start = None;
        if let Some(mut p) = self.proc.take() {
            let server_id = self.active_server.clone().unwrap_or_default();
            if let Some(cfg) = &cfg_path {
                frpc_ctl::process::clear_pid(cfg);
            }
            if wait {
                p.stop();
            } else {
                self.stopping = Some(server_id.clone());
                let tx = self.bg_tx.clone();
                std::thread::spawn(move || {
                    p.stop();
                    let _ = tx.send(BgEvent::Stopped { server_id });
                });
            }
        } else if let Some(cfg) = &cfg_path {
            frpc_ctl::process::clear_pid(cfg);
        }
        self.admin = None;
        self.store = None;
        self.log_rx = None;
        self.active_server = None;
        self.admin_ok = false;
        self.status_in_flight = false;
        self.metrics_in_flight = false;
        self.restart_at = None;
    }

    /// 用户主动停止：停止 frpc 并清除「上次运行」记录，下次启动不再自动恢复。
    pub fn stop_and_clear(&mut self) {
        self.stop();
        self.remember_running(None);
    }

    /// 增删改隧道。
    ///
    /// * 该服务器的 frpc 正在跑 → 走 store API，**免重启**立即生效；
    ///   store API 不可用时降级为「写 store 文件 + `/api/reload`」。
    /// * frpc 没在跑 → 直接写 store 文件，下次启动 frpc 时随 store 一起加载。
    pub fn upsert_tunnel(&mut self, server_id: &str, tunnel: &Tunnel) -> Result<()> {
        if !self.app.servers.iter().any(|s| s.id == server_id) {
            return Err(anyhow!("找不到服务器 {server_id}"));
        }
        let live = self.active_server.as_deref() == Some(server_id);
        if live {
            if let Some(store) = &self.store {
                match store.upsert(tunnel) {
                    Ok(()) => {
                        self.sync_tunnel_list(server_id, tunnel);
                        return Ok(());
                    }
                    Err(e) => tracing::warn!("store API 失败，降级为写文件 + reload: {e}"),
                }
            }
            // 降级路径：写文件后让 frpc 重新加载。
            // reload 失败不回滚——文件已经落盘，下次启动 frpc 时会加载。
            let file = StoreFile::new(paths::server_store_path(server_id));
            file.upsert(tunnel)?;
            if let Some(admin) = &self.admin {
                if let Err(e) = admin.reload() {
                    tracing::warn!("reload 失败，隧道已写入 store 文件，下次启动 frpc 时生效: {e}");
                }
            }
            self.sync_tunnel_list(server_id, tunnel);
            return Ok(());
        }
        // frpc 没在跑：先落盘，等下次启动生效
        let file = StoreFile::new(paths::server_store_path(server_id));
        file.upsert(tunnel)?;
        self.sync_tunnel_list(server_id, tunnel);
        Ok(())
    }

    /// 删除隧道。
    pub fn remove_tunnel(&mut self, server_id: &str, name: &str) -> Result<()> {
        if !self.app.servers.iter().any(|s| s.id == server_id) {
            return Err(anyhow!("找不到服务器 {server_id}"));
        }
        let live = self.active_server.as_deref() == Some(server_id);
        if live {
            if let Some(store) = &self.store {
                if store.delete(name).is_ok() {
                    self.drop_tunnel_list(server_id, name);
                    return Ok(());
                }
            }
            let file = StoreFile::new(paths::server_store_path(server_id));
            file.remove(name)?;
            if let Some(admin) = &self.admin {
                if let Err(e) = admin.reload() {
                    tracing::warn!(
                        "reload 失败，隧道已从 store 文件移除，下次启动 frpc 时生效: {e}"
                    );
                }
            }
            self.drop_tunnel_list(server_id, name);
            return Ok(());
        }
        let file = StoreFile::new(paths::server_store_path(server_id));
        file.remove(name)?;
        self.drop_tunnel_list(server_id, name);
        Ok(())
    }

    /// 切换单条隧道的启用状态。
    pub fn toggle_tunnel(&mut self, server_id: &str, name: &str) -> Result<()> {
        let Some(mut tunnel) = self
            .app
            .servers
            .iter()
            .find(|s| s.id == server_id)
            .and_then(|s| s.tunnels.iter().find(|t| t.name == name).cloned())
        else {
            return Err(anyhow!("找不到隧道 {name}"));
        };
        tunnel.enabled = !tunnel.enabled;
        self.upsert_tunnel(server_id, &tunnel)
    }

    fn sync_tunnel_list(&mut self, server_id: &str, tunnel: &Tunnel) {
        if let Some(s) = self.app.servers.iter_mut().find(|s| s.id == server_id) {
            match s.tunnels.iter_mut().find(|t| t.name == tunnel.name) {
                Some(slot) => *slot = tunnel.clone(),
                None => s.tunnels.push(tunnel.clone()),
            }
            let _ = frpc_ctl::model::save_app_config(&self.app);
        }
    }

    fn drop_tunnel_list(&mut self, server_id: &str, name: &str) {
        if let Some(s) = self.app.servers.iter_mut().find(|s| s.id == server_id) {
            s.tunnels.retain(|t| t.name != name);
            let _ = frpc_ctl::model::save_app_config(&self.app);
        }
    }

    /// 新增或更新服务器配置。
    pub fn upsert_server(&mut self, instance: ServerInstance, token: Option<String>) -> Result<()> {
        let id = instance.id.clone();
        match self.app.servers.iter_mut().find(|s| s.id == id) {
            Some(slot) => *slot = instance,
            None => self.app.servers.push(instance),
        }
        if let Some(tok) = token {
            self.set_token(&id, &tok);
        }
        let _ = frpc_ctl::model::save_app_config(&self.app);
        Ok(())
    }

    /// 删除服务器：停掉运行中的 frpc，移除配置与凭据，清理配置目录。
    /// 历史日志目录保留。
    pub fn remove_server(&mut self, server_id: &str) -> Result<()> {
        if !self.app.servers.iter().any(|s| s.id == server_id) {
            return Err(anyhow!("找不到服务器 {server_id}"));
        }
        if self.active_server.as_deref() == Some(server_id) {
            self.stop_blocking();
        }
        self.app.servers.retain(|s| s.id != server_id);
        if self.app.last_running_server.as_deref() == Some(server_id) {
            self.app.last_running_server = None;
        }
        self.set_token(server_id, "");
        frpc_ctl::model::save_app_config(&self.app)?;
        let dir = paths::server_dir(server_id);
        if dir.exists() {
            std::fs::remove_dir_all(&dir)
                .with_context(|| format!("删除配置目录 {} 失败", dir.display()))?;
        }
        Ok(())
    }
}

/// systemd --user 单元路径。
fn autostart_unit_path() -> PathBuf {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".config")
        });
    base.join("systemd")
        .join("user")
        .join("frp-gui-linux.service")
}

/// 是否已安装开机自启单元。
pub fn autostart_enabled() -> bool {
    autostart_unit_path().exists()
}

/// 安装 / 卸载开机自启（systemd --user，免密）。
pub fn set_autostart(enabled: bool) -> Result<()> {
    let unit = autostart_unit_path();
    if !enabled {
        // 只 disable 不 --now：否则会顺手把正在跑的实例杀掉。
        let _ = std::process::Command::new("systemctl")
            .args(["--user", "disable", "frp-gui-linux.service"])
            .output();
        let _ = std::fs::remove_file(&unit);
        let _ = std::process::Command::new("systemctl")
            .args(["--user", "daemon-reload"])
            .status();
        return Ok(());
    }
    let exe = std::env::current_exe()?;
    if let Some(parent) = unit.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let content = format!(
        "[Unit]\nDescription=frp 客户端图形界面\nAfter=network-online.target\n\n[Service]\nType=simple\nExecStart={}\nRestart=on-failure\nRestartSec=5s\n\n[Install]\nWantedBy=default.target\n",
        exe.display()
    );
    std::fs::write(&unit, content)?;
    let _ = std::process::Command::new("systemctl")
        .args(["--user", "daemon-reload"])
        .status();
    let out = std::process::Command::new("systemctl")
        .args(["--user", "enable", "frp-gui-linux.service"])
        .status();
    if !out.map(|s| s.success()).unwrap_or(false) {
        anyhow::bail!("systemctl --user enable 失败");
    }
    Ok(())
}

static RUNTIME: OnceLock<Mutex<Runtime>> = OnceLock::new();

/// 取得全局运行时。
pub fn runtime() -> &'static Mutex<Runtime> {
    RUNTIME.get_or_init(|| Mutex::new(Runtime::new()))
}

/// 为服务器挑选一个可用的 admin 端口：避开已配置端口与正在监听的端口，从 `preferred` 起顺延。
pub fn pick_admin_port(preferred: u16, taken: &[u16]) -> u16 {
    let mut start = preferred.max(1);
    for _ in 0..50 {
        let Some(found) = frpc_ctl::admin::find_free_port(start, 50) else {
            break;
        };
        if !taken.contains(&found) {
            return found;
        }
        match found.checked_add(1) {
            Some(next) => start = next,
            None => break,
        }
    }
    preferred
}

/// 保存的窗口句柄：托盘与窗口行为（最小化到托盘）需要。
static APP_HANDLE: OnceLock<rune::AppHandle<AppState>> = OnceLock::new();

/// 记录窗口句柄，供托盘与窗口行为回调使用。
pub fn set_app_handle(handle: rune::AppHandle<AppState>) {
    let _ = APP_HANDLE.set(handle);
}

/// 用户关闭窗口时的处理：按配置决定隐藏到托盘还是退出应用。
pub fn on_close_request(tx: &mut Tx) -> rune::CloseResponse {
    let close_to_tray = runtime()
        .lock()
        .map(|rt| rt.app.close_to_tray)
        .unwrap_or(true);
    if close_to_tray {
        rune::CloseResponse::Close
    } else {
        tx.quit();
        rune::CloseResponse::Defer
    }
}

/// 窗口可见性变化：开启「最小化到托盘」时，最小化后隐藏窗口，只保留托盘图标。
pub fn on_window_visibility(visible: bool) {
    if visible {
        return;
    }
    let minimize_to_tray = runtime()
        .lock()
        .map(|rt| rt.app.minimize_to_tray)
        .unwrap_or(true);
    if minimize_to_tray {
        if let Some(handle) = APP_HANDLE.get() {
            handle.hide();
        }
    }
}

/// 在后台测试服务器连通性与登录，避免阻塞界面线程。
pub fn probe_server_async(input: crate::validation::ServerInput, token: Option<String>) {
    let mut rt = runtime().lock().expect("runtime lock");
    if rt.probing {
        return;
    }
    rt.probing = true;
    let binary = rt.available_binary();
    let tx = rt.bg_tx.clone();
    drop(rt);
    std::thread::spawn(move || {
        let result = run_server_probe(&input, token.as_deref(), binary.as_deref());
        let _ = tx.send(BgEvent::ServerProbe { result });
    });
}

fn run_server_probe(
    input: &crate::validation::ServerInput,
    token: Option<&str>,
    binary: Option<&Path>,
) -> ServerProbe {
    use frpc_ctl::admin::{find_free_port, probe_tcp, Reachability};
    match probe_tcp(&input.addr, input.port, Duration::from_secs(3)) {
        Reachability::Reachable => {}
        Reachability::DnsFailure(e) => return ServerProbe::Failed(format!("DNS 解析失败：{e}")),
        Reachability::ConnectFailure(e) => {
            return ServerProbe::Failed(format!("无法连接 {}:{}：{e}", input.addr, input.port))
        }
    }
    let Some(binary) = binary else {
        return ServerProbe::Ok(format!(
            "TCP 可达 {}:{}；未找到 frpc，跳过登录探测",
            input.addr, input.port
        ));
    };
    let Some(token) = token.filter(|t| !t.is_empty()) else {
        return ServerProbe::Failed("TCP 可达，但缺少 Token，无法进行登录探测".to_string());
    };

    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!("frp-gui-probe-{}-{nanos}", std::process::id()));
    if let Err(e) = std::fs::create_dir_all(&dir) {
        return ServerProbe::Failed(format!("创建临时目录失败：{e}"));
    }
    let cfg_path = dir.join("frpc.toml");
    let mut instance = ServerInstance::new("probe", "probe", input.addr.clone());
    instance.server_port = input.port;
    instance.user = input.user.clone();
    instance.transport_protocol = input.protocol.clone();
    instance.transport_tls = input.tls;
    // 登录失败立刻退出，才能用退出码判断鉴权是否成功。
    instance.login_fail_exit = true;
    instance.admin_port = find_free_port(17400, 200).unwrap_or(0);
    instance.metrics_port = 0;
    let text = config::render(&FrpcConfig {
        server: &instance,
        token: Some(token),
        admin_password: "probe",
        store_path: &dir.join("store.json"),
        static_proxies: &[],
    });
    let result = if let Err(e) = std::fs::write(&cfg_path, text) {
        ServerProbe::Failed(format!("写入临时配置失败：{e}"))
    } else {
        match frpc_ctl::verify::probe_login(binary, &cfg_path, 4) {
            Ok(frpc_ctl::verify::ProbeOutcome::StillRunning) => ServerProbe::Ok(format!(
                "连接成功：{}:{}，登录鉴权通过",
                input.addr, input.port
            )),
            Ok(frpc_ctl::verify::ProbeOutcome::Exited(code)) => ServerProbe::Failed(format!(
                "TCP 可达，但登录失败（frpc 退出码 {code}），请检查 Token、传输协议与 TLS 设置"
            )),
            Ok(frpc_ctl::verify::ProbeOutcome::Timeout) => {
                ServerProbe::Failed("登录探测超时，请检查网络与 frps 配置".to_string())
            }
            Err(e) => ServerProbe::Failed(format!("登录探测失败：{e}")),
        }
    };
    let _ = std::fs::remove_dir_all(&dir);
    result
}

/// 打开某台服务器的配置预览弹窗。
pub fn open_config_preview(s: &mut AppState, server_id: &str) {
    let (instance, local_text, admin) = {
        let rt = runtime().lock().expect("runtime lock");
        let Some(instance) = rt.app.servers.iter().find(|x| x.id == server_id).cloned() else {
            s.notice = Some("找不到要预览的服务器".to_string());
            return;
        };
        let local = rt.render_server_config(&instance);
        let admin = if rt.active_server.as_deref() == Some(server_id) {
            rt.admin.clone()
        } else {
            None
        };
        (instance, local, admin)
    };
    // 运行中的服务器优先读取 admin API 的当前生效配置，失败时回退本地生成。
    let text = admin
        .and_then(|a| a.get_config().ok())
        .filter(|t| !t.trim().is_empty())
        .unwrap_or(local_text);
    s.config_preview = Some(ConfigPreview {
        server_id: instance.id,
        server_name: instance.name,
        text,
        feedback: None,
    });
}

/// 用 frpc verify 校验预览中的配置。
pub fn verify_preview_config(s: &mut AppState) {
    let Some(text) = s.config_preview.as_ref().map(|p| p.text.clone()) else {
        return;
    };
    let binary = runtime().lock().ok().and_then(|rt| rt.available_binary());
    let Some(binary) = binary else {
        if let Some(p) = s.config_preview.as_mut() {
            p.feedback = Some((
                false,
                "未找到 frpc 二进制，无法校验配置（启动一次会自动下载）".to_string(),
            ));
        }
        return;
    };
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!("frp-gui-verify-{}-{nanos}", std::process::id()));
    let result = (|| -> Result<()> {
        std::fs::create_dir_all(&dir).with_context(|| format!("创建临时目录 {}", dir.display()))?;
        let cfg_path = dir.join("frpc.toml");
        config::write_atomic(&cfg_path, text.as_bytes(), 0o600)?;
        frpc_ctl::verify::verify_config(&binary, &cfg_path)
    })();
    let _ = std::fs::remove_dir_all(&dir);
    if let Some(p) = s.config_preview.as_mut() {
        p.feedback = Some(match result {
            Ok(()) => (true, "配置校验通过".to_string()),
            Err(e) => (false, format!("{e:#}")),
        });
    }
}

/// 把预览中的配置导出到 `~/.config/frp-gui-linux/exports/`。
pub fn export_preview_config(s: &mut AppState) {
    let Some((server_id, server_name, text)) = s
        .config_preview
        .as_ref()
        .map(|p| (p.server_id.clone(), p.server_name.clone(), p.text.clone()))
    else {
        return;
    };
    let safe: String = server_name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let stem = if safe.trim_matches('_').is_empty() {
        server_id
    } else {
        safe
    };
    let dir = paths::config_dir().join("exports");
    let path = dir.join(format!("{stem}-frpc.toml"));
    let result = (|| -> Result<std::path::PathBuf> {
        paths::ensure_dir(&dir)?;
        config::write_atomic(&path, text.as_bytes(), 0o600)?;
        Ok(path)
    })();
    if let Some(p) = s.config_preview.as_mut() {
        p.feedback = Some(match result {
            Ok(path) => (true, format!("已导出配置：{}", path.display())),
            Err(e) => (false, format!("导出失败：{e:#}")),
        });
    }
}

/// 无头截图用的演示状态（不碰磁盘配置，只喂给渲染层）。
pub fn demo_scene(s: &mut AppState) {
    s.demo = true;
    let id = ServerInstance::derive_id("127.0.0.1", 7000);
    let mut instance = ServerInstance::new(id, "示例 frps", "127.0.0.1");
    instance.server_port = 7000;

    let mut web = Tunnel::new("web", ProxyType::Http, 8080);
    web.subdomain = Some("demo".to_string());
    let mut ssh = Tunnel::new("ssh", ProxyType::Tcp, 22);
    ssh.remote_port = Some(60022);
    instance.tunnels.push(web);
    instance.tunnels.push(ssh);

    s.servers = vec![ServerView {
        instance,
        conn: ConnState::Connected,
        statuses: vec![
            ProxyStatus {
                name: "web".into(),
                proxy_type: "http".into(),
                status: "running".into(),
                err: String::new(),
                local_addr: "127.0.0.1:8080".into(),
                plugin: String::new(),
                remote_addr: "demo.example.com:80".into(),
                source: "store".into(),
            },
            ProxyStatus {
                name: "ssh".into(),
                proxy_type: "tcp".into(),
                status: "running".into(),
                err: String::new(),
                local_addr: "127.0.0.1:22".into(),
                plugin: String::new(),
                remote_addr: "127.0.0.1:60022".into(),
                source: "store".into(),
            },
        ],
    }];
    s.selected = Some(s.servers[0].instance.id.clone());
    s.logs = vec![
        "2026-12-02 20:10:01.203  INFO  client.go:291  try to connect to server...".to_string(),
        "2026-12-02 20:10:01.402  INFO  client.go:271  login to server success, get run id"
            .to_string(),
        "2026-12-02 20:10:01.405  INFO  proxy.go:117  [web] start proxy success".to_string(),
        "2026-12-02 20:10:01.407  INFO  proxy.go:117  [ssh] start proxy success".to_string(),
    ];
}

/// 演示状态 + 隧道页。
pub fn demo_tunnels_scene(s: &mut AppState) {
    demo_scene(s);
    s.tab = Tab::Tunnels;
}

/// 演示状态 + 日志页。
pub fn demo_logs_scene(s: &mut AppState) {
    demo_scene(s);
    s.tab = Tab::Logs;
}

/// 归档日志视图最多展示/读取的行数。
const HISTORY_MAX_LINES: usize = 400;

/// 界面当前选中服务器对应的归档日志目录 id。
fn history_server_id(s: &AppState) -> Option<String> {
    s.current().map(|v| v.instance.id.clone())
}

/// 切到「归档日志」：同步保留天数输入框并刷新归档文件列表。
pub fn open_history(s: &mut AppState) {
    s.log_view = LogView::History;
    let days = runtime()
        .lock()
        .map(|rt| rt.app.log_retention_days)
        .unwrap_or(7);
    s.retention_input = TextEdit::new(days.to_string());
    refresh_history(s);
}

/// 从磁盘重新枚举当前服务器的归档日志；选中文件仍在时保留选择，否则选最新一份。
pub fn refresh_history(s: &mut AppState) {
    let Some(id) = history_server_id(s) else {
        s.history_files.clear();
        s.selected_history = None;
        s.history_lines.clear();
        return;
    };
    let files = frpc_ctl::logs::list_files(&paths::logs_dir(&id));
    let keep_selected = s
        .selected_history
        .as_ref()
        .is_some_and(|name| files.iter().any(|f| &f.name == name));
    s.history_files = files;
    if keep_selected {
        if let Some(name) = s.selected_history.clone() {
            select_history(s, &name);
        }
    } else if let Some(name) = s.history_files.first().map(|f| f.name.clone()) {
        select_history(s, &name);
    } else {
        s.selected_history = None;
        s.history_lines.clear();
    }
}

/// 读取一份归档日志的内容（最多 HISTORY_MAX_LINES 行）。
pub fn select_history(s: &mut AppState, name: &str) {
    let Some(info) = s.history_files.iter().find(|f| f.name == name).cloned() else {
        return;
    };
    s.selected_history = Some(info.name);
    s.history_lines = frpc_ctl::logs::read_lines(&info.path, HISTORY_MAX_LINES);
}

/// 保存日志保留天数并立即清理当前服务器的过期日志。
pub fn save_log_retention(s: &mut AppState) {
    let days = match s.retention_input.text.trim().parse::<u32>() {
        Ok(d) => d,
        Err(_) => {
            s.notice = Some("保留天数需为非负整数（0 表示永久保留）".to_string());
            return;
        }
    };
    let server_id = history_server_id(s);
    let removed;
    {
        let mut rt = match runtime().lock() {
            Ok(g) => g,
            Err(_) => return,
        };
        let previous = rt.app.log_retention_days;
        rt.app.log_retention_days = days;
        if let Err(e) = frpc_ctl::model::save_app_config(&rt.app) {
            rt.app.log_retention_days = previous;
            s.notice = Some(format!("保存失败：{e}"));
            return;
        }
        removed = match server_id {
            Some(id) => frpc_ctl::logs::prune_older_than(&paths::logs_dir(&id), days, None),
            None => 0,
        };
    }
    s.notice = Some(if days == 0 {
        "已保存：归档日志永久保留".to_string()
    } else if removed > 0 {
        format!("已保存：保留 {days} 天，清理了 {removed} 份过期日志")
    } else {
        format!("已保存：保留 {days} 天")
    });
    s.retention_input = TextEdit::new(days.to_string());
    refresh_history(s);
}

/// 提示条自动消失前停留的秒数。
const NOTICE_SECS: f64 = 4.0;

/// 每帧轮询入口：同步运行时状态，并让提示条到点自动消失。
pub fn poll_state(state: &mut AppState, tx: &mut Tx) -> bool {
    let changed = sync_state(state);
    let update_changed = poll_update(state);
    let expired = tick_notice(state, tx);
    // 后台任务在跑或 frpc 正在运行时，安排下一次唤醒，保证结果和状态能及时刷新。
    if !state.demo {
        let delay = next_wake_delay();
        // 更新检查/下载线程没有自己的唤醒手段，靠定时轮询把进度与结果送进界面。
        let update_delay = state.update_rx.as_ref().map(|_| {
            if matches!(
                state.update,
                UpdatePhase::Checking | UpdatePhase::Downloading(_)
            ) {
                Duration::from_millis(100)
            } else {
                Duration::from_millis(500)
            }
        });
        let delay = match (delay, update_delay) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        if let Some(delay) = delay {
            tx.wake_after(delay);
        }
    }
    changed || update_changed || expired
}

/// 距离下一次需要轮询的时间：后台任务进行中用短间隔，否则按 admin 轮询节奏。
fn next_wake_delay() -> Option<Duration> {
    let rt = runtime().lock().ok()?;
    if rt.status_in_flight || rt.stopping.is_some() || rt.probing || rt.metrics_in_flight {
        return Some(Duration::from_millis(50));
    }
    if rt.downloading.is_some() {
        return Some(Duration::from_millis(200));
    }
    if rt.active_server.is_some() {
        let interval = if rt.admin_ok {
            Duration::from_millis(1500)
        } else {
            Duration::from_millis(200)
        };
        let remaining = interval.saturating_sub(rt.last_poll.elapsed());
        return Some(remaining.max(Duration::from_millis(50)));
    }
    None
}

/// 接收后台更新线程发回的事件并更新界面状态；返回是否有变化。
fn poll_update(state: &mut AppState) -> bool {
    let mut events = Vec::new();
    let mut disconnected = false;
    if let Some(rx) = &state.update_rx {
        loop {
            match rx.try_recv() {
                Ok(ev) => events.push(ev),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    disconnected = true;
                    break;
                }
            }
        }
    }
    if events.is_empty() && !disconnected {
        return false;
    }
    if disconnected {
        state.update_rx = None;
    }
    let had_events = !events.is_empty();
    for ev in events {
        apply_update_event(state, ev);
    }
    had_events || disconnected
}

fn apply_update_event(state: &mut AppState, ev: UpdateEvent) {
    match ev {
        UpdateEvent::Progress(progress) => {
            state.update_progress = progress;
        }
        UpdateEvent::Check(Ok(Some(info))) => {
            state.update = UpdatePhase::Available(info);
            state.update_progress = DownloadProgress::default();
            state.show_update = true;
        }
        UpdateEvent::Check(Ok(None)) => {
            state.update = UpdatePhase::UpToDate;
            state.notice = Some(format!("当前已是最新版本 v{}", update::CURRENT_VERSION));
        }
        UpdateEvent::Check(Err(message)) => {
            state.update = UpdatePhase::Idle;
            state.notice = Some(format!("检查更新失败：{message}"));
        }
        UpdateEvent::Phase(phase) => {
            let terminal = matches!(
                phase,
                UpdatePhase::Installed(_) | UpdatePhase::Failed { .. }
            );
            state.update = phase;
            if terminal {
                state.show_update = true;
            }
        }
    }
}

/// 后台检查更新：不阻塞界面线程。
pub fn check_update_async(state: &mut AppState) {
    if state.update_rx.is_some()
        || matches!(
            state.update,
            UpdatePhase::Checking | UpdatePhase::Downloading(_) | UpdatePhase::Installing(_)
        )
    {
        return;
    }
    state.update = UpdatePhase::Checking;
    let (tx, rx) = channel();
    state.update_rx = Some(rx);
    std::thread::spawn(move || {
        let result = update::check_update(update::CURRENT_VERSION).map_err(|e| e.to_string());
        let _ = tx.send(UpdateEvent::Check(result));
    });
}

/// 后台下载并安装更新：deb 走系统授权（pkexec）安装，AppImage 直接替换当前文件。
pub fn install_update_async(state: &mut AppState) {
    let info = match &state.update {
        UpdatePhase::Available(info) => info.clone(),
        UpdatePhase::Failed { info, .. } => info.clone(),
        _ => return,
    };
    if matches!(
        state.update,
        UpdatePhase::Downloading(_) | UpdatePhase::Installing(_)
    ) || state.update_rx.is_some()
    {
        return;
    }
    state.update = UpdatePhase::Downloading(info.clone());
    state.update_progress = DownloadProgress::default();
    state.show_update = true;
    let (tx, rx) = channel();
    state.update_rx = Some(rx);
    std::thread::spawn(move || {
        let dir = paths::data_dir().join("updates");
        let mut on_progress = |downloaded: u64, total: Option<u64>| {
            let _ = tx.send(UpdateEvent::Progress(DownloadProgress {
                downloaded,
                total,
            }));
        };
        let package = match update::download_package_with_progress(&info, &dir, &mut on_progress) {
            Ok(path) => path,
            Err(e) => {
                let _ = tx.send(UpdateEvent::Phase(UpdatePhase::Failed {
                    info,
                    message: format!("下载更新失败：{e}"),
                }));
                return;
            }
        };
        let _ = tx.send(UpdateEvent::Phase(UpdatePhase::Installing(info.clone())));
        match update::install_package(&info, &package) {
            Ok(()) => {
                let _ = tx.send(UpdateEvent::Phase(UpdatePhase::Installed(info)));
            }
            Err(e) => {
                let _ = tx.send(UpdateEvent::Phase(UpdatePhase::Failed {
                    info,
                    message: format!("安装更新失败：{e}"),
                }));
            }
        }
    });
}

/// 重启应用使新安装的版本生效（AppImage 重新启动当前文件，deb 优先启动系统安装路径）。
pub fn restart_app() {
    if let Ok(mut rt) = runtime().lock() {
        rt.stop_blocking();
    }
    let installed = PathBuf::from("/usr/bin/frp-gui-linux");
    let exe = if let Some(appimage) = update::running_as_appimage() {
        appimage
    } else if installed.is_file() {
        installed
    } else {
        std::env::current_exe().unwrap_or(installed)
    };
    let _ = std::process::Command::new(exe).spawn();
    std::process::exit(0);
}

/// 提示条到点自动消失；提示内容变化时重新计时。
fn tick_notice(state: &mut AppState, tx: &mut Tx) -> bool {
    // 演示状态是给截图用的固定内容，不自动清提示。
    if state.demo {
        return false;
    }
    let Some(text) = state.notice.clone() else {
        state.notice_timer = None;
        return false;
    };
    let now = tx.clock();
    let due = match &state.notice_timer {
        Some((shown, due)) if *shown == text => *due,
        _ => {
            let due = now + NOTICE_SECS;
            state.notice_timer = Some((text, due));
            tx.wake_at(due);
            return false;
        }
    };
    if now < due {
        return false;
    }
    state.notice = None;
    state.notice_timer = None;
    true
}

/// 从运行时刷新界面状态；返回是否有变化。
pub fn sync_state(state: &mut AppState) -> bool {
    // 演示状态是给截图用的固定内容，不接受运行时覆盖。
    if state.demo {
        return false;
    }
    let mut rt = match runtime().lock() {
        Ok(g) => g,
        Err(_) => return false,
    };
    let mut changed = false;

    // 新一轮 frpc 会话开始（含托盘等其它入口启动）→「本次日志」从空白开始
    if rt.log_rx.is_some() && state.logs_session != rt.session_seq {
        state.logs.clear();
        state.logs_session = rt.session_seq;
        changed = true;
    }

    // 指标跟随 frpc 会话；停止后清空。
    if state.metrics_session != rt.session_seq {
        state.metrics_session = rt.session_seq;
        state.metrics = None;
        state.metrics_error = None;
        changed = true;
    }
    if rt.active_server.is_none() && (state.metrics.is_some() || state.metrics_error.is_some()) {
        state.metrics = None;
        state.metrics_error = None;
        changed = true;
    }

    // 日志增量
    if let Some(rx) = &rt.log_rx {
        let mut batch = Vec::new();
        while let Ok(line) = rx.try_recv() {
            batch.push(line);
        }
        if !batch.is_empty() {
            state.logs.extend(batch);
            let overflow = state.logs.len().saturating_sub(5000);
            if overflow > 0 {
                state.logs.drain(0..overflow);
            }
            changed = true;
        }
    }

    // 服务器列表与连接状态
    let ids: Vec<String> = rt.app.servers.iter().map(|s| s.id.clone()).collect();
    if state.servers.len() != ids.len() {
        state.servers = rt
            .app
            .servers
            .iter()
            .map(|instance| ServerView {
                instance: instance.clone(),
                conn: ConnState::Stopped,
                statuses: Vec::new(),
            })
            .collect();
        changed = true;
    }
    for view in state.servers.iter_mut() {
        if let Some(src) = rt.app.servers.iter().find(|s| s.id == view.instance.id) {
            if view.instance != *src {
                view.instance = src.clone();
                changed = true;
            }
        }
    }

    // 处理后台任务回传的结果（admin 状态轮询等），网络 I/O 不在界面线程做。
    let mut events = Vec::new();
    while let Ok(event) = rt.bg_rx.try_recv() {
        events.push(event);
    }
    for event in events {
        match event {
            BgEvent::Status {
                server_id,
                session,
                result,
            } => {
                // 旧会话 / 已停止的迟到结果直接丢弃。
                if session != rt.session_seq
                    || rt.active_server.as_deref() != Some(server_id.as_str())
                {
                    continue;
                }
                rt.status_in_flight = false;
                match result {
                    Ok(statuses) => {
                        rt.admin_ok = true;
                        if let Some(view) = state
                            .servers
                            .iter_mut()
                            .find(|v| v.instance.id == server_id)
                        {
                            if view.statuses != statuses {
                                view.statuses = statuses;
                                changed = true;
                            }
                        }
                    }
                    Err(_) => rt.admin_ok = false,
                }
            }
            BgEvent::Stopped { server_id } => {
                if rt.stopping.as_deref() == Some(server_id.as_str()) {
                    rt.stopping = None;
                }
                if let Some(next) = rt.pending_start.take() {
                    match rt.start(&next) {
                        Ok(StartOutcome::Started) => state.notice = Some("frpc 已启动".to_string()),
                        Ok(StartOutcome::Downloading) => {
                            state.notice = Some("未找到 frpc，正在后台下载…".to_string())
                        }
                        Ok(StartOutcome::Queued) => {}
                        Err(e) => state.notice = Some(format!("启动失败：{e}")),
                    }
                }
            }
            BgEvent::BinaryReady { server_id, result } => {
                if rt.downloading.as_deref() != Some(server_id.as_str()) {
                    continue;
                }
                rt.downloading = None;
                match result {
                    Ok(_) => {
                        // 下载期间用户可能已点停止（pending_start 被清空），此时不再自动启动。
                        if let Some(next) = rt.pending_start.take() {
                            match rt.start(&next) {
                                Ok(StartOutcome::Started) => {
                                    state.notice = Some("frpc 已启动".to_string())
                                }
                                Ok(StartOutcome::Downloading) => {}
                                Ok(StartOutcome::Queued) => {}
                                Err(e) => state.notice = Some(format!("启动失败：{e}")),
                            }
                        }
                    }
                    Err(e) => {
                        rt.pending_start = None;
                        state.notice = Some(e);
                    }
                }
            }
            BgEvent::ServerProbe { result } => {
                rt.probing = false;
                if state.show_server_form {
                    state.server_probe = result;
                    changed = true;
                }
            }
            BgEvent::Metrics {
                server_id,
                session,
                result,
            } => {
                if session != rt.session_seq
                    || rt.active_server.as_deref() != Some(server_id.as_str())
                {
                    continue;
                }
                rt.metrics_in_flight = false;
                match result {
                    Ok(snapshot) => {
                        if state.metrics.as_ref() != Some(&snapshot) {
                            state.metrics = Some(snapshot);
                            changed = true;
                        }
                        if state.metrics_error.take().is_some() {
                            changed = true;
                        }
                    }
                    Err(e) => {
                        if state.metrics_error.as_deref() != Some(e.as_str()) {
                            state.metrics_error = Some(e);
                            changed = true;
                        }
                        if state.metrics.take().is_some() {
                            changed = true;
                        }
                    }
                }
            }
        }
    }

    // 崩溃自动恢复：指数退避 1s/2s/4s…上限 30s
    if rt.app.auto_reconnect {
        if let Some(id) = rt.active_server.clone() {
            let crashed = match rt.proc.as_mut().map(|p| p.state()) {
                Some(ProcessState::Crashed(code)) => Some(code),
                _ => None,
            };
            match crashed {
                Some(code) => {
                    let now = Instant::now();
                    match rt.restart_at {
                        None => {
                            rt.restart_at =
                                Some(now + Duration::from_secs(rt.backoff_secs.max(1) as u64));
                        }
                        Some(at) if now >= at => {
                            rt.restart_at = None;
                            let delay = rt.backoff_secs;
                            rt.backoff_secs = (rt.backoff_secs.saturating_mul(2)).min(30);
                            match rt.start(&id) {
                                Ok(StartOutcome::Started) => {
                                    state.notice = Some(format!(
                                        "frpc 异常退出（{code}），已在 {delay}s 后自动重启"
                                    ));
                                }
                                Ok(StartOutcome::Downloading) => {
                                    state.notice = Some("未找到 frpc，正在后台下载…".to_string());
                                }
                                Ok(StartOutcome::Queued) => {}
                                Err(e) => state.notice = Some(format!("重启失败：{e}")),
                            }
                        }
                        Some(_) => {}
                    }
                }
                None => {
                    rt.restart_at = None;
                    rt.backoff_secs = 1;
                }
            }
        }
    }

    // 进程状态 → 连接状态。进程活着不等于连上服务器：
    // admin 接口能应答才算真正建立连接，否则是「连接中」。
    let proc_state = rt.proc.as_mut().map(|p| p.state());
    let active = rt.active_server.clone();
    let admin_ok = rt.admin_ok;
    let reconnecting = rt.restart_at.is_some();
    for view in state.servers.iter_mut() {
        let is_active = active.as_deref() == Some(view.instance.id.as_str());
        let next = match (is_active, &proc_state) {
            (true, Some(ProcessState::Running)) => {
                if admin_ok {
                    ConnState::Connected
                } else {
                    ConnState::Starting
                }
            }
            (true, Some(ProcessState::Crashed(code))) => {
                if reconnecting {
                    ConnState::Reconnecting
                } else {
                    ConnState::Failed(format!("进程退出 {code}"))
                }
            }
            (true, Some(ProcessState::Stopped)) => ConnState::Stopped,
            (true, None) => ConnState::Stopped,
            (false, _) => ConnState::Stopped,
        };
        if view.conn != next {
            view.conn = next;
            changed = true;
        }
    }

    // 定时拉取代理状态：请求放到后台线程，界面线程只负责收结果。
    // 还没连上时用短间隔（200ms），连上后回到 1.5s——连接状态能尽快变准，
    // 又不会一直高频打 admin 接口。
    let interval = if rt.admin_ok {
        Duration::from_millis(1500)
    } else {
        Duration::from_millis(200)
    };
    if rt.last_poll.elapsed() >= interval {
        rt.last_poll = Instant::now();
        if !rt.status_in_flight {
            if let (Some(admin), Some(id)) = (rt.admin.clone(), rt.active_server.clone()) {
                rt.status_in_flight = true;
                let session = rt.session_seq;
                let tx = rt.bg_tx.clone();
                std::thread::spawn(move || {
                    let result = admin.status().map_err(|e| e.to_string());
                    let _ = tx.send(BgEvent::Status {
                        server_id: id,
                        session,
                        result,
                    });
                });
            }
        }
    }

    // 定时采集 metricsServer 指标（2s 一次，后台线程请求）。
    if let Some(id) = rt.active_server.clone() {
        if rt.last_metrics_poll.elapsed() >= Duration::from_secs(2) {
            rt.last_metrics_poll = Instant::now();
            if !rt.metrics_in_flight {
                let port = rt
                    .app
                    .servers
                    .iter()
                    .find(|s| s.id == id)
                    .map(|s| s.metrics_port)
                    .unwrap_or(0);
                if port != 0 {
                    rt.metrics_in_flight = true;
                    let session = rt.session_seq;
                    let tx = rt.bg_tx.clone();
                    std::thread::spawn(move || {
                        let result = metrics::fetch(port, Duration::from_secs(2))
                            .map_err(|e| format!("{e:#}"));
                        let _ = tx.send(BgEvent::Metrics {
                            server_id: id,
                            session,
                            result,
                        });
                    });
                }
            }
        }
    }

    // 开机自启状态（读一次文件系统即可）
    let autostart = autostart_enabled();
    if state.autostart != autostart {
        state.autostart = autostart;
        changed = true;
    }

    // 自动重连开关（可能在偏好设置里被修改）
    if state.auto_reconnect != rt.app.auto_reconnect {
        state.auto_reconnect = rt.app.auto_reconnect;
        changed = true;
    }

    // 托盘行为开关（可能在偏好设置里被修改）
    if state.minimize_to_tray != rt.app.minimize_to_tray {
        state.minimize_to_tray = rt.app.minimize_to_tray;
        changed = true;
    }
    if state.close_to_tray != rt.app.close_to_tray {
        state.close_to_tray = rt.app.close_to_tray;
        changed = true;
    }

    // 托盘图标跟随运行状态。放在运行时锁之外调用，
    // 免得 DBus 往返卡住锁、把界面线程一起拖住。
    let running = state.servers.iter().any(|v| v.conn.is_running());
    drop(rt);
    crate::tray::refresh(running);

    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 自动避让已配置的_admin_端口() {
        let taken = vec![7400, 7401, 7402];
        let port = pick_admin_port(7400, &taken);
        assert!(!taken.contains(&port));
        assert!(port >= 7403);
    }
}
