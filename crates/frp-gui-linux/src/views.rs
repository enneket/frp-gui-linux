//! 界面渲染。
//!
//! 视觉基调参考 Apple HIG：系统字体层级（大标题负字距、正文舒适行高）、分组卡片 +
//! 发丝线分隔、语义化状态色、轻量动效（弹簧收敛、按压缩放），并跟随系统深浅色。

use rune::tok;
use rune::{
    col, el, icon, rich, row, text, text_input, Align, ChromeInsets, Color, Cx, El, Icon,
    ScrollSpec, Span, TextStyle,
};

use frpc_ctl::model::ProxyType;

use crate::state::{
    check_update_async, install_update_async, restart_app, AppState, ConnState, DownloadProgress,
    LogView, PendingDelete, Tab, UpdatePhase,
};

// ---------- 图标（20pt 网格，线宽 1.5，随元素颜色着色） ----------

static ICON_OVERVIEW: Icon = Icon {
    name: "overview",
    view: 20.0,
    body: r#"<path d="M3.5 3.5h5v5h-5zM11.5 3.5h5v5h-5zM3.5 11.5h5v5h-5zM11.5 11.5h5v5h-5z" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>"#,
};
static ICON_SERVER: Icon = Icon {
    name: "server",
    view: 20.0,
    body: r#"<path d="M3.5 4h13v4.5h-13zM3.5 11.5h13V16h-13zM6 6.25h1.5M6 13.75h1.5" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>"#,
};
static ICON_TUNNEL: Icon = Icon {
    name: "tunnel",
    view: 20.0,
    body: r#"<path d="M3.5 7.5h12M12 4l3.5 3.5L12 11M16.5 12.5h-12M8 9l-3.5 3.5L8 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>"#,
};
/// 应用标志：潜望镜（与 assets/icon.svg 同形，20 网格单色版）。
static ICON_BRAND: Icon = Icon {
    name: "brand",
    view: 20.0,
    body: r#"<path d="M6.6 16.1V5.3h2.9" fill="none" stroke="currentColor" stroke-width="2.6" stroke-linecap="round" stroke-linejoin="round"/><circle cx="12.3" cy="5.3" r="2.1" fill="none" stroke="currentColor" stroke-width="1.3"/><circle cx="12.3" cy="5.3" r="0.8" fill="currentColor"/>"#,
};
static ICON_LOGS: Icon = Icon {
    name: "logs",
    view: 20.0,
    body: r#"<path d="M4 5.5h12M4 10h12M4 14.5h8" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/>"#,
};
static ICON_PLUS: Icon = Icon {
    name: "plus",
    view: 20.0,
    body: r#"<path d="M10 4v12M4 10h12" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round"/>"#,
};
static ICON_PLAY: Icon = Icon {
    name: "play",
    view: 20.0,
    body: r#"<path d="M6.5 4.5l9 5.5-9 5.5z" fill="currentColor" stroke="currentColor" stroke-width="1.2" stroke-linejoin="round"/>"#,
};
static ICON_STOP: Icon = Icon {
    name: "stop",
    view: 20.0,
    body: r#"<path d="M6 6h8v8H6z" fill="currentColor" stroke="currentColor" stroke-width="1.2" stroke-linejoin="round"/>"#,
};
static ICON_TRASH: Icon = Icon {
    name: "trash",
    view: 20.0,
    body: r#"<path d="M4 6h12M8 4.5h4M5.5 6l.6 9.5h7.8L14.5 6M8.5 8.75v4.5M11.5 8.75v4.5" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>"#,
};
static ICON_ARROW: Icon = Icon {
    name: "arrow",
    view: 20.0,
    body: r#"<path d="M3.5 10h12M11.5 5.5L16 10l-4.5 4.5" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>"#,
};
static ICON_CHEVRON: Icon = Icon {
    name: "chevron",
    view: 20.0,
    body: r#"<path d="M7.5 5l5 5-5 5" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"/>"#,
};
// ---------- 字体 ----------

/// 应用标题（窗口标题与自绘标题栏共用）。
pub const APP_TITLE: &str = "frp 客户端";
/// 自绘标题栏高度，和原生标题栏观感一致。
pub const TITLEBAR_HEIGHT: f32 = 40.0;

const DISPLAY: TextStyle = TextStyle::new(24.0, 650.0).lh(30.0).tracking(-0.4);
const TITLE: TextStyle = TextStyle::new(16.0, 600.0).lh(22.0).tracking(-0.1);
const BODY: TextStyle = TextStyle::new(13.0, 400.0).lh(20.0);
const BODY_MED: TextStyle = TextStyle::new(13.0, 500.0).lh(20.0);
const INPUT_FONT: TextStyle = TextStyle::new(13.0, 400.0).lh(20.0);
const CAPTION: TextStyle = TextStyle::new(12.0, 400.0).lh(17.0);
const CAPTION_MED: TextStyle = TextStyle::new(12.0, 500.0).lh(17.0);
const SECTION: TextStyle = TextStyle::new(12.0, 600.0).lh(16.0).tracking(0.2);
const NUMBER: TextStyle = TextStyle::new(22.0, 600.0)
    .lh(26.0)
    .tracking(-0.2)
    .features("'tnum' 1");
const TYPE_CHIP: TextStyle = TextStyle::new(10.0, 600.0).lh(12.0).tracking(0.4);
const MONO: TextStyle = TextStyle::new(11.5, 400.0).mono().lh(18.0);

/// 一帧内的配色与度量。
#[derive(Clone, Copy)]
struct Paint {
    t: tok::Theme,
    /// 是否深色外观，终端色映射用。
    dark: bool,
    accent: Color,
    success: Color,
    warning: Color,
    danger: Color,
    /// 1 物理像素对应的逻辑宽度，用于发丝线。
    hair: f32,
}

impl Paint {
    fn new(dark: bool, hair: f32) -> Self {
        Self {
            t: tok::theme(dark),
            dark,
            accent: tok::accent(4, dark),
            success: tok::accent(4, dark),
            warning: tok::accent(3, dark),
            danger: tok::accent(2, dark),
            hair,
        }
    }
}

// ---------- 通用构件 ----------

/// 分组卡片：卡片底色 + 连续圆角 + 发丝边 + 双层柔和投影。
fn card(p: Paint) -> El {
    col()
        .w_full()
        .fill(p.t.card)
        .radius(14.0)
        .border(p.hair, p.t.card_border)
        .shadow(1.0, 2.0, p.t.shadow)
        .shadow(10.0, 28.0, p.t.shadow_soft)
}

/// 卡片内的发丝分隔线。
fn separator(p: Paint) -> El {
    el().h(p.hair)
        .ml(14.0)
        .mr(14.0)
        .fill(p.t.separator)
        .a11y_hidden()
}

fn section_label(p: Paint, label: &str) -> El {
    text(label.to_string())
        .font(SECTION)
        .color(p.t.text_secondary)
        .ml(4.0)
}

/// 状态圆点，带一点同色柔光。
fn dot(_p: Paint, color: Color, size: f32) -> El {
    el().size(size, size)
        .radius(size / 2.0)
        .fill(color)
        .shadow(0.0, 5.0, color.alpha(0.45))
        .a11y_hidden()
}

/// 胶囊状态标签（半透明同色底 + 同色文字）。
fn pill(p: Paint, label: &str, color: Color) -> El {
    row()
        .h(22.0)
        .px(8.0)
        .gap(5.0)
        .center()
        .radius(11.0)
        .fill(color.alpha(0.14))
        .child(dot(p, color, 6.0))
        .child(text(label.to_string()).font(CAPTION_MED).color(color))
}

#[derive(Clone, Copy)]
enum Tone {
    Primary,
    Secondary,
    Ghost,
    Danger,
}

/// 统一样式的按钮：按下即缩放反馈、悬停/按压叠色、弹簧收敛。
fn button(
    p: Paint,
    tone: Tone,
    h: f32,
    key: impl Into<String>,
    label: impl Into<String>,
    ic: Option<&'static Icon>,
    on_press: impl Fn(&mut AppState) + 'static,
) -> El {
    let label: String = label.into();
    let compact = h < 30.0;
    let (px, font, icon_size) = if compact {
        (9.0, CAPTION_MED, 13.0)
    } else {
        (13.0, BODY_MED, 14.0)
    };
    let (fill, hover, press, ink, bordered) = match tone {
        Tone::Primary => (
            p.accent,
            Color::WHITE.alpha(0.12),
            Color::BLACK.alpha(0.16),
            Color::WHITE,
            false,
        ),
        Tone::Secondary => (p.t.control_track, p.t.hover, p.t.press, p.t.text, true),
        Tone::Ghost => (
            Color::TRANSPARENT,
            p.t.hover,
            p.t.press,
            p.t.text_secondary,
            false,
        ),
        Tone::Danger => (
            p.t.control_track,
            p.danger.alpha(0.10),
            p.danger.alpha(0.18),
            p.danger,
            true,
        ),
    };
    let mut r = row()
        .key(key)
        .role("button")
        .label(label.clone())
        .focusable(true)
        .h(h)
        .px(px)
        .center()
        .gap(6.0)
        .radius(8.0)
        .fill(fill)
        .hover(hover)
        .press(press)
        .press_scale(0.97)
        .motion(tok::motion::SNAPPY)
        .on_press(on_press);
    if bordered {
        r = r.border(p.hair, p.t.card_border);
    }
    if let Some(i) = ic {
        r = r.child(icon(i, icon_size).color(ink));
    }
    r.child(text(label).font(font).color(ink).a11y_hidden())
}

fn toggle_switch(p: Paint, on: bool) -> El {
    let (w, h, k) = (38.0, 22.0, 18.0);
    let inset = (h - k) / 2.0;
    el().size(w, h)
        .radius(h / 2.0)
        .fill(if on { p.accent } else { p.t.control_off })
        .motion(tok::motion::SNAPPY)
        .child(
            el().size(k, k)
                .absolute(if on { w - k - inset } else { inset }, inset)
                .radius(k / 2.0)
                .fill(p.t.knob)
                .shadow(1.0, 3.0, p.t.knob_shadow)
                .shadow(0.0, 0.5, p.t.edge)
                .motion(tok::motion::SNAPPY),
        )
}

/// 表单里的开关行：整行可点，右侧是开关视觉。
fn form_switch(
    p: Paint,
    key: &str,
    title: &str,
    description: &str,
    on: bool,
    on_press: impl Fn(&mut AppState) + 'static,
) -> El {
    row()
        .key(key)
        .role("switch")
        .label(title)
        .checked(on)
        .focusable(true)
        .w_full()
        .h(44.0)
        .px(12.0)
        .gap(12.0)
        .center_y()
        .radius(10.0)
        .fill(p.t.control_track)
        .hover(p.t.hover)
        .press(p.t.press)
        .motion(tok::motion::SNAPPY)
        .on_press(on_press)
        .child(
            col()
                .grow(1.0)
                .gap(2.0)
                .child(
                    text(title.to_string())
                        .font(BODY)
                        .color(p.t.text)
                        .a11y_hidden(),
                )
                .child(
                    text(description.to_string())
                        .font(CAPTION)
                        .color(p.t.text_secondary)
                        .a11y_hidden(),
                ),
        )
        .child(toggle_switch(p, on).a11y_hidden())
}

/// 表单输入框的统一外观（单行、发丝边、焦点强调色）；校验失败时边框变红。
fn style_input(p: Paint, e: El, key: &str, label: &str, placeholder: &str, invalid: bool) -> El {
    let border = if invalid { p.danger } else { p.t.card_border };
    e.key(key)
        .label(label)
        .placeholder(placeholder, p.t.text_secondary)
        .single_line()
        .font(INPUT_FONT)
        .color(p.t.text)
        .caret_color(p.accent)
        .selection_color(p.accent.alpha(0.3))
        .fill(p.t.control_track)
        .border(p.hair, border)
        .radius(8.0)
        .w_full()
        .h(34.0)
        .pt(7.0)
        .pb(7.0)
        .pl(10.0)
        .pr(10.0)
}

