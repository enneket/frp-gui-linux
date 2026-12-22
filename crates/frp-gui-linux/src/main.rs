//! frp 客户端图形界面入口。

mod ansi;
mod state;
mod tray;
mod validation;
mod views;

use rune::AppSpec;
use state::AppState;

/// 初始状态。`AppSpec::init` 要求一个 `fn() -> S`。
fn app_state() -> AppState {
    AppState::default()
}

/// 无头工具模式（截图 / 元素树 / 脚本）下不建托盘，避免污染桌面会话。
fn is_tooling_run() -> bool {
    std::env::args().any(|a| {
        matches!(
            a.as_str(),
            "--snap" | "--tree" | "--script" | "--html" | "--video" | "--trace"
        )
    })
}

fn main() {
    // 日志走 stderr；用 RUST_LOG 覆盖级别（默认 info）。
    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .with_writer(std::io::stderr)
        .try_init();

    // 窗口/任务的桌面应用 id 对齐 .desktop 文件名，否则 GNOME 无法匹配图标和名称，会显示「未知」。
    rune::set_app_id("frp-gui-linux");

    let mut spec = AppSpec::new(views::APP_TITLE, (1120.0, 700.0), app_state, views::view);
    // 显式把 CJK 字体放进 sans/mono 字体栈：TextSystem 构建时异步回退尚未开启，
    // 这些名字会被同步载入，避免实时窗口首帧中文落到 .notdef 方块（无此字体的系统自动退回默认行为）。
    spec.families = (
        "Inter, Noto Sans CJK SC",
        "ui-monospace, Noto Sans Mono CJK SC",
    );

    // 每帧把运行时（进程状态、日志、隧道状态）同步进界面状态。
    spec.poll = Some(|s, _dt, tx| state::poll_state(s, tx));

    // 无头截图用的场景：--scene demo 可以渲染出有内容的界面。
    spec.scenes = &[
        ("demo", state::demo_scene),
        ("demo-tunnels", state::demo_tunnels_scene),
        ("demo-logs", state::demo_logs_scene),
    ];

    // keep_running：窗口关掉后进程留在托盘里，随时可以再打开。
    // titlebar：GNOME Wayland 下由应用自绘标题栏，标题文字走 Rune 字体栈，避免
    // winit 的 sctk-adwaita 用单个无中文标题字体渲染出方块；其他桌面仍保留原生标题栏。
    let app = rune::App::new(spec)
        .titlebar(rune::Titlebar::new(views::TITLEBAR_HEIGHT))
        .keep_running()
        .on_close_request(|_, tx| state::on_close_request(tx))
        .on_visibility(|_, visible, _tx| state::on_window_visibility(visible));

    let handle = app.handle();
    state::set_app_handle(handle.clone());
    if !is_tooling_run() {
        // 托盘在 Linux 上有自己的线程，单独起一个线程初始化，
        // 免得 DBus 握手卡住首帧。
        std::thread::Builder::new()
            .name("frp-gui-linux-tray".into())
            .spawn(move || tray::init(handle))
            .ok();
    }

    app.run();
}
