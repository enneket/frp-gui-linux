//! 系统托盘：状态图标 + 菜单（显示窗口 / 启动 / 停止 / 退出）。

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Mutex, OnceLock};

use rune::tray::{Tray, TrayEvent, TrayIcon, TrayItem, TraySpec};
use rune::AppHandle;

use crate::state::{runtime, AppState};

static TRAY: OnceLock<Mutex<Option<Tray>>> = OnceLock::new();

/// 上一次刷新的运行状态：0 = 未知，1 = 运行中，2 = 已停止。
static LAST_STATE: AtomicU8 = AtomicU8::new(0);

fn tray_slot() -> &'static Mutex<Option<Tray>> {
    TRAY.get_or_init(|| Mutex::new(None))
}

/// 生成 32×32 的托盘图标：运行中为绿色，停用为灰色。
fn tray_icon(running: bool) -> TrayIcon {
    const S: u32 = 32;
    let mut pixels = vec![0u8; (S * S * 4) as usize];
    let (r, g, b) = if running {
        (74u8, 222u8, 128u8)
    } else {
        (140u8, 140u8, 150u8)
    };
    let c = (S as f32 - 1.0) / 2.0;
    let radius = 13.0f32;
    for y in 0..S {
        for x in 0..S {
            let dx = x as f32 - c;
            let dy = y as f32 - c;
            let d = (dx * dx + dy * dy).sqrt();
            // 简单抗锯齿
            let alpha = ((radius - d).clamp(0.0, 1.0) * 255.0) as u8;
            let i = ((y * S + x) * 4) as usize;
            pixels[i] = r;
            pixels[i + 1] = g;
            pixels[i + 2] = b;
            pixels[i + 3] = alpha;
        }
    }
    TrayIcon::rgba(S, S, pixels)
}

/// 托盘菜单项。
fn tray_menu(running: bool) -> Vec<TrayItem> {
    let mut items = Vec::new();
    if running {
        items.push(TrayItem::action("stop", "停止 frpc"));
    } else {
        items.push(TrayItem::action("start", "启动 frpc"));
    }
    items.push(TrayItem::Separator);
    items.push(TrayItem::action("open", "显示窗口"));
    items.push(TrayItem::action("quit", "退出"));
    items
}

/// 创建托盘。桌面环境不支持 StatusNotifierItem 时会返回错误，调用方需降级处理。
pub fn init(handle: AppHandle<AppState>) {
    let spec = TraySpec::new("dev.frp.gui", "frp 客户端", tray_icon(false))
        .tooltip("frp 客户端 — 未运行")
        .menu(tray_menu(false));

    let cb_handle = handle.clone();
    match Tray::new(spec, move |event| match event {
        TrayEvent::Activate { token } => match token {
            // Wayland 托盘宿主会带上 XDG 激活令牌，带着它才能拿到焦点。
            Some(token) => cb_handle.activate(token),
            None => cb_handle.open(),
        },
        TrayEvent::Menu(id) => match id.as_str() {
            "open" => cb_handle.open(),
            "quit" => cb_handle.quit(),
            "start" => {
                cb_handle.update(|s: &mut AppState, _| {
                    let Some(id) = s.current().map(|v| v.instance.id.clone()) else {
                        s.notice = Some("请先添加服务器".to_string());
                        return;
                    };
                    let mut rt = runtime().lock().expect("runtime lock");
                    match rt.start(&id) {
                        Ok(()) => s.notice = Some("frpc 已启动".to_string()),
                        Err(e) => s.notice = Some(format!("启动失败：{e}")),
                    }
                });
            }
            "stop" => {
                cb_handle.update(|s: &mut AppState, _| {
                    let mut rt = runtime().lock().expect("runtime lock");
                    rt.stop();
                    s.notice = Some("已停止 frpc".to_string());
                });
            }
            _ => {}
        },
        // TrayEvent 是 non_exhaustive，未来新增变体时忽略即可。
        _ => {}
    }) {
        Ok(tray) => {
            if let Ok(mut slot) = tray_slot().lock() {
                *slot = Some(tray);
            }
        }
        Err(e) => {
            eprintln!("系统托盘不可用（{e}）；关闭窗口将直接退出应用。");
        }
    }
}

/// 按当前状态刷新托盘图标与菜单。状态没变时直接返回，避免每帧重建 DBus 菜单。
pub fn refresh(running: bool) {
    let tag: u8 = if running { 1 } else { 2 };
    if LAST_STATE.swap(tag, Ordering::Relaxed) == tag {
        return;
    }
    let Ok(slot) = tray_slot().lock() else { return };
    let Some(tray) = slot.as_ref() else { return };
    let _ = tray.set_icon(tray_icon(running));
    tray.set_tooltip(if running {
        "frp 客户端 — 运行中"
    } else {
        "frp 客户端 — 未运行"
    });
    tray.set_menu(tray_menu(running));
}