/// 标签在上的表单字段：必填项在标签后加红色星号，校验失败时在下方显示红色提示。
fn field(p: Paint, label: &str, required: bool, error: Option<&str>, input: El) -> El {
    let input = if required {
        input.label(format!("{label}（必填）"))
    } else {
        input
    };
    let mut head = row().gap(2.0).center_y().child(
        text(label.to_string())
            .font(CAPTION_MED)
            .color(p.t.text_secondary)
            .ml(2.0)
            .a11y_hidden(),
    );
    if required {
        head = head.child(
            text("*".to_string())
                .font(CAPTION_MED)
                .color(p.danger)
                .a11y_hidden(),
        );
    }
    let mut c = col().gap(6.0).child(head).child(input);
    if let Some(msg) = error {
        c = c.child(
            text(msg.to_string())
                .font(CAPTION)
                .color(p.danger)
                .ml(2.0)
                .wrap(),
        );
    }
    c
}

/// 服务器连接测试的结果提示条。
fn probe_banner(p: Paint, probe: &crate::state::ServerProbe) -> Option<El> {
    use crate::state::ServerProbe;
    let (color, message) = match probe {
        ServerProbe::Idle => return None,
        ServerProbe::Running => (p.t.text_secondary, "正在测试连接与登录…".to_string()),
        ServerProbe::Ok(msg) => (p.success, msg.clone()),
        ServerProbe::Failed(msg) => (p.danger, msg.clone()),
    };
    Some(
        row()
            .key("server-probe-banner")
            .w_full()
            .padding(10.0)
            .radius(10.0)
            .gap(9.0)
            .center_y()
            .fill(color.alpha(0.12))
            .border(p.hair, color.alpha(0.28))
            .child(dot(p, color, 7.0))
            .child(
                text(message)
                    .font(CAPTION_MED)
                    .color(p.t.text)
                    .grow(1.0)
                    .wrap()
                    .a11y_hidden(),
            ),
    )
}

fn notice_banner(p: Paint, notice: &str) -> El {
    row()
        .w_full()
        .padding(11.0)
        .radius(10.0)
        .gap(9.0)
        .center_y()
        .fill(p.accent.alpha(0.12))
        .border(p.hair, p.accent.alpha(0.28))
        .child(dot(p, p.accent, 7.0))
        .child(
            text(notice.to_string())
                .font(BODY)
                .color(p.t.text)
                .grow(1.0)
                .wrap()
                .a11y_hidden(),
        )
}

fn empty_state(
    p: Paint,
    glyph: &'static Icon,
    title: &str,
    description: &str,
    action: Option<El>,
) -> El {
    let mut c = card(p)
        .items_center()
        .padding(36.0)
        .gap(10.0)
        .child(
            el().size(46.0, 46.0)
                .radius(23.0)
                .center()
                .fill(p.accent.alpha(0.12))
                .child(icon(glyph, 20.0).color(p.accent)),
        )
        .child(text(title.to_string()).font(TITLE).color(p.t.text))
        .child(
            text(description.to_string())
                .font(BODY)
                .color(p.t.text_secondary)
                .w_full()
                .wrap()
                .align(Align::Center),
        );
    if let Some(a) = action {
        c = c.child(el().h(4.0)).child(a);
    }
    c
}

fn conn_color(p: Paint, conn: &ConnState) -> Color {
    match conn {
        ConnState::Connected => p.success,
        ConnState::Starting | ConnState::Reconnecting => p.warning,
        ConnState::Failed(_) => p.danger,
        ConnState::Stopped => p.t.text_secondary,
    }
}

fn log_color(p: Paint, line: &str) -> Color {
    if line.contains("ERROR") {
        p.danger
    } else if line.contains("WARN") {
        p.warning
    } else {
        p.t.text_secondary
    }
}

/// ANSI 终端色映射到当前主题的语义色。
fn ansi_ink(p: Paint, color: crate::ansi::AnsiColor) -> Color {
    use crate::ansi::AnsiColor;
    match color {
        AnsiColor::Black => p.t.text_secondary,
        AnsiColor::Red => p.danger,
        AnsiColor::Green => p.success,
        AnsiColor::Yellow => p.warning,
        AnsiColor::Blue => p.accent,
        AnsiColor::Magenta => tok::accent(1, p.dark),
        AnsiColor::Cyan => {
            if p.dark {
                rune::oklch(0.72, 0.11, 205.0)
            } else {
                rune::oklch(0.55, 0.11, 205.0)
            }
        }
        AnsiColor::White => p.t.text,
    }
}

fn log_line(p: Paint, line: &str) -> El {
    let parsed = crate::ansi::parse(line);
    let base = log_color(p, &parsed.text);
    let spans: Vec<Span> = parsed
        .spans
        .iter()
        .map(|seg| {
            let mut span = Span::new(seg.start, seg.end);
            if let Some(c) = seg.color {
                span = span.color(ansi_ink(p, c));
            }
            if seg.bold {
                span = span.weight(600.0);
            }
            span
        })
        .collect();
    rich(parsed.text, spans)
        .w_full()
        .wrap_anywhere()
        .font(MONO)
        .color(base)
}

/// 删除前的二次确认对话框：半透明遮罩 + 居中确认面板。
fn confirm_delete_overlay(s: &AppState, p: Paint) -> Vec<El> {
    let Some(pending) = s.pending_delete.as_ref() else {
        return Vec::new();
    };
    let (title, message) = match pending {
        PendingDelete::Server { name, .. } => (
            "删除服务器？",
            format!(
                "确定要删除服务器「{name}」吗？将停止该服务器的 frpc，并删除其配置、Token 与隧道；历史日志会保留。此操作无法撤销。"
            ),
        ),
        PendingDelete::Tunnel { name, .. } => (
            "删除隧道？",
            format!("确定要删除隧道「{name}」吗？删除后立即生效，且无法撤销。"),
        ),
    };
    let panel = card(p)
        .key("confirm-delete-dialog")
        .role("alertdialog")
        .label(title)
        .description(message.clone())
        .w(400.0)
        .padding(20.0)
        .gap(14.0)
        .modal(true, |s: &mut AppState| s.cancel_pending_delete())
        .child(text(title.to_string()).font(TITLE).color(p.t.text))
        .child(
            text(message)
                .font(BODY)
                .color(p.t.text_secondary)
                .w_full()
                .wrap(),
        )
        .child(
            row()
                .w_full()
                .justify_end()
                .gap(8.0)
                .child(button(
                    p,
                    Tone::Secondary,
                    32.0,
                    "btn-cancel-delete",
                    "取消",
                    None,
                    |s: &mut AppState| s.cancel_pending_delete(),
                ))
                .child(button(
                    p,
                    Tone::Danger,
                    32.0,
                    "btn-confirm-delete",
                    "确认删除",
                    Some(&ICON_TRASH),
                    |s: &mut AppState| s.confirm_pending_delete(),
                )),
        );
    vec![
        el().key("confirm-delete-scrim")
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .fill(if p.dark {
                Color::BLACK.alpha(0.55)
            } else {
                Color::BLACK.alpha(0.32)
            })
            .a11y_hidden(),
        col()
            .key("confirm-delete-layer")
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .padding(16.0)
            .center()
            .child(panel),
    ]
}

/// 更新流程弹窗：发现新版本、下载/安装进度、失败信息或安装完成提示。
fn update_overlay(s: &AppState, p: Paint) -> Vec<El> {
    if !s.show_update {
        return Vec::new();
    }
    let current = frpc_ctl::update::CURRENT_VERSION;
    let (title, message, notes, progress, actions): (
        String,
        String,
        Option<String>,
        Option<DownloadProgress>,
        Vec<El>,
    ) = match &s.update {
        UpdatePhase::Available(info) => (
            format!("发现新版本 v{}", info.version),
            format!("当前版本 v{current}，新版本 v{} 已发布。", info.version),
            Some(if info.notes.trim().is_empty() {
                "该版本未提供更新说明。".to_string()
            } else {
                info.notes.trim().to_string()
            }),
            None,
            vec![
                button(
                    p,
                    Tone::Secondary,
                    32.0,
                    "btn-update-later",
                    "稍后",
                    None,
                    |s: &mut AppState| s.show_update = false,
                ),
                button(
                    p,
                    Tone::Primary,
                    32.0,
                    "btn-update-install",
                    "立即更新",
                    None,
                    install_update_async,
                ),
            ],
        ),
        UpdatePhase::Downloading(info) => (
            format!("正在下载 v{}", info.version),
            "正在下载更新安装包，请稍候…".to_string(),
            None,
            Some(s.update_progress),
            vec![button(
                p,
                Tone::Secondary,
                32.0,
                "btn-update-hide",
                "隐藏",
                None,
                |s: &mut AppState| s.show_update = false,
            )],
        ),
        UpdatePhase::Installing(info) => (
            format!("正在安装 v{}", info.version),
            match info.kind {
                frpc_ctl::update::PackageKind::Deb => {
                    "请在系统弹出的授权窗口中确认管理员权限，安装完成后重启应用生效。".to_string()
                }
                frpc_ctl::update::PackageKind::AppImage => {
                    "正在替换当前 AppImage 文件，完成后重启应用生效。".to_string()
                }
            },
            None,
            None,
            vec![button(
                p,
                Tone::Secondary,
                32.0,
                "btn-update-hide",
                "隐藏",
                None,
                |s: &mut AppState| s.show_update = false,
            )],
        ),
        UpdatePhase::Installed(info) => (
            format!("更新完成 v{}", info.version),
            "新版本已安装，重启应用后生效。".to_string(),
            None,
            None,
            vec![
                button(
                    p,
                    Tone::Secondary,
                    32.0,
                    "btn-update-later",
                    "稍后",
                    None,
                    |s: &mut AppState| s.show_update = false,
                ),
                button(
                    p,
                    Tone::Primary,
                    32.0,
                    "btn-update-restart",
                    "重启应用",
                    None,
                    |_| restart_app(),
                ),
            ],
        ),
        UpdatePhase::Failed { message, .. } => (
            "更新失败".to_string(),
            message.clone(),
            None,
            None,
            vec![
                button(
                    p,
                    Tone::Secondary,
                    32.0,
                    "btn-update-close",
                    "关闭",
                    None,
                    |s: &mut AppState| s.show_update = false,
                ),
                button(
                    p,
                    Tone::Primary,
                    32.0,
                    "btn-update-retry",
                    "重试",
                    None,
                    install_update_async,
                ),
            ],
        ),
        UpdatePhase::Idle | UpdatePhase::Checking | UpdatePhase::UpToDate => return Vec::new(),
    };

    let mut panel = card(p)
        .key("update-dialog")
        .role("alertdialog")
        .label(title.clone())
        .description(message.clone())
        .w(460.0)
        .padding(20.0)
        .gap(14.0)
        .modal(true, |s: &mut AppState| s.show_update = false)
        .child(text(title).font(TITLE).color(p.t.text))
        .child(
            text(message)
                .font(BODY)
                .color(p.t.text_secondary)
                .w_full()
                .wrap(),
        );
    if let Some(progress) = progress {
        panel = panel.child(download_progress(p, progress));
    }
    if let Some(notes) = notes {
        let style = update_notes_style(p);
        let body = rune_kit::Markdown::new(notes)
            .selectable(true)
            .wrap_anywhere(true)
            .on_link_tx(|_: &mut AppState, url, tx| {
                let _ = tx.open_url(url);
            })
            .render(&style);
        panel = panel.child(
            col()
                .w_full()
                .shrink()
                .max_h(280.0)
                .radius(10.0)
                .fill(p.t.control_track)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(col().w_full().padding(12.0).child(body)),
        );
    }
    panel = panel.child(row().w_full().justify_end().gap(8.0).children(actions));

    vec![
        el().key("update-scrim")
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .fill(if p.dark {
                Color::BLACK.alpha(0.55)
            } else {
                Color::BLACK.alpha(0.32)
            })
            .a11y_hidden(),
        col()
            .key("update-layer")
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .padding(16.0)
            .center()
            .child(panel),
    ]
}

