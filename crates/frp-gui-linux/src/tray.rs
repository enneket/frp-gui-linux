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

/// 生成 32×32 的托盘图标：与 assets/icon.svg 同形的圆角深色底 + 潜望镜；
/// 运行中镜筒为绿色、镜心亮白，未运行为灰色。
fn tray_icon(running: bool) -> TrayIcon {
    const S: u32 = 32;
    const SUB: u32 = 8;
    const DESIGN: f32 = 512.0;
    let fg = if running {
        [74.0, 222.0, 128.0]
    } else {
        [140.0, 140.0, 150.0]
    };
    let dot = if running {
        [230.0, 255.0, 244.0]
    } else {
        [206.0, 208.0, 216.0]
    };
    let bg = [24.0, 26.0, 31.0];
    let mut pixels = vec![0u8; (S * S * 4) as usize];
    let step = DESIGN / (S * SUB) as f32;
    for y in 0..S {
        for x in 0..S {
            let mut bg_hits = 0u32;
            let mut fg_hits = 0u32;
            let mut dot_hits = 0u32;
            for sy in 0..SUB {
                for sx in 0..SUB {
                    let px = (x * SUB + sx) as f32 * step;
                    let py = (y * SUB + sy) as f32 * step;
                    if !in_rounded_rect(px, py, 0.0, 0.0, DESIGN, DESIGN, 116.0) {
                        continue;
                    }
                    match glyph_at(px, py) {
                        2 => dot_hits += 1,
                        1 => fg_hits += 1,
                        _ => bg_hits += 1,
                    }
                }
            }
            let covered = (bg_hits + fg_hits + dot_hits) as f32;
            if covered == 0.0 {
                continue;
            }
            let total = (SUB * SUB) as f32;
            let i = ((y * S + x) * 4) as usize;
            for c in 0..3 {
                let v = (bg[c] * bg_hits as f32
                    + fg[c] * fg_hits as f32
                    + dot[c] * dot_hits as f32)
                    / covered;
                pixels[i + c] = v.round() as u8;
            }
            pixels[i + 3] = (covered / total * 255.0).round() as u8;
        }
    }
    TrayIcon::rgba(S, S, pixels)
}

/// 设计坐标系（512×512）下的圆角矩形内判定。
fn in_rounded_rect(px: f32, py: f32, x0: f32, y0: f32, x1: f32, y1: f32, r: f32) -> bool {
    if px < x0 || px > x1 || py < y0 || py > y1 {
        return false;
    }
    let dx = if px < x0 + r {
        x0 + r - px
    } else if px > x1 - r {
        px - (x1 - r)
    } else {
        0.0
    };
    let dy = if py < y0 + r {
        y0 + r - py
    } else if py > y1 - r {
        py - (y1 - r)
    } else {
        0.0
    };
    dx * dx + dy * dy <= r * r
}

/// 潜望镜镜片常量（512 设计坐标，与 assets/icon.svg、scripts/gen-icons.py 一致）。
const LENS_X: f32 = 372.0;
const LENS_Y: f32 = 146.0;
const LENS_OUTER_R: f32 = 60.0;
const LENS_INNER_R: f32 = 40.0;
const LENS_DOT_R: f32 = 22.0;

/// 点到线段距离不超过半径，即圆头胶囊内判定。
fn in_capsule(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32, r: f32) -> bool {
    let (dx, dy) = (bx - ax, by - ay);
    let len2 = dx * dx + dy * dy;
    let t = if len2 > 0.0 {
        (((px - ax) * dx + (py - ay) * dy) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let (ex, ey) = (px - (ax + dx * t), py - (ay + dy * t));
    ex * ex + ey * ey <= r * r
}

/// 潜望镜主体：竖管 + 顶部横臂（与 scripts/gen-icons.py 的几何一致）。
fn in_periscope_body(px: f32, py: f32) -> bool {
    in_capsule(px, py, 226.0, 146.0, 226.0, 408.0, 33.0)
        || in_capsule(px, py, 226.0, 146.0, 330.0, 146.0, 33.0)
}

/// 像素归类：0 = 底色，1 = 主体，2 = 镜心光点。
/// 镜片外环覆盖横臂末端，环内暗底镂空。
fn glyph_at(px: f32, py: f32) -> u8 {
    let (dx, dy) = (px - LENS_X, py - LENS_Y);
    let d2 = dx * dx + dy * dy;
    if d2 <= LENS_DOT_R * LENS_DOT_R {
        2
    } else if d2 <= LENS_OUTER_R * LENS_OUTER_R && d2 >= LENS_INNER_R * LENS_INNER_R {
        1
    } else if d2 > LENS_INNER_R * LENS_INNER_R && in_periscope_body(px, py) {
        1
    } else {
        0
    }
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
    let spec = TraySpec::new("dev.frp.gui.linux", "frp 客户端", tray_icon(false))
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
                        Ok(crate::state::StartOutcome::Started) => {
                            s.notice = Some("frpc 已启动".to_string())
                        }
                        Ok(crate::state::StartOutcome::Downloading) => {
                            s.notice = Some("未找到 frpc，正在后台下载…".to_string())
                        }
                        Ok(crate::state::StartOutcome::Queued) => {
                            s.notice = Some("正在启动 frpc…".to_string())
                        }
                        Err(e) => s.notice = Some(format!("启动失败：{e}")),
                    }
                });
            }
            "stop" => {
                cb_handle.update(|s: &mut AppState, _| {
                    let mut rt = runtime().lock().expect("runtime lock");
                    rt.stop_and_clear();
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
