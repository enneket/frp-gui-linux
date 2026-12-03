//! frp 客户端图形界面入口。

mod state;
mod tray;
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

    let mut spec = AppSpec::new(
        "frp 客户端",
        (1120.0, 700.0),
        app_state,
        |s, cx| views::view(s, cx),
    );

    // 每帧把运行时（进程状态、日志、隧道状态）同步进界面状态。
    spec.poll = Some(|s, _dt, _tx| state::sync_state(s));

    // 无头截图用的场景：--scene demo 可以渲染出有内容的界面。
    spec.scenes = &[
        ("demo", state::demo_scene),
        ("demo-tunnels", state::demo_tunnels_scene),
        ("demo-logs", state::demo_logs_scene),
    ];

    // keep_running：窗口关掉后进程留在托盘里，随时可以再打开。
    let app = rune::App::new(spec).keep_running();

    if !is_tooling_run() {
        let handle = app.handle();
        // 托盘在 Linux 上有自己的线程，单独起一个线程初始化，
        // 免得 DBus 握手卡住首帧。
        std::thread::Builder::new()
            .name("frp-gui-tray".into())
            .spawn(move || tray::init(handle))
            .ok();
    }

    app.run();
}