/// 配置预览弹窗：展示生成的 frpc.toml，并提供校验与导出入口。
fn config_overlay(s: &AppState, p: Paint) -> Vec<El> {
    let Some(preview) = s.config_preview.as_ref() else {
        return Vec::new();
    };
    let mut panel = card(p)
        .key("config-preview-dialog")
        .role("dialog")
        .label("配置预览")
        .w(760.0)
        .padding(20.0)
        .gap(14.0)
        .modal(true, |s: &mut AppState| s.config_preview = None)
        .child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(
                    text(format!("配置预览 · {}", preview.server_name))
                        .font(TITLE)
                        .color(p.t.text)
                        .grow(1.0),
                )
                .child(
                    text(preview.server_id.clone())
                        .font(CAPTION)
                        .color(p.t.text_secondary),
                ),
        );
    if let Some((ok, message)) = &preview.feedback {
        let color = if *ok { p.success } else { p.danger };
        panel = panel.child(
            row()
                .key("config-feedback")
                .w_full()
                .padding(10.0)
                .radius(10.0)
                .gap(9.0)
                .center_y()
                .fill(color.alpha(0.12))
                .border(p.hair, color.alpha(0.28))
                .child(dot(p, color, 7.0))
                .child(
                    text(message.clone())
                        .font(CAPTION_MED)
                        .color(p.t.text)
                        .grow(1.0)
                        .wrap()
                        .a11y_hidden(),
                ),
        );
    }
    panel = panel.child(
        col()
            .key("config-preview-text")
            .w_full()
            .max_h(320.0)
            .radius(10.0)
            .fill(p.t.control_track)
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            .child(
                col().w_full().padding(12.0).child(
                    text(preview.text.clone())
                        .font(MONO)
                        .color(p.t.text)
                        .w_full()
                        .wrap_anywhere()
                        .selectable(true),
                ),
            ),
    );
    panel = panel.child(
        row()
            .w_full()
            .gap(8.0)
            .child(button(
                p,
                Tone::Secondary,
                32.0,
                "btn-verify-config",
                "校验配置",
                None,
                crate::state::verify_preview_config,
            ))
            .child(button(
                p,
                Tone::Secondary,
                32.0,
                "btn-export-config",
                "导出配置",
                None,
                crate::state::export_preview_config,
            ))
            .child(el().grow(1.0))
            .child(button(
                p,
                Tone::Ghost,
                32.0,
                "btn-close-config",
                "关闭",
                None,
                |s: &mut AppState| s.config_preview = None,
            )),
    );

    vec![
        el().key("config-preview-scrim")
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .fill(if p.dark {
                Color::BLACK.alpha(0.55)
            } else {
                Color::BLACK.alpha(0.32)
            })
            .a11y_hidden(),
        col()
            .key("config-preview-layer")
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .padding(16.0)
            .center()
            .child(panel),
    ]
}

/// 更新包下载进度：大小/百分比文字 + 圆角进度条；总大小未知时显示循环滑动条。
fn download_progress(p: Paint, progress: DownloadProgress) -> El {
    let downloaded = progress.downloaded;
    let total = progress.total.filter(|&t| t > 0);
    let ratio = total.map(|t| (downloaded as f32 / t as f32).clamp(0.0, 1.0));
    let (detail, percent) = match (total, ratio) {
        (Some(t), Some(r)) => (
            format!("{} / {}", format_bytes(downloaded), format_bytes(t)),
            format!("{}%", (r * 100.0).round() as u32),
        ),
        _ => (
            format!("已下载 {}", format_bytes(downloaded)),
            "下载中".to_string(),
        ),
    };
    let fill = el().h_full().radius(3.0).fill(p.accent);
    let fill = match ratio {
        Some(r) => fill.w_frac(r).motion(tok::motion::SNAPPY),
        None => fill
            .w_frac(0.25)
            .looping(rune::LoopSpec::slide(1.4, [-1.0, 0.0], [4.0, 0.0])),
    };
    let mut bar = row()
        .w_full()
        .h(6.0)
        .radius(3.0)
        .fill(p.t.control_track)
        .clip_rounded(3.0)
        .role("progressbar")
        .label("下载进度")
        .child(fill);
    if let Some(r) = ratio {
        let percent_value = format!("{}%", (r * 100.0).round());
        bar = bar
            .range_value(f64::from(r), 0.0, 1.0)
            .a11y_value(percent_value);
    }
    col()
        .w_full()
        .gap(6.0)
        .child(
            row()
                .w_full()
                .justify_between()
                .gap(8.0)
                .child(text(detail).font(CAPTION).color(p.t.text_secondary))
                .child(text(percent).font(CAPTION_MED).color(p.t.text)),
        )
        .child(bar)
}

/// 把字节数格式化为易读大小。
fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} {}", UNITS[unit])
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

/// 更新说明的 Markdown 样式：贴合弹窗的紧凑字号与主题配色。
fn update_notes_style(p: Paint) -> rune_kit::MarkdownStyle {
    rune_kit::MarkdownStyle::neutral(p.dark)
        .text(p.t.text_secondary)
        .heading_color(p.t.text)
        .muted(p.t.text_secondary)
        .link(p.accent)
        .inline_code_bg(p.t.card)
        .code_block(p.t.card, p.t.card_border)
        .body_font(CAPTION)
        .heading_font(1, TextStyle::new(14.0, 600.0).lh(20.0))
        .heading_font(2, TextStyle::new(13.0, 600.0).lh(19.0))
        .heading_font(3, TextStyle::new(12.0, 600.0).lh(18.0))
        .code_block_font(MONO)
        .list(18.0, 2.0)
        .paragraph_margin(0.0, 6.0)
        .heading_margin(1, 8.0, 4.0)
        .heading_margin(2, 8.0, 4.0)
        .heading_margin(3, 6.0, 2.0)
        .code_margin(6.0, 6.0)
        .strong_weight(600.0)
        .text_width(396.0)
}

// ---------- 顶层视图 ----------

/// 顶层视图。
pub fn view(s: &AppState, cx: &mut Cx<AppState>) -> El {
    let dark = cx.system_dark();
    let hair = 1.0 / cx.env().scale.max(1.0);
    let p = Paint::new(dark, hair);
    let chrome = cx.chrome_insets();
    let content = row()
        .w_full()
        .h_full()
        .fill(p.t.bg)
        .child(sidebar(s, p))
        .child(main_panel(s, p));
    // 只有 Rune 接管窗口边框（GNOME Wayland）时才画自绘标题栏，其余桌面用原生标题栏。
    let base = if chrome.height > 0.0 {
        col()
            .w_full()
            .h_full()
            .fill(p.t.bg)
            .child(titlebar(&p, chrome))
            .child(el().w_full().grow(1.0).min_h(0.0).child(content))
    } else {
        content
    };
    let mut overlays = confirm_delete_overlay(s, p);
    overlays.extend(update_overlay(s, p));
    overlays.extend(config_overlay(s, p));
    rune_kit::root(base, overlays)
}

/// 应用自绘标题栏：标题居中，整条可拖拽；两侧留出对称空位避开窗口按钮以保证标题居中。
fn titlebar(p: &Paint, chrome: ChromeInsets) -> El {
    let reserve = chrome.leading.max(chrome.trailing) + 12.0;
    row()
        .key("titlebar")
        .role("toolbar")
        .w_full()
        .h(chrome.height)
        .fill(p.t.bg)
        .border_sides([0.0, 0.0, p.hair, 0.0], p.t.separator)
        .window_drag()
        .child(el().w(reserve))
        .child(
            el().grow(1.0).h_full().center().child(
                text(APP_TITLE.to_string())
                    .font(TextStyle::new(13.0, 600.0).lh(18.0).tracking(-0.1))
                    .color(p.t.text),
            ),
        )
        .child(el().w(reserve))
}

fn sidebar(s: &AppState, p: Paint) -> El {
    // 应用图标：强调色圆角方块 + 白色潜望镜图形。
    let tile = el()
        .size(32.0, 32.0)
        .radius(9.0)
        .center()
        .fill(p.accent)
        .shadow(2.0, 8.0, p.accent.alpha(0.35))
        .child(icon(&ICON_BRAND, 18.0).color(Color::WHITE));

    let mut c = col()
        .key("sidebar")
        .w(232.0)
        .h_full()
        .pl(14.0)
        .pr(14.0)
        .pt(18.0)
        .pb(14.0)
        .gap(2.0)
        .fill(p.t.bg)
        .border_sides([0.0, p.hair, 0.0, 0.0], p.t.separator);

    c = c.child(
        row()
            .w_full()
            .gap(10.0)
            .center_y()
            .pb(14.0)
            .child(tile)
            .child(
                col()
                    .gap(1.0)
                    .child(
                        text(APP_TITLE.to_string())
                            .font(TextStyle::new(14.0, 600.0).lh(19.0).tracking(-0.1))
                            .color(p.t.text),
                    )
                    .child(text("本地隧道管理").font(CAPTION).color(p.t.text_secondary)),
            ),
    );

    c = c.child(
        text("导航")
            .font(SECTION)
            .color(p.t.text_secondary)
            .ml(8.0)
            .mb(6.0)
            .mt(4.0),
    );
    c = c.child(nav_item(s, p, "概览", &ICON_OVERVIEW, Tab::Overview));
    c = c.child(nav_item(s, p, "服务器", &ICON_SERVER, Tab::Servers));
    c = c.child(nav_item(s, p, "隧道", &ICON_TUNNEL, Tab::Tunnels));
    c = c.child(nav_item(s, p, "日志", &ICON_LOGS, Tab::Logs));

    // 底部状态卡：不占主内容空间，随时可见当前连接。
    let (status, color, server_name) = match s.current() {
        Some(v) => (
            v.conn.label(),
            conn_color(p, &v.conn),
            v.instance.name.clone(),
        ),
        None => (
            "未配置服务器".to_string(),
            p.t.text_secondary,
            "从「服务器」页开始".to_string(),
        ),
    };
    let status_card = col()
        .w_full()
        .gap(5.0)
        .padding(12.0)
        .radius(12.0)
        .fill(p.t.card)
        .border(p.hair, p.t.card_border)
        .shadow(1.0, 2.0, p.t.shadow)
        .child(
            row().gap(7.0).center_y().child(dot(p, color, 8.0)).child(
                text(status)
                    .font(CAPTION_MED)
                    .color(p.t.text)
                    .grow(1.0)
                    .wrap(),
            ),
        )
        .child(
            text(server_name)
                .font(CAPTION)
                .color(p.t.text_secondary)
                .wrap_anywhere(),
        );

    c.child(el().grow(1.0)).child(status_card).child(
        row()
            .w_full()
            .center_y()
            .gap(6.0)
            .pt(6.0)
            .child(
                text(format!("版本 v{}", frpc_ctl::update::CURRENT_VERSION))
                    .font(CAPTION)
                    .color(p.t.text_secondary)
                    .grow(1.0)
                    .a11y_hidden(),
            )
            .child(sidebar_update_button(s, p)),
    )
}

/// 侧边栏版本行右侧的更新入口：按更新阶段切换文案与动作。
fn sidebar_update_button(s: &AppState, p: Paint) -> El {
    let (label, tone, action): (String, Tone, fn(&mut AppState)) = match &s.update {
        UpdatePhase::Checking => ("检查中…".to_string(), Tone::Secondary, |_| {}),
        UpdatePhase::Available(info) => (
            format!("更新到 v{}", info.version),
            Tone::Primary,
            |s: &mut AppState| s.show_update = true,
        ),
        UpdatePhase::Downloading(info) => (
            format!("下载中 v{}", info.version),
            Tone::Secondary,
            |s: &mut AppState| s.show_update = true,
        ),
        UpdatePhase::Installing(info) => (
            format!("安装中 v{}", info.version),
            Tone::Secondary,
            |s: &mut AppState| s.show_update = true,
        ),
        UpdatePhase::Installed(_) => ("重启应用".to_string(), Tone::Primary, |_| restart_app()),
        UpdatePhase::Failed { .. } => ("重试更新".to_string(), Tone::Primary, install_update_async),
        UpdatePhase::Idle | UpdatePhase::UpToDate => {
            ("检查更新".to_string(), Tone::Secondary, check_update_async)
        }
    };
    button(p, tone, 26.0, "btn-check-update", label, None, action)
}

fn nav_item(s: &AppState, p: Paint, label: &str, glyph: &'static Icon, tab: Tab) -> El {
    let active = s.tab == tab;
    let ink = if active { p.accent } else { p.t.text_secondary };
    let fill = if active {
        p.accent.alpha(0.14)
    } else {
        Color::TRANSPARENT
    };
    row()
        .key(format!("nav-{label}"))
        .role("button")
        .label(label)
        .focusable(true)
        .w_full()
        .h(34.0)
        .px(10.0)
        .gap(9.0)
        .center_y()
        .radius(8.0)
        .fill(fill)
        .hover(if active {
            Color::TRANSPARENT
        } else {
            p.t.hover
        })
        .press(p.t.press)
        .press_scale(0.98)
        .motion(tok::motion::SNAPPY)
        .on_press(move |s: &mut AppState| {
            s.tab = tab;
        })
        .child(icon(glyph, 16.0).color(ink))
        .child(
            text(label.to_string())
                .font(if active { BODY_MED } else { BODY })
                .color(ink),
        )
}

fn main_panel(s: &AppState, p: Paint) -> El {
    let (title, subtitle) = match s.tab {
        Tab::Overview => (
            "概览",
            match s.current() {
                Some(v) => format!("{} · {}", v.instance.name, v.conn.label()),
                None => "本地隧道管理".to_string(),
            },
        ),
        Tab::Servers => ("服务器", "管理 frps 连接、凭据与传输方式".to_string()),
        Tab::Tunnels => (
            "隧道",
            match s.current() {
                Some(v) => format!(
                    "{} · {}:{}",
                    v.instance.name, v.instance.server_addr, v.instance.server_port
                ),
                None => "先在「服务器」页添加一台 frps".to_string(),
            },
        ),
        Tab::Logs => (
            "日志",
            match s.log_view {
                LogView::Current => {
                    format!("本次运行 · 共 {} 行 · 实时跟随 frpc 输出", s.logs.len())
                }
                LogView::History => format!("归档日志 · 共 {} 份", s.history_files.len()),
            },
        ),
    };

    let actions: Vec<El> = match s.tab {
        Tab::Servers => {
            let mut actions = Vec::new();
            if let Some(view) = s.current() {
                let id = view.instance.id.clone();
                actions.push(button(
                    p,
                    Tone::Secondary,
                    32.0,
                    "btn-config-preview",
                    "查看配置",
                    None,
                    move |s: &mut AppState| {
                        crate::state::open_config_preview(s, &id);
                    },
                ));
            }
            actions.push(button(
                p,
                Tone::Primary,
                32.0,
                "btn-toggle-server-form",
                if s.show_server_form {
                    "收起表单"
                } else {
                    "添加服务器"
                },
                if s.show_server_form {
                    None
                } else {
                    Some(&ICON_PLUS)
                },
                |s: &mut AppState| {
                    if s.show_server_form {
                        s.close_server_form();
                    } else {
                        s.open_new_server_form();
                    }
                },
            ));
            actions
        }
        Tab::Tunnels if s.current().is_some() => vec![button(
            p,
            Tone::Primary,
            32.0,
            "btn-toggle-tunnel-form",
            if s.show_tunnel_form {
                "收起表单"
            } else {
                "添加隧道"
            },
            if s.show_tunnel_form {
                None
            } else {
                Some(&ICON_PLUS)
            },
            |s: &mut AppState| {
                if s.show_tunnel_form {
                    s.close_tunnel_form();
                } else {
                    s.open_new_tunnel_form();
                }
            },
        )],
        _ => Vec::new(),
    };

    // 日志页外壳固定、仅日志卡片内部滚动；其余页面保留滚动。
    let scrollable = !matches!(s.tab, Tab::Logs);
    let mut scroll = col()
        .key(if scrollable { "page" } else { "page-static" })
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(28.0)
        .pb(28.0)
        .gap(18.0);
    if scrollable {
        scroll = scroll.scroll(ScrollSpec::default());
    }
    if let Some(notice) = &s.notice {
        scroll = scroll.child(notice_banner(p, notice));
    }

    let body = match s.tab {
        Tab::Overview => overview(s, p),
        Tab::Servers => servers(s, p),
        Tab::Tunnels => tunnels(s, p),
        Tab::Logs => logs(s, p),
    };

    let header = row()
        .w_full()
        .px(28.0)
        .pt(22.0)
        .pb(16.0)
        .gap(12.0)
        .center_y()
        .child(
            col()
                .grow(1.0)
                .gap(4.0)
                .child(text(title).font(DISPLAY).color(p.t.text))
                .child(text(subtitle).font(CAPTION).color(p.t.text_secondary)),
        )
        .child(row().gap(8.0).children(actions));

    col()
        .key("main")
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .child(header)
        .child(scroll.child(body))
}

// ---------- 概览 ----------

fn overview(s: &AppState, p: Paint) -> El {
    let mut c = col().w_full().gap(18.0);

    match s.current() {
        None => {
            c = c.child(empty_state(
                p,
                &ICON_SERVER,
                "尚未添加服务器",
                "添加一台 frps 服务器，填入地址与 Token 后即可建立连接。",
                Some(button(
                    p,
                    Tone::Primary,
                    32.0,
                    "btn-add-server",
                    "添加服务器",
                    Some(&ICON_PLUS),
                    |s: &mut AppState| {
                        s.tab = Tab::Servers;
                        s.open_new_server_form();
                    },
                )),
            ));
        }
        Some(v) => {
            let conn = v.conn.clone();
            let color = conn_color(p, &conn);
            let running = conn.is_running();
            let name = v.instance.name.clone();
            let addr = format!("{}:{}", v.instance.server_addr, v.instance.server_port);
            let tunnel_count = v.instance.tunnels.len();

            let action = if running {
                button(
                    p,
                    Tone::Secondary,
                    36.0,
                    "btn-stop",
                    "停止",
                    Some(&ICON_STOP),
                    |s: &mut AppState| {
                        let mut rt = crate::state::runtime().lock().expect("runtime lock");
                        rt.stop_and_clear();
                        s.notice = Some("已停止 frpc".to_string());
                    },
                )
            } else {
                button(
                    p,
                    Tone::Primary,
                    36.0,
                    "btn-start",
                    "启动",
                    Some(&ICON_PLAY),
                    |s: &mut AppState| {
                        let Some(view) = s.current() else {
                            s.notice = Some("请先添加服务器".to_string());
                            return;
                        };
                        let id = view.instance.id.clone();
                        let mut rt = crate::state::runtime().lock().expect("runtime lock");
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
                    },
                )
            };

            let hero = card(p).padding(18.0).gap(14.0).child(
                row()
                    .w_full()
                    .gap(14.0)
                    .center_y()
                    .child(
                        // 连接状态：带柔光的圆点，一眼可见。
                        el().size(40.0, 40.0)
                            .radius(20.0)
                            .center()
                            .fill(color.alpha(0.16))
                            .child(dot(p, color, 10.0)),
                    )
                    .child(
                        col()
                            .grow(1.0)
                            .gap(4.0)
                            .child(
                                row()
                                    .gap(8.0)
                                    .center_y()
                                    .child(text(name).font(TITLE).color(p.t.text))
                                    .child(pill(p, &conn.label(), color)),
                            )
                            .child(
                                text(format!("{addr} · {tunnel_count} 条隧道"))
                                    .font(CAPTION)
                                    .color(p.t.text_secondary),
                            ),
                    )
                    .child(action),
            );

            let stats = row()
                .w_full()
                .gap(12.0)
                .child(stat_card(
                    p,
                    "服务器",
                    s.servers.len().to_string(),
                    p.t.text,
                ))
                .child(stat_card(p, "隧道", tunnel_count.to_string(), p.t.text))
                .child(stat_card(
                    p,
                    "运行中",
                    v.statuses
                        .iter()
                        .filter(|st| st.is_running())
                        .count()
                        .to_string(),
                    p.success,
                ));

            let metrics = metrics_section(
                p,
                v.instance.metrics_port,
                v.conn.is_running(),
                s.metrics.as_ref(),
                s.metrics_error.as_deref(),
            );
            c = c.child(
                col()
                    .w_full()
                    .gap(18.0)
                    .child(hero)
                    .child(stats)
                    .child(metrics),
            );
        }
    }

    // 偏好：自动重连
    let auto_reconnect = switch_row(
        p,
        "btn-auto-reconnect",
        "崩溃自动重连",
        "frpc 异常退出后按 1s → 30s 退避重启",
        s.auto_reconnect,
        |s: &mut AppState| {
            let target = !s.auto_reconnect;
            let mut rt = crate::state::runtime().lock().expect("runtime lock");
            rt.app.auto_reconnect = target;
            if !target {
                rt.restart_at = None;
                rt.backoff_secs = 1;
            }
            match frpc_ctl::model::save_app_config(&rt.app) {
                Ok(()) => {
                    s.auto_reconnect = target;
                    s.notice = None;
                }
                Err(e) => {
                    rt.app.auto_reconnect = !target;
                    s.notice = Some(format!("保存自动重连设置失败：{e}"));
                }
            }
        },
    )
    .grow(1.0);

    // 偏好：开机自启（同时把开关状态写入 app.json 的 start_on_login）
    let autostart = switch_row(
        p,
        "btn-autostart",
        "开机自启",
        "使用 systemd --user 单元，无需管理员权限",
        s.autostart,
        |s: &mut AppState| {
            let target = !s.autostart;
            match crate::state::set_autostart(target) {
                Ok(()) => {
                    s.autostart = target;
                    let mut rt = crate::state::runtime().lock().expect("runtime lock");
                    rt.app.start_on_login = target;
                    match frpc_ctl::model::save_app_config(&rt.app) {
                        Ok(()) => s.notice = None,
                        Err(e) => {
                            rt.app.start_on_login = !target;
                            s.notice = Some(format!("保存开机自启设置失败：{e}"));
                        }
                    }
                }
                Err(e) => s.notice = Some(format!("设置开机自启失败：{e}")),
            }
        },
    )
    .grow(1.0);

    // 偏好：最小化到托盘
    let minimize_to_tray = switch_row(
        p,
        "btn-minimize-to-tray",
        "最小化到托盘",
        "最小化窗口时隐藏到托盘，不占任务栏",
        s.minimize_to_tray,
        |s: &mut AppState| {
            let target = !s.minimize_to_tray;
            let mut rt = crate::state::runtime().lock().expect("runtime lock");
            rt.app.minimize_to_tray = target;
            match frpc_ctl::model::save_app_config(&rt.app) {
                Ok(()) => {
                    s.minimize_to_tray = target;
                    s.notice = None;
                }
                Err(e) => {
                    rt.app.minimize_to_tray = !target;
                    s.notice = Some(format!("保存最小化到托盘设置失败：{e}"));
                }
            }
        },
    )
    .grow(1.0);

    // 偏好：关闭到托盘
    let close_to_tray = switch_row(
        p,
        "btn-close-to-tray",
        "关闭到托盘",
        "关闭窗口时隐藏到托盘，关闭此项则直接退出应用",
        s.close_to_tray,
        |s: &mut AppState| {
            let target = !s.close_to_tray;
            let mut rt = crate::state::runtime().lock().expect("runtime lock");
            rt.app.close_to_tray = target;
            match frpc_ctl::model::save_app_config(&rt.app) {
                Ok(()) => {
                    s.close_to_tray = target;
                    s.notice = None;
                }
                Err(e) => {
                    rt.app.close_to_tray = !target;
                    s.notice = Some(format!("保存关闭到托盘设置失败：{e}"));
                }
            }
        },
    )
    .grow(1.0);

    c = c.child(
        col()
            .w_full()
            .gap(8.0)
            .child(section_label(p, "偏好设置"))
            .child(
                card(p)
                    .padding(4.0)
                    .child(
                        row()
                            .w_full()
                            .gap(4.0)
                            .child(auto_reconnect)
                            .child(autostart),
                    )
                    .child(
                        row()
                            .w_full()
                            .gap(4.0)
                            .child(minimize_to_tray)
                            .child(close_to_tray),
                    ),
            ),
    );

    // 最近日志
    let mut log_body = card(p).padding(14.0).gap(3.0);
    if s.logs.is_empty() {
        log_body = log_body.child(text("暂无日志").font(CAPTION).color(p.t.text_secondary));
    } else {
        for line in s.logs.iter().rev().take(6).rev() {
            log_body = log_body.child(log_line(p, line));
        }
    }
    c = c.child(
        col()
            .w_full()
            .gap(8.0)
            .child(
                row()
                    .w_full()
                    .center_y()
                    .child(section_label(p, "最近日志").grow(1.0))
                    .child(button(
                        p,
                        Tone::Ghost,
                        26.0,
                        "btn-view-logs",
                        "查看全部",
                        Some(&ICON_CHEVRON),
                        |s: &mut AppState| {
                            s.tab = Tab::Logs;
                        },
                    )),
            )
            .child(log_body),
    );

    c
}

/// 运行指标区块：内存、协程与流量（若 frpc 提供）。
fn metrics_section(
    p: Paint,
    metrics_port: u16,
    running: bool,
    snapshot: Option<&frpc_ctl::metrics::MetricsSnapshot>,
    error: Option<&str>,
) -> El {
    let mut body = card(p).padding(14.0).gap(8.0);
    if !running {
        body = body.child(
            text("frpc 启动后采集运行指标与流量统计")
                .font(CAPTION)
                .color(p.t.text_secondary),
        );
    } else if metrics_port == 0 {
        body = body.child(
            text("未启用 metrics 端口：在服务器编辑中填写 metrics 端口（例如 7500）后即可采集运行指标与流量")
                .font(CAPTION)
                .color(p.t.text_secondary)
                .wrap(),
        );
    } else if let Some(err) = error {
        body = body.child(
            text(format!("指标采集失败：{err}"))
                .font(CAPTION)
                .color(p.danger)
                .wrap(),
        );
    } else if let Some(snap) = snapshot {
        let memory = snap
            .memory_bytes
            .map(format_bytes)
            .unwrap_or_else(|| "—".to_string());
        let goroutines = snap
            .goroutines
            .map(|g| g.to_string())
            .unwrap_or_else(|| "—".to_string());
        let traffic_in = snap
            .traffic_in_bytes
            .map(format_bytes)
            .unwrap_or_else(|| "—".to_string());
        let traffic_out = snap
            .traffic_out_bytes
            .map(format_bytes)
            .unwrap_or_else(|| "—".to_string());
        body = body.child(
            row()
                .w_full()
                .gap(12.0)
                .child(metric_tile(p, "内存占用", memory))
                .child(metric_tile(p, "协程数", goroutines))
                .child(metric_tile(p, "入站流量", traffic_in))
                .child(metric_tile(p, "出站流量", traffic_out)),
        );
        if !snap.has_traffic() {
            body = body.child(
                text("当前 frpc 版本仅暴露运行时指标，未提供流量计数")
                    .font(CAPTION)
                    .color(p.t.text_secondary)
                    .wrap(),
            );
        }
    } else {
        body = body.child(
            text("等待首次指标采集…")
                .font(CAPTION)
                .color(p.t.text_secondary),
        );
    }
    let label = if metrics_port == 0 {
        "运行指标".to_string()
    } else {
        format!("运行指标 · metrics 端口 {metrics_port}")
    };
    col()
        .w_full()
        .gap(8.0)
        .child(section_label(p, &label))
        .child(body)
}

fn metric_tile(p: Paint, label: &str, value: String) -> El {
    col()
        .grow(1.0)
        .gap(3.0)
        .padding(12.0)
        .radius(10.0)
        .fill(p.t.control_track)
        .child(
            text(label.to_string())
                .font(CAPTION_MED)
                .color(p.t.text_secondary),
        )
        .child(text(value).font(BODY_MED).color(p.t.text))
}

fn stat_card(p: Paint, label: &str, value: String, value_color: Color) -> El {
    col()
        .grow(1.0)
        .gap(4.0)
        .padding(14.0)
        .radius(12.0)
        .fill(p.t.card)
        .border(p.hair, p.t.card_border)
        .shadow(1.0, 2.0, p.t.shadow)
        .child(
            text(label.to_string())
                .font(CAPTION_MED)
                .color(p.t.text_secondary),
        )
        .child(text(value).font(NUMBER).color(value_color))
}

/// 类似系统设置的开关行：整行可点，右侧是开关视觉。
fn switch_row(
    p: Paint,
    key: &str,
    title: &str,
    description: &str,
    on: bool,
    on_press: impl Fn(&mut AppState) + 'static,
) -> El {
    row()
        .key(key)
        .role("switch")
        .label(title)
        .checked(on)
        .focusable(true)
        .h(48.0)
        .px(12.0)
        .gap(12.0)
        .center_y()
        .radius(10.0)
        .hover(p.t.hover)
        .press(p.t.press)
        .motion(tok::motion::SNAPPY)
        .on_press(on_press)
        .child(
            col()
                .grow(1.0)
                .gap(2.0)
                .child(
                    text(title.to_string())
                        .font(BODY)
                        .color(p.t.text)
                        .a11y_hidden(),
                )
                .child(
                    text(description.to_string())
                        .font(CAPTION)
                        .color(p.t.text_secondary)
                        .a11y_hidden(),
                ),
        )
        .child(toggle_switch(p, on).a11y_hidden())
}

// ---------- 服务器 ----------

fn servers(s: &AppState, p: Paint) -> El {
    let mut c = col().w_full().gap(18.0);

    if s.show_server_form {
        c = c.child(server_form(s, p));
    }

    if s.servers.is_empty() {
        c = c.child(empty_state(
            p,
            &ICON_SERVER,
            "还没有服务器",
            "点右上角「添加服务器」，填入 frps 地址与 Token。",
            None,
        ));
        return c;
    }

    let mut list = card(p).padding(6.0);
    for (i, view) in s.servers.iter().enumerate() {
        if i > 0 {
            list = list.child(separator(p));
        }
        list = list.child(server_row(s, p, view));
    }
    c = c.child(
        col()
            .w_full()
            .gap(8.0)
            .child(section_label(p, "已配置的服务器"))
            .child(list),
    );
    c
}

fn server_row(s: &AppState, p: Paint, view: &crate::state::ServerView) -> El {
    let instance = &view.instance;
    let id = instance.id.clone();
    let id_for_start = id.clone();
    let id_for_select = id.clone();
    let id_for_tunnels = id.clone();
    let id_for_edit = id.clone();
    let id_for_delete = id.clone();
    let key_start = id.clone();
    let key_select = id.clone();
    let key_edit = id.clone();
    let key_delete = id.clone();
    let delete_name = instance.name.clone();
    let edit_name = instance.name.clone();
    let edit_addr = instance.server_addr.clone();
    let edit_port = instance.server_port;
    let edit_protocol = instance.transport_protocol.clone();
    let edit_tls = instance.transport_tls;
    let edit_user = instance.user.clone().unwrap_or_default();
    let edit_login_fail_exit = instance.login_fail_exit;
    let edit_admin_port = instance.admin_port;
    let edit_metrics_port = instance.metrics_port;
    let name = instance.name.clone();
    let addr = format!("{}:{}", instance.server_addr, instance.server_port);
    let status = view.conn.label();
    let tunnels = instance.tunnels.len();
    let running = view.conn.is_running();
    let color = conn_color(p, &view.conn);
    let is_current = s
        .current()
        .map(|v| v.instance.id == instance.id)
        .unwrap_or(false);

    let toggle = if running {
        button(
            p,
            Tone::Secondary,
            28.0,
            format!("btn-server-toggle-{key_start}"),
            "停止",
            Some(&ICON_STOP),
            move |s: &mut AppState| {
                let mut rt = crate::state::runtime().lock().expect("runtime lock");
                rt.stop_and_clear();
                s.notice = Some("已停止 frpc".to_string());
            },
        )
    } else {
        button(
            p,
            Tone::Secondary,
            28.0,
            format!("btn-server-toggle-{key_start}"),
            "启动",
            Some(&ICON_PLAY),
            move |s: &mut AppState| {
                let mut rt = crate::state::runtime().lock().expect("runtime lock");
                match rt.start(&id_for_start) {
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
            },
        )
    };

    row()
        .w_full()
        .h(62.0)
        .px(12.0)
        .gap(12.0)
        .center_y()
        .radius(10.0)
        .fill(if is_current {
            p.accent.alpha(0.10)
        } else {
            Color::TRANSPARENT
        })
        .hover(if is_current {
            Color::TRANSPARENT
        } else {
            p.t.hover
        })
        .press(p.t.press)
        .motion(tok::motion::SNAPPY)
        .on_press(move |s: &mut AppState| {
            s.selected = Some(id_for_select.clone());
        })
        .child(dot(p, color, 9.0))
        .child(
            col()
                .grow(1.0)
                .gap(3.0)
                .child(
                    row()
                        .gap(8.0)
                        .center_y()
                        .child(text(name).font(BODY_MED).color(p.t.text))
                        .child(
                            text(format!("{tunnels} 条隧道"))
                                .font(CAPTION)
                                .color(p.t.text_secondary),
                        ),
                )
                .child(text(addr).font(CAPTION).color(p.t.text_secondary)),
        )
        .child(text(status).font(CAPTION_MED).color(color))
        .child(toggle)
        .child(button(
            p,
            Tone::Secondary,
            28.0,
            format!("btn-server-edit-{key_edit}"),
            "编辑",
            None,
            move |s: &mut AppState| {
                s.server_form = crate::state::ServerForm {
                    name: rune::TextEdit::new(edit_name.clone()),
                    addr: rune::TextEdit::new(edit_addr.clone()),
                    port: rune::TextEdit::new(edit_port.to_string()),
                    token: rune::TextEdit::default(),
                    protocol: rune::TextEdit::new(edit_protocol.clone()),
                    tls: edit_tls,
                    user: rune::TextEdit::new(edit_user.clone()),
                    login_fail_exit: edit_login_fail_exit,
                    admin_port: rune::TextEdit::new(edit_admin_port.to_string()),
                    metrics_port: rune::TextEdit::new(edit_metrics_port.to_string()),
                    errors: crate::validation::FieldErrors::default(),
                };
                s.editing_server = Some(id_for_edit.clone());
                s.selected = Some(id_for_edit.clone());
                s.server_probe = crate::state::ServerProbe::Idle;
                s.show_server_form = true;
            },
        ))
        .child(button(
            p,
            Tone::Secondary,
            28.0,
            format!("btn-server-tunnels-{key_select}"),
            "管理隧道",
            None,
            move |s: &mut AppState| {
                s.selected = Some(id_for_tunnels.clone());
                s.tab = Tab::Tunnels;
            },
        ))
        .child(button(
            p,
            Tone::Danger,
            28.0,
            format!("btn-server-delete-{key_delete}"),
            "删除",
            Some(&ICON_TRASH),
            move |s: &mut AppState| {
                s.pending_delete = Some(PendingDelete::Server {
                    id: id_for_delete.clone(),
                    name: delete_name.clone(),
                });
            },
        ))
}

fn server_form(s: &AppState, p: Paint) -> El {
    let editing = s.editing_server.is_some();
    let errors = &s.server_form.errors;
    let name_input = style_input(
        p,
        text_input(&s.server_form.name, INPUT_FONT),
        "srv-name",
        "名称",
        "例如：家里 frps",
        errors.get("name").is_some(),
    )
    .on_edit(|s: &mut AppState| {
        s.server_form.errors.clear("name");
        &mut s.server_form.name
    });
    let addr_input = style_input(
        p,
        text_input(&s.server_form.addr, INPUT_FONT),
        "srv-addr",
        "frps 地址",
        "例如 203.0.113.10",
        errors.get("addr").is_some(),
    )
    .on_edit(|s: &mut AppState| {
        s.server_form.errors.clear("addr");
        &mut s.server_form.addr
    });
    let port_input = style_input(
        p,
        text_input(&s.server_form.port, INPUT_FONT),
        "srv-port",
        "端口",
        "7000",
        errors.get("port").is_some(),
    )
    .on_edit(|s: &mut AppState| {
        s.server_form.errors.clear("port");
        &mut s.server_form.port
    });
    let token_input = style_input(
        p,
        text_input(&s.server_form.token, INPUT_FONT),
        "srv-token",
        "Token",
        if editing {
            "留空则保持原 Token 不变"
        } else {
            "与 frps 的 auth.token 一致"
        },
        errors.get("token").is_some(),
    )
    .on_edit(|s: &mut AppState| {
        s.server_form.errors.clear("token");
        &mut s.server_form.token
    });
    let proto_input = style_input(
        p,
        text_input(&s.server_form.protocol, INPUT_FONT),
        "srv-proto",
        "传输协议",
        "tcp / kcp / quic / websocket / wss",
        errors.get("protocol").is_some(),
    )
    .on_edit(|s: &mut AppState| {
        s.server_form.errors.clear("protocol");
        &mut s.server_form.protocol
    });
    let user_input = style_input(
        p,
        text_input(&s.server_form.user, INPUT_FONT),
        "srv-user",
        "用户（user）",
        "留空表示不设置",
        false,
    )
    .on_edit(|s: &mut AppState| &mut s.server_form.user);
    let admin_port_input = style_input(
        p,
        text_input(&s.server_form.admin_port, INPUT_FONT),
        "srv-admin-port",
        "admin 端口",
        "7400",
        errors.get("admin_port").is_some(),
    )
    .on_edit(|s: &mut AppState| {
        s.server_form.errors.clear("admin_port");
        &mut s.server_form.admin_port
    });
    let metrics_port_input = style_input(
        p,
        text_input(&s.server_form.metrics_port, INPUT_FONT),
        "srv-metrics-port",
        "metrics 端口",
        "0 表示关闭",
        errors.get("metrics_port").is_some(),
    )
    .on_edit(|s: &mut AppState| {
        s.server_form.errors.clear("metrics_port");
        &mut s.server_form.metrics_port
    });

    let tls_row = form_switch(
        p,
        "srv-tls",
        "传输加密（TLS）",
        "开启后 frpc 与 frps 之间走 TLS 加密",
        s.server_form.tls,
        |s: &mut AppState| {
            s.server_form.tls = !s.server_form.tls;
        },
    );
    let login_fail_exit_row = form_switch(
        p,
        "srv-login-fail-exit",
        "首次登录失败即退出",
        "关闭时登录失败会持续重试，适合网络抖动场景",
        s.server_form.login_fail_exit,
        |s: &mut AppState| {
            s.server_form.login_fail_exit = !s.server_form.login_fail_exit;
        },
    );

    let probing = matches!(s.server_probe, crate::state::ServerProbe::Running);
    let probe_button = button(
        p,
        Tone::Secondary,
        32.0,
        "btn-test-server",
        if probing {
            "测试中…"
        } else {
            "测试连接"
        },
        None,
        |s: &mut AppState| {
            if matches!(s.server_probe, crate::state::ServerProbe::Running) {
                return;
            }
            let editing_id = s.editing_server.clone();
            let input =
                match crate::validation::validate_server(&s.server_form, editing_id.is_some()) {
                    Ok(input) => input,
                    Err(errors) => {
                        s.notice = errors.first().map(str::to_string);
                        s.server_form.errors = errors;
                        return;
                    }
                };
            s.server_form.errors = crate::validation::FieldErrors::default();
            let token = match input.token.clone() {
                Some(t) => Some(t),
                None => {
                    let rt = crate::state::runtime().lock().expect("runtime lock");
                    editing_id.as_deref().and_then(|id| rt.token_for(id))
                }
            };
            s.server_probe = crate::state::ServerProbe::Running;
            s.notice = None;
            crate::state::probe_server_async(input, token);
        },
    );

    let mut form = card(p)
        .key("server-form")
        .padding(18.0)
        .gap(14.0)
        .child(
            text(if editing {
                "编辑 frps 服务器"
            } else {
                "添加 frps 服务器"
            })
            .font(TITLE)
            .color(p.t.text),
        )
        .child(
            row()
                .w_full()
                .gap(12.0)
                .child(field(p, "名称", false, errors.get("name"), name_input).grow(1.0))
                .child(field(p, "frps 地址", true, errors.get("addr"), addr_input).grow(1.6))
                .child(field(p, "端口", true, errors.get("port"), port_input).w(110.0)),
        )
        .child(
            row()
                .w_full()
                .gap(12.0)
                .child(field(p, "Token", !editing, errors.get("token"), token_input).grow(1.4))
                .child(field(p, "传输协议", false, errors.get("protocol"), proto_input).grow(1.0)),
        )
        .child(
            row()
                .w_full()
                .gap(12.0)
                .child(field(p, "用户（user）", false, None, user_input).grow(1.4))
                .child(
                    field(
                        p,
                        "admin 端口",
                        false,
                        errors.get("admin_port"),
                        admin_port_input,
                    )
                    .w(110.0),
                )
                .child(
                    field(
                        p,
                        "metrics 端口",
                        false,
                        errors.get("metrics_port"),
                        metrics_port_input,
                    )
                    .w(130.0),
                ),
        )
        .child(tls_row)
        .child(login_fail_exit_row);

    if let Some(banner) = probe_banner(p, &s.server_probe) {
        form = form.child(banner);
    }

    form = form.child(
        row()
            .w_full()
            .gap(8.0)
            .child(probe_button)
            .child(el().grow(1.0))
            .child(button(
                p,
                Tone::Ghost,
                32.0,
                "btn-cancel-server",
                "取消",
                None,
                |s: &mut AppState| {
                    s.close_server_form();
                },
            ))
            .child(button(
                p,
                Tone::Primary,
                32.0,
                "btn-save-server",
                "保存",
                None,
                |s: &mut AppState| {
                    let editing_id = s.editing_server.clone();
                    let input = match crate::validation::validate_server(
                        &s.server_form,
                        editing_id.is_some(),
                    ) {
                        Ok(input) => input,
                        Err(errors) => {
                            s.notice = errors.first().map(str::to_string);
                            s.server_form.errors = errors;
                            return;
                        }
                    };
                    s.server_form.errors = crate::validation::FieldErrors::default();
                    let label = if input.name.is_empty() {
                        input.addr.clone()
                    } else {
                        input.name.clone()
                    };
                    let tls = input.tls;
                    let mut rt = crate::state::runtime().lock().expect("runtime lock");
                    let other_ports: Vec<u16> = rt
                        .app
                        .servers
                        .iter()
                        .filter(|x| Some(&x.id) != editing_id.as_ref())
                        .flat_map(|x| [x.admin_port, x.metrics_port])
                        .filter(|p| *p != 0)
                        .collect();
                    let original_admin_port = editing_id.as_ref().and_then(|id| {
                        rt.app
                            .servers
                            .iter()
                            .find(|x| &x.id == id)
                            .map(|x| x.admin_port)
                    });
                    let original_metrics_port = editing_id.as_ref().and_then(|id| {
                        rt.app
                            .servers
                            .iter()
                            .find(|x| &x.id == id)
                            .map(|x| x.metrics_port)
                    });
                    let active = editing_id.as_deref() == rt.active_server.as_deref();
                    let keep_own_admin = original_admin_port == Some(input.admin_port) && active;
                    let mut admin_taken = other_ports.clone();
                    if input.metrics_port != 0 {
                        admin_taken.push(input.metrics_port);
                    }
                    let admin_port = if admin_taken.contains(&input.admin_port)
                        || (!keep_own_admin && !frpc_ctl::admin::is_port_free(input.admin_port))
                    {
                        crate::state::pick_admin_port(input.admin_port, &admin_taken)
                    } else {
                        input.admin_port
                    };
                    let keep_own_metrics =
                        original_metrics_port == Some(input.metrics_port) && active;
                    let metrics_port = if input.metrics_port != 0 {
                        let mut metrics_taken = other_ports;
                        metrics_taken.push(admin_port);
                        if metrics_taken.contains(&input.metrics_port)
                            || (!keep_own_metrics
                                && !frpc_ctl::admin::is_port_free(input.metrics_port))
                        {
                            crate::state::pick_admin_port(input.metrics_port, &metrics_taken)
                        } else {
                            input.metrics_port
                        }
                    } else {
                        0
                    };
                    let mut notes = Vec::new();
                    if admin_port != input.admin_port {
                        notes.push(format!("admin 端口已自动调整为 {admin_port}"));
                    }
                    if metrics_port != input.metrics_port {
                        notes.push(format!("metrics 端口已自动调整为 {metrics_port}"));
                    }
                    let port_suffix = if notes.is_empty() {
                        String::new()
                    } else {
                        format!("，{}", notes.join("，"))
                    };
                    if let Some(edit_id) = editing_id {
                        // 编辑时沿用原 id 与隧道列表；仅原地更新连接字段。
                        let Some(mut instance) =
                            rt.app.servers.iter().find(|x| x.id == edit_id).cloned()
                        else {
                            s.notice = Some("找不到要编辑的服务器".to_string());
                            return;
                        };
                        instance.name = label;
                        instance.server_addr = input.addr;
                        instance.server_port = input.port;
                        instance.transport_protocol = input.protocol;
                        instance.transport_tls = tls;
                        instance.user = input.user;
                        instance.login_fail_exit = input.login_fail_exit;
                        instance.admin_port = admin_port;
                        instance.metrics_port = metrics_port;
                        let was_active = rt.active_server.as_deref() == Some(edit_id.as_str());
                        match rt.upsert_server(instance, input.token) {
                            Ok(()) => {
                                if was_active {
                                    rt.stop();
                                    match rt.start(&edit_id) {
                                        Ok(crate::state::StartOutcome::Started) => {
                                            s.notice = Some(format!(
                                                "服务器已保存，frpc 已重启{port_suffix}"
                                            ))
                                        }
                                        Ok(crate::state::StartOutcome::Downloading) => {
                                            s.notice = Some(format!(
                                                "服务器已保存，正在后台下载 frpc{port_suffix}…"
                                            ))
                                        }
                                        Ok(crate::state::StartOutcome::Queued) => {
                                            s.notice = Some(format!(
                                                "服务器已保存，frpc 正在重启{port_suffix}"
                                            ))
                                        }
                                        Err(e) => {
                                            s.notice = Some(format!(
                                                "服务器已保存，但重启失败：{e}{port_suffix}"
                                            ))
                                        }
                                    }
                                } else {
                                    s.notice = Some(format!("服务器已保存{port_suffix}"));
                                }
                                s.close_server_form();
                            }
                            Err(e) => s.notice = Some(format!("保存失败：{e}")),
                        }
                    } else {
                        let id =
                            frpc_ctl::model::ServerInstance::derive_id(&input.addr, input.port);
                        if rt.app.servers.iter().any(|x| x.id == id) {
                            let message =
                                "该地址与端口的服务器已存在，请在列表中直接编辑".to_string();
                            s.notice = Some(message.clone());
                            s.server_form.errors.add("addr", message);
                            return;
                        }
                        let mut instance =
                            frpc_ctl::model::ServerInstance::new(id, label, input.addr);
                        instance.server_port = input.port;
                        instance.transport_protocol = input.protocol;
                        instance.transport_tls = tls;
                        instance.user = input.user;
                        instance.login_fail_exit = input.login_fail_exit;
                        instance.admin_port = admin_port;
                        instance.metrics_port = metrics_port;
                        match rt.upsert_server(instance, input.token) {
                            Ok(()) => {
                                s.notice = Some(format!("服务器已保存{port_suffix}"));
                                s.close_server_form();
                            }
                            Err(e) => s.notice = Some(format!("保存失败：{e}")),
                        }
                    }
                },
            )),
    );
    form
}

// ---------- 隧道 ----------

fn tunnels(s: &AppState, p: Paint) -> El {
    let mut c = col().w_full().gap(18.0);

    let Some(view) = s.current() else {
        c = c.child(empty_state(
            p,
            &ICON_TUNNEL,
            "还没有可选服务器",
            "先在「服务器」页添加一台 frps，之后就可以在这里创建隧道。",
            Some(button(
                p,
                Tone::Primary,
                32.0,
                "btn-go-servers",
                "前往服务器",
                Some(&ICON_ARROW),
                |s: &mut AppState| {
                    s.tab = Tab::Servers;
                },
            )),
        ));
        return c;
    };

    if s.show_tunnel_form {
        c = c.child(tunnel_form(s, p));
    }

    if view.instance.tunnels.is_empty() {
        c = c.child(empty_state(
            p,
            &ICON_TUNNEL,
            "还没有隧道",
            "点右上角「添加隧道」，例如把本地 8080 映射到公网 20080。",
            None,
        ));
        return c;
    }

    let mut list = card(p).padding(6.0);
    for (i, tunnel) in view.instance.tunnels.iter().enumerate() {
        if i > 0 {
            list = list.child(separator(p));
        }
        list = list.child(tunnel_row(s, p, view, tunnel));
    }
    c = c.child(
        col()
            .w_full()
            .gap(8.0)
            .child(section_label(p, &format!("{} 的隧道", view.instance.name)))
            .child(list),
    );
    c
}

fn tunnel_row(
    s: &AppState,
    p: Paint,
    view: &crate::state::ServerView,
    tunnel: &frpc_ctl::model::Tunnel,
) -> El {
    let _ = s;
    let name = tunnel.name.clone();
    let kind = tunnel.proxy_type.as_str().to_string();
    let server_id = view.instance.id.clone();
    let local = format!("{}:{}", tunnel.local_ip, tunnel.local_port);
    let remote = if let Some(sub) = tunnel.subdomain.as_ref().filter(|s| !s.is_empty()) {
        format!("子域名 {sub}")
    } else if !tunnel.custom_domains.is_empty() {
        format!("自定义域名 {}", tunnel.custom_domains.join(", "))
    } else if let Some(port) = tunnel.remote_port {
        format!("公网 {port}")
    } else {
        "未设置公网地址".to_string()
    };

    let (state_text, state_color) = match view.statuses.iter().find(|st| st.name == tunnel.name) {
        Some(st) if st.is_running() => ("运行中".to_string(), p.success),
        Some(st) if !st.err.is_empty() => (st.err.clone(), p.danger),
        Some(st) => (st.status.clone(), p.t.text_secondary),
        None => (
            if tunnel.enabled {
                "未启动"
            } else {
                "已停用"
            }
            .to_string(),
            p.t.text_secondary,
        ),
    };

    let name2 = name.clone();
    let sid_toggle = server_id.clone();
    let sid_delete = server_id.clone();
    let key_toggle = name.clone();
    let key_delete = name2.clone();
    let key_edit = name.clone();
    let edit_tunnel = tunnel.clone();
    let toggle_label = if tunnel.enabled { "停用" } else { "启用" };

    row()
        .w_full()
        .min_h(58.0)
        .px(12.0)
        .py(10.0)
        .gap(12.0)
        .center_y()
        .radius(10.0)
        .hover(p.t.hover)
        .press(p.t.press)
        .motion(tok::motion::SNAPPY)
        // 代理类型徽标
        .child(
            el().w(44.0)
                .h(26.0)
                .center()
                .radius(7.0)
                .fill(p.t.control_track)
                .child(
                    text(kind.to_uppercase())
                        .font(TYPE_CHIP)
                        .color(p.t.text_secondary),
                ),
        )
        .child(
            col()
                .grow(1.0)
                .gap(3.0)
                .child(
                    row()
                        .gap(8.0)
                        .center_y()
                        .child(text(name).font(BODY_MED).color(p.t.text))
                        .child(pill(p, &state_text, state_color)),
                )
                .child(
                    row()
                        .gap(6.0)
                        .center_y()
                        .child(
                            text(format!("本地 {local}"))
                                .font(CAPTION)
                                .color(p.t.text_secondary),
                        )
                        .child(icon(&ICON_ARROW, 12.0).color(p.t.text_secondary))
                        .child(text(remote).font(CAPTION).color(p.t.text_secondary)),
                ),
        )
        .child(button(
            p,
            Tone::Secondary,
            28.0,
            format!("btn-tunnel-toggle-{key_toggle}"),
            toggle_label,
            None,
            move |s: &mut AppState| {
                let mut rt = crate::state::runtime().lock().expect("runtime lock");
                match rt.toggle_tunnel(&sid_toggle, &key_toggle) {
                    Ok(()) => s.notice = Some("隧道状态已更新".to_string()),
                    Err(e) => s.notice = Some(format!("更新失败：{e}")),
                }
            },
        ))
        .child(button(
            p,
            Tone::Secondary,
            28.0,
            format!("btn-tunnel-edit-{key_edit}"),
            "编辑",
            None,
            move |s: &mut AppState| {
                s.open_edit_tunnel_form(&edit_tunnel);
            },
        ))
        .child(button(
            p,
            Tone::Danger,
            28.0,
            format!("btn-tunnel-delete-{key_delete}"),
            "删除",
            Some(&ICON_TRASH),
            move |s: &mut AppState| {
                s.pending_delete = Some(PendingDelete::Tunnel {
                    server_id: sid_delete.clone(),
                    name: name2.clone(),
                });
            },
        ))
}

fn tunnel_form(s: &AppState, p: Paint) -> El {
    let sid = s
        .current()
        .map(|v| v.instance.id.clone())
        .unwrap_or_default();
    let editing = s.editing_tunnel.is_some();
    let kind = s.tunnel_form.kind;
    let needs_remote_port = kind.needs_remote_port();
    let needs_domain = kind.needs_domain();
    let needs_secret = kind.needs_secret();
    let errors = &s.tunnel_form.errors;

    let name_input = style_input(
        p,
        text_input(&s.tunnel_form.name, INPUT_FONT),
        "tn-name",
        if editing {
            "名称（不可修改）"
        } else {
            "名称"
        },
        "例如：web",
        errors.get("name").is_some(),
    )
    .read_only(editing)
    .on_edit(|s: &mut AppState| {
        s.tunnel_form.errors.clear("name");
        &mut s.tunnel_form.name
    });
    let ip_input = style_input(
        p,
        text_input(&s.tunnel_form.local_ip, INPUT_FONT),
        "tn-ip",
        "本地 IP",
        "127.0.0.1",
        errors.get("local_ip").is_some(),
    )
    .on_edit(|s: &mut AppState| {
        s.tunnel_form.errors.clear("local_ip");
        &mut s.tunnel_form.local_ip
    });
    let lport_input = style_input(
        p,
        text_input(&s.tunnel_form.local_port, INPUT_FONT),
        "tn-lport",
        "本地端口",
        "8080",
        errors.get("local_port").is_some(),
    )
    .on_edit(|s: &mut AppState| {
        s.tunnel_form.errors.clear("local_port");
        &mut s.tunnel_form.local_port
    });
    let rport_input = style_input(
        p,
        text_input(&s.tunnel_form.remote_port, INPUT_FONT),
        "tn-rport",
        "公网端口",
        "60022",
        errors.get("remote_port").is_some(),
    )
    .on_edit(|s: &mut AppState| {
        s.tunnel_form.errors.clear("remote_port");
        &mut s.tunnel_form.remote_port
    });
    let sub_input = style_input(
        p,
        text_input(&s.tunnel_form.subdomain, INPUT_FONT),
        "tn-sub",
        "子域名（http/https）",
        "例如 demo",
        errors.get("subdomain").is_some(),
    )
    .on_edit(|s: &mut AppState| {
        s.tunnel_form.errors.clear("subdomain");
        &mut s.tunnel_form.subdomain
    });
    let secret_input = style_input(
        p,
        text_input(&s.tunnel_form.secret, INPUT_FONT),
        "tn-secret",
        "SecretKey（stcp/xtcp）",
        "仅 stcp/xtcp 需要",
        errors.get("secret").is_some(),
    )
    .on_edit(|s: &mut AppState| {
        s.tunnel_form.errors.clear("secret");
        &mut s.tunnel_form.secret
    });
    let custom_domains_input = style_input(
        p,
        text_input(&s.tunnel_form.custom_domains, INPUT_FONT),
        "tn-custom-domains",
        "自定义域名（http/https）",
        "多个用逗号分隔，例如 a.example.com",
        errors.get("custom_domains").is_some(),
    )
    .on_edit(|s: &mut AppState| {
        s.tunnel_form.errors.clear("custom_domains");
        &mut s.tunnel_form.custom_domains
    });
    let locations_input = style_input(
        p,
        text_input(&s.tunnel_form.locations, INPUT_FONT),
        "tn-locations",
        "路由路径（http/https）",
        "多个用逗号分隔，例如 /api, /",
        errors.get("locations").is_some(),
    )
    .on_edit(|s: &mut AppState| {
        s.tunnel_form.errors.clear("locations");
        &mut s.tunnel_form.locations
    });
    let http_user_input = style_input(
        p,
        text_input(&s.tunnel_form.http_user, INPUT_FONT),
        "tn-http-user",
        "HTTP 鉴权用户名",
        "留空表示不启用",
        false,
    )
    .on_edit(|s: &mut AppState| &mut s.tunnel_form.http_user);
    let http_password_input = style_input(
        p,
        text_input(&s.tunnel_form.http_password, INPUT_FONT),
        "tn-http-pass",
        "HTTP 鉴权密码",
        "留空表示不启用",
        false,
    )
    .on_edit(|s: &mut AppState| &mut s.tunnel_form.http_password);
    let allow_users_input = style_input(
        p,
        text_input(&s.tunnel_form.allow_users, INPUT_FONT),
        "tn-allow-users",
        "允许访问的用户（stcp/xtcp）",
        "多个用逗号分隔，* 表示所有用户",
        errors.get("allow_users").is_some(),
    )
    .on_edit(|s: &mut AppState| {
        s.tunnel_form.errors.clear("allow_users");
        &mut s.tunnel_form.allow_users
    });
    let encrypt_switch = form_switch(
        p,
        "tn-encrypt",
        "传输加密",
        "对隧道流量启用加密（transport.useEncryption）",
        s.tunnel_form.use_encryption,
        |s: &mut AppState| {
            s.tunnel_form.use_encryption = !s.tunnel_form.use_encryption;
        },
    );
    let compress_switch = form_switch(
        p,
        "tn-compress",
        "传输压缩",
        "对隧道流量启用压缩（transport.useCompression）",
        s.tunnel_form.use_compression,
        |s: &mut AppState| {
            s.tunnel_form.use_compression = !s.tunnel_form.use_compression;
        },
    );

    // 代理类型选择（分段胶囊）
    let mut kind_row = row().w_full().gap(6.0).flex_wrap();
    for kind in ProxyType::all() {
        let k = *kind;
        let selected = s.tunnel_form.kind == k;
        let label = k.as_str().to_uppercase();
        kind_row = kind_row.child(
            el().key(format!("tn-type-{}", k.as_str()))
                .role("radio")
                .label(label.clone())
                .checked(selected)
                .focusable(true)
                .h(26.0)
                .px(10.0)
                .center()
                .radius(7.0)
                .fill(if selected {
                    p.accent.alpha(0.16)
                } else {
                    p.t.control_track
                })
                .border(
                    p.hair,
                    if selected {
                        p.accent.alpha(0.4)
                    } else {
                        Color::TRANSPARENT
                    },
                )
                .hover(p.t.hover)
                .press(p.t.press)
                .press_scale(0.97)
                .motion(tok::motion::SNAPPY)
                .on_press(move |s: &mut AppState| {
                    if s.tunnel_form.kind != k {
                        s.tunnel_form.kind = k;
                        s.tunnel_form.errors = crate::validation::FieldErrors::default();
                    }
                })
                .child(
                    text(label)
                        .font(if selected { CAPTION_MED } else { CAPTION })
                        .color(if selected {
                            p.accent
                        } else {
                            p.t.text_secondary
                        }),
                ),
        );
    }

    let mut form = card(p)
        .key("tunnel-form")
        .padding(18.0)
        .gap(14.0)
        .child(
            text(if editing {
                "编辑隧道"
            } else {
                "添加隧道"
            })
            .font(TITLE)
            .color(p.t.text),
        )
        .child(
            row()
                .w_full()
                .gap(12.0)
                .child(
                    field(
                        p,
                        if editing {
                            "名称（不可修改）"
                        } else {
                            "名称"
                        },
                        !editing,
                        errors.get("name"),
                        name_input,
                    )
                    .grow(1.0),
                )
                .child(field(p, "本地 IP", false, errors.get("local_ip"), ip_input).grow(1.0))
                .child(field(p, "本地端口", true, errors.get("local_port"), lport_input).w(110.0))
                .child(
                    field(
                        p,
                        "公网端口",
                        needs_remote_port,
                        errors.get("remote_port"),
                        rport_input,
                    )
                    .w(110.0),
                ),
        );

    if needs_domain {
        form = form
            .child(
                row()
                    .w_full()
                    .gap(12.0)
                    .child(
                        field(
                            p,
                            "子域名（http/https）",
                            false,
                            errors.get("subdomain"),
                            sub_input,
                        )
                        .grow(1.0),
                    )
                    .child(
                        field(
                            p,
                            "自定义域名（http/https）",
                            false,
                            errors.get("custom_domains"),
                            custom_domains_input,
                        )
                        .grow(1.4),
                    ),
            )
            .child(
                row()
                    .w_full()
                    .gap(12.0)
                    .child(
                        field(
                            p,
                            "路由路径（http/https）",
                            false,
                            errors.get("locations"),
                            locations_input,
                        )
                        .grow(1.2),
                    )
                    .child(field(p, "HTTP 鉴权用户名", false, None, http_user_input).grow(1.0))
                    .child(field(p, "HTTP 鉴权密码", false, None, http_password_input).grow(1.0)),
            );
    }

    if needs_secret {
        form = form.child(
            row()
                .w_full()
                .gap(12.0)
                .child(
                    field(
                        p,
                        "SecretKey（stcp/xtcp）",
                        true,
                        errors.get("secret"),
                        secret_input,
                    )
                    .grow(1.0),
                )
                .child(
                    field(
                        p,
                        "允许访问的用户（stcp/xtcp）",
                        false,
                        errors.get("allow_users"),
                        allow_users_input,
                    )
                    .grow(1.0),
                ),
        );
    }

    form.child(
        col()
            .w_full()
            .gap(6.0)
            .child(
                text("传输选项")
                    .font(CAPTION_MED)
                    .color(p.t.text_secondary)
                    .ml(2.0)
                    .a11y_hidden(),
            )
            .child(encrypt_switch)
            .child(compress_switch),
    )
    .child(
        col()
            .w_full()
            .gap(6.0)
            .child(
                text("代理类型")
                    .font(CAPTION_MED)
                    .color(p.t.text_secondary)
                    .ml(2.0)
                    .a11y_hidden(),
            )
            .child(kind_row),
    )
    .child(
        row()
            .w_full()
            .justify_end()
            .gap(8.0)
            .child(button(
                p,
                Tone::Ghost,
                32.0,
                "btn-cancel-tunnel",
                "取消",
                None,
                |s: &mut AppState| {
                    s.close_tunnel_form();
                },
            ))
            .child(button(
                p,
                Tone::Primary,
                32.0,
                "btn-save-tunnel",
                "保存",
                None,
                move |s: &mut AppState| {
                    if sid.is_empty() {
                        s.notice = Some("请先选择服务器".to_string());
                        return;
                    }
                    let editing_name = s.editing_tunnel.clone();
                    let mut rt = crate::state::runtime().lock().expect("runtime lock");
                    let existing = match &editing_name {
                        Some(old) => match rt
                            .app
                            .servers
                            .iter()
                            .find(|x| x.id == sid)
                            .and_then(|x| x.tunnels.iter().find(|t| t.name == *old))
                            .cloned()
                        {
                            Some(t) => Some(t),
                            None => {
                                s.notice = Some("找不到要编辑的隧道".to_string());
                                return;
                            }
                        },
                        None => None,
                    };
                    let existing_names: Vec<String> = rt
                        .app
                        .servers
                        .iter()
                        .find(|x| x.id == sid)
                        .map(|x| x.tunnels.iter().map(|t| t.name.clone()).collect())
                        .unwrap_or_default();
                    let input = match crate::validation::validate_tunnel(
                        &s.tunnel_form,
                        editing_name.as_deref(),
                        &existing_names,
                    ) {
                        Ok(input) => input,
                        Err(errors) => {
                            s.notice = errors.first().map(str::to_string);
                            s.tunnel_form.errors = errors;
                            return;
                        }
                    };
                    s.tunnel_form.errors = crate::validation::FieldErrors::default();
                    let kind = s.tunnel_form.kind;
                    let mut tunnel = match existing {
                        // 编辑时沿用原隧道，保留启用状态等表单未暴露的字段。
                        Some(t) => t,
                        None => {
                            frpc_ctl::model::Tunnel::new(input.name.clone(), kind, input.local_port)
                        }
                    };
                    tunnel.name = input.name;
                    tunnel.proxy_type = kind;
                    tunnel.local_ip = input.local_ip;
                    tunnel.local_port = input.local_port;
                    tunnel.remote_port = input.remote_port;
                    tunnel.subdomain = input.subdomain;
                    tunnel.custom_domains = input.custom_domains;
                    tunnel.locations = input.locations;
                    tunnel.http_user = input.http_user;
                    tunnel.http_password = input.http_password;
                    tunnel.secret_key = input.secret;
                    tunnel.allow_users = input.allow_users;
                    tunnel.transport.use_encryption = input.use_encryption;
                    tunnel.transport.use_compression = input.use_compression;
                    match rt.upsert_tunnel(&sid, &tunnel) {
                        Ok(()) => {
                            s.notice = Some("隧道已保存（无需重启 frpc）".to_string());
                            s.close_tunnel_form();
                        }
                        Err(e) => s.notice = Some(format!("保存失败：{e}")),
                    }
                },
            )),
    )
}

// ---------- 日志 ----------

fn logs(s: &AppState, p: Paint) -> El {
    let switch = row()
        .gap(4.0)
        .child(log_view_tab(
            p,
            "本次日志",
            s.log_view == LogView::Current,
            "btn-log-current",
            |s: &mut AppState| {
                s.log_view = LogView::Current;
            },
        ))
        .child(log_view_tab(
            p,
            "归档日志",
            s.log_view == LogView::History,
            "btn-log-history",
            |s: &mut AppState| {
                crate::state::open_history(s);
            },
        ));

    let content = match s.log_view {
        LogView::Current => current_logs(s, p),
        LogView::History => history_logs(s, p),
    };
    col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(12.0)
        .child(switch)
        .child(content)
}

/// 日志页的切换标签（本次日志 / 归档日志）。
fn log_view_tab(
    p: Paint,
    label: &str,
    active: bool,
    key: &str,
    on_press: impl Fn(&mut AppState) + 'static,
) -> El {
    row()
        .key(key)
        .role("button")
        .label(label)
        .focusable(true)
        .h(30.0)
        .px(12.0)
        .center()
        .radius(8.0)
        .fill(if active {
            p.accent.alpha(0.14)
        } else {
            Color::TRANSPARENT
        })
        .hover(if active {
            Color::TRANSPARENT
        } else {
            p.t.hover
        })
        .press(p.t.press)
        .press_scale(0.98)
        .motion(tok::motion::SNAPPY)
        .on_press(on_press)
        .child(
            text(label.to_string())
                .font(if active { CAPTION_MED } else { CAPTION })
                .color(if active { p.accent } else { p.t.text_secondary })
                .a11y_hidden(),
        )
}

/// 本次运行日志：内存中的实时输出。
fn current_logs(s: &AppState, p: Paint) -> El {
    if s.logs.is_empty() {
        return empty_state(
            p,
            &ICON_LOGS,
            "暂无日志",
            "启动 frpc 后，这里会实时显示本次运行的输出。",
            None,
        );
    }
    log_card(p, &s.logs, true)
}

/// 归档日志：按天落盘的日志文件 + 保留天数设置。
fn history_logs(s: &AppState, p: Paint) -> El {
    let days_input = style_input(
        p,
        text_input(&s.retention_input, INPUT_FONT),
        "log-retention-days",
        "日志保留天数",
        "例如 7",
        false,
    )
    .on_edit(|s: &mut AppState| &mut s.retention_input)
    .w(72.0);
    let toolbar = row()
        .w_full()
        .gap(8.0)
        .center_y()
        .child(
            text("保留天数（0=永久）")
                .font(CAPTION)
                .color(p.t.text_secondary)
                .a11y_hidden(),
        )
        .child(days_input)
        .child(button(
            p,
            Tone::Secondary,
            30.0,
            "btn-save-log-retention",
            "保存",
            None,
            crate::state::save_log_retention,
        ))
        .child(button(
            p,
            Tone::Secondary,
            30.0,
            "btn-refresh-history",
            "刷新",
            None,
            crate::state::refresh_history,
        ));

    if s.history_files.is_empty() {
        return col()
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .gap(12.0)
            .child(toolbar)
            .child(empty_state(
                p,
                &ICON_LOGS,
                "暂无归档日志",
                "同一天的 frpc 输出写入同一份按日期命名的日志，超过保留天数会自动清理。",
                None,
            ));
    }

    let mut list = card(p)
        .w(280.0)
        .min_h(0.0)
        .padding(6.0)
        .gap(2.0)
        .scroll(ScrollSpec::default());
    for file in &s.history_files {
        let active = s.selected_history.as_deref() == Some(file.name.as_str());
        let name = file.name.clone();
        list = list.child(history_file_row(
            p,
            file,
            active,
            move |s: &mut AppState| crate::state::select_history(s, &name),
        ));
    }

    let body = if s.history_lines.is_empty() {
        card(p).padding(14.0).grow(1.0).min_h(0.0).center().child(
            text(if s.selected_history.is_some() {
                "该日志文件为空"
            } else {
                "选择左侧的一份归档日志查看内容"
            })
            .font(CAPTION)
            .color(p.t.text_secondary),
        )
    } else {
        log_card(p, &s.history_lines, false)
    };

    col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(12.0)
        .child(toolbar)
        .child(
            row()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .gap(12.0)
                .child(list)
                .child(body),
        )
}

/// 左侧归档文件列表中的一行。
fn history_file_row(
    p: Paint,
    file: &frpc_ctl::logs::LogFileInfo,
    active: bool,
    on_press: impl Fn(&mut AppState) + 'static,
) -> El {
    row()
        .key(format!("history-{}", file.name))
        .role("button")
        .label(format!("{} {}", file.time_label(), file.size_label()))
        .focusable(true)
        .w_full()
        .h(44.0)
        .px(10.0)
        .gap(8.0)
        .center_y()
        .radius(8.0)
        .fill(if active {
            p.accent.alpha(0.10)
        } else {
            Color::TRANSPARENT
        })
        .hover(p.t.hover)
        .press(p.t.press)
        .press_scale(0.99)
        .motion(tok::motion::SNAPPY)
        .on_press(on_press)
        .child(
            col()
                .grow(1.0)
                .gap(1.0)
                .child(
                    text(file.time_label())
                        .font(CAPTION_MED)
                        .color(if active { p.accent } else { p.t.text })
                        .a11y_hidden(),
                )
                .child(
                    text(file.size_label())
                        .font(CAPTION)
                        .color(p.t.text_secondary)
                        .a11y_hidden(),
                ),
        )
}

/// 日志内容卡片：本次日志按实时跟随展示，归档日志展示选中文件内容。
fn log_card(p: Paint, lines: &[String], live: bool) -> El {
    let mut body = card(p)
        .padding(14.0)
        .gap(3.0)
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default());
    let take = if live { 400 } else { lines.len() };
    for line in lines.iter().rev().take(take).rev() {
        body = body.child(log_line(p, line));
    }
    body
}
