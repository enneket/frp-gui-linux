//! 界面渲染。

use rune::tok;
use rune::{col, el, row, text, text_input, Cx, El};
use rune_kit::{Button, ButtonVariant, Kit};

use crate::state::{AppState, ConnState, Tab};

/// 顶层视图。
pub fn view(s: &AppState, _cx: &mut Cx<AppState>) -> El {
    let t = tok::theme(true);
    let base = row()
        .w_full()
        .h_full()
        .fill(t.bg)
        .child(sidebar(s))
        .child(content(s));
    rune_kit::root(base, [])
}

fn sidebar(s: &AppState) -> El {
    let _kit = Kit::neutral(true);
    let t = tok::theme(true);
    let mut c = col()
        .w(212.0)
        .h_full()
        .fill(t.card)
        .padding(12.0)
        .gap(4.0);
    c = c.child(
        col()
            .w_full()
            .gap(2.0)
            .child(text("frp 客户端").font(tok::type_::TITLE).color(t.text))
            .child(text("本地隧道管理").font(tok::type_::LABEL).color(t.text_secondary)),
    );
    c = c.child(el().size(0.0, 8.0));

    c = c.child(nav_item(s, "概览", Tab::Overview));
    c = c.child(nav_item(s, "服务器", Tab::Servers));
    c = c.child(nav_item(s, "隧道", Tab::Tunnels));
    c = c.child(nav_item(s, "日志", Tab::Logs));
    c
}

fn nav_item(s: &AppState, label: &str, tab: Tab) -> El {
    let _kit = Kit::neutral(true);
    let t = tok::theme(true);
    let active = s.tab == tab;
    let fill = if active { t.control_track } else { t.bg };
    let ink = if active { t.text } else { t.text_secondary };
    el()
        .key(format!("nav-{label}"))
        .padding(8.0)
        .radius(6.0)
        .fill(fill)
        .on_press(move |s: &mut AppState| {
            s.tab = tab;
        })
        .child(text(label).font(tok::type_::LABEL).color(ink))
}

fn content(s: &AppState) -> El {
    let _kit = Kit::neutral(true);
    let t = tok::theme(true);
    let mut c = col().grow(1.0).h_full().padding(16.0).gap(12.0);

    let title = match s.tab {
        Tab::Overview => "概览",
        Tab::Servers => "服务器",
        Tab::Tunnels => "隧道",
        Tab::Logs => "日志",
    };
    c = c.child(
        row()
            .w_full()
            .gap(8.0)
            .child(text(title).font(tok::type_::TITLE).color(t.text)),
    );

    if let Some(notice) = &s.notice {
        c = c.child(
            el()
                .w_full()
                .padding(8.0)
                .radius(6.0)
                .fill(t.control_track)
                .child(text(notice.clone()).font(tok::type_::LABEL).color(t.text)),
        );
    }

    c = c.child(match s.tab {
        Tab::Overview => overview(s),
        Tab::Servers => servers(s),
        Tab::Tunnels => tunnels(s),
        Tab::Logs => logs(s),
    });
    c
}

fn overview(s: &AppState) -> El {
    let _kit = Kit::neutral(true);
    let t = tok::theme(true);
    let mut c = col().w_full().gap(12.0);

    let (name, addr, conn, tunnel_count) = match s.current() {
        Some(v) => (
            v.instance.name.clone(),
            format!("{}:{}", v.instance.server_addr, v.instance.server_port),
            v.conn.clone(),
            v.instance.tunnels.len(),
        ),
        None => (
            "未配置服务器".to_string(),
            "-".to_string(),
            ConnState::Stopped,
            0,
        ),
    };

    c = c.child(
        el()
            .w_full()
            .padding(14.0)
            .radius(10.0)
            .fill(t.card)
            .border(1.0, t.card_border)
            .child(
                col()
                    .w_full()
                    .gap(6.0)
                    .child(
                        row()
                            .w_full()
                            .gap(10.0)
                            .child(text(name.clone()).font(tok::type_::TITLE).color(t.text))
                            .child(
                                text(conn.label())
                                    .font(tok::type_::LABEL)
                                    .color(conn_color(&conn)),
                            ),
                    )
                    .child(
                        row()
                            .gap(8.0)
                            .child(text(addr).font(tok::type_::LABEL).color(t.text_secondary))
                            .child(
                                text(format!("{tunnel_count} 条隧道"))
                                    .font(tok::type_::LABEL)
                                    .color(t.text_secondary),
                            ),
                    )
                    .child(actions(s)),
            ),
    );

    c = c.child(log_tail(s, 12));
    c
}

fn conn_color(conn: &ConnState) -> rune::Color {
    let t = tok::theme(true);
    match conn {
        ConnState::Connected => tok::accent(4, true),
        ConnState::Starting | ConnState::Reconnecting => tok::accent(3, true),
        ConnState::Failed(_) => tok::accent(2, true),
        ConnState::Stopped => t.text_secondary,
    }
}

fn actions(s: &AppState) -> El {
    let kit = Kit::neutral(true);
    let _t = tok::theme(true);
    let running = s.current().map(|v| v.conn.is_running()).unwrap_or(false);
    let has_server = s.current().is_some();

    let mut r = row().gap(8.0);
    if running {
        r = r.child(
            Button::new("停止")
                .variant(ButtonVariant::Danger)
                .on_press(|s: &mut AppState| {
                    let mut rt = crate::state::runtime().lock().expect("runtime lock");
                    rt.stop();
                    s.notice = Some("已停止 frpc".to_string());
                })
                .build(&kit)
                .key("btn-stop"),
        );
    } else {
        r = r.child(
            Button::new("启动")
                .variant(ButtonVariant::Contrast)
                .on_press(|s: &mut AppState| {
                    let Some(view) = s.current() else {
                        s.notice = Some("请先添加服务器".to_string());
                        return;
                    };
                    let id = view.instance.id.clone();
                    let mut rt = crate::state::runtime().lock().expect("runtime lock");
                    match rt.start(&id) {
                        Ok(()) => s.notice = Some("frpc 已启动".to_string()),
                        Err(e) => s.notice = Some(format!("启动失败：{e}")),
                    }
                })
                .build(&kit)
                .key("btn-start"),
        );
    }
    if !has_server {
        r = r.child(
            Button::new("添加服务器")
                .variant(ButtonVariant::Neutral)
                .on_press(|s: &mut AppState| {
                    s.tab = Tab::Servers;
                    s.show_server_form = true;
                })
                .build(&kit)
                .key("btn-add-server"),
        );
    }
    r = r.child(
        Button::new(if s.autostart {
            "开机自启：已开启"
        } else {
            "开机自启：已关闭"
        })
        .variant(ButtonVariant::Ghost)
        .on_press(|s: &mut AppState| {
            let target = !s.autostart;
            match crate::state::set_autostart(target) {
                Ok(()) => {
                    s.autostart = target;
                    s.notice = Some(if target {
                        "已开启开机自启（systemd --user）".to_string()
                    } else {
                        "已关闭开机自启".to_string()
                    });
                }
                Err(e) => s.notice = Some(format!("设置开机自启失败：{e}")),
            }
        })
        .build(&kit)
        .key("btn-autostart"),
    );
    r
}

fn servers(s: &AppState) -> El {
    let kit = Kit::neutral(true);
    let t = tok::theme(true);
    let mut c = col().w_full().gap(10.0);

    c = c.child(
        row()
            .w_full()
            .gap(8.0)
            .child(
                Button::new(if s.show_server_form {
                    "收起"
                } else {
                    "+ 添加服务器"
                })
                .variant(ButtonVariant::Neutral)
                .on_press(|s: &mut AppState| {
                    s.show_server_form = !s.show_server_form;
                })
                .build(&kit)
                .key("btn-toggle-server-form"),
            ),
    );

    if s.show_server_form {
        c = c.child(server_form(s));
    }

    if s.servers.is_empty() {
        c = c.child(
            text("还没有服务器。点「+ 添加服务器」填入 frps 地址与 token。")
                .font(tok::type_::LABEL)
                .color(t.text_secondary),
        );
        return c;
    }

    for view in &s.servers {
        let id = view.instance.id.clone();
        let id_for_start = id.clone();
        let id_for_select = id.clone();
        let key_start = id.clone();
        let key_select = id.clone();
        let name = view.instance.name.clone();
        let addr = format!(
            "{}:{}",
            view.instance.server_addr, view.instance.server_port
        );
        let status = view.conn.label();
        let tunnels = view.instance.tunnels.len();
        let running = view.conn.is_running();

        let mut row_el = el()
            .w_full()
            .padding(12.0)
            .radius(10.0)
            .fill(t.card)
            .border(1.0, t.card_border)
            .child(
                col()
                    .w_full()
                    .gap(4.0)
                    .child(
                        row()
                            .w_full()
                            .gap(10.0)
                            .child(text(name).font(tok::type_::LABEL).color(t.text))
                            .child(text(status).font(tok::type_::LABEL).color(t.text_secondary)),
                    )
                    .child(
                        row()
                            .gap(8.0)
                            .child(text(addr).font(tok::type_::LABEL).color(t.text_secondary))
                            .child(
                                text(format!("{tunnels} 条隧道"))
                                    .font(tok::type_::LABEL)
                                    .color(t.text_secondary),
                            ),
                    )
                    .child(
                        row()
                            .gap(8.0)
                            .child(
                                Button::new(if running { "停止" } else { "启动" })
                                    .variant(if running {
                                        ButtonVariant::Danger
                                    } else {
                                        ButtonVariant::Contrast
                                    })
                                    .on_press(move |s: &mut AppState| {
                                        let mut rt =
                                            crate::state::runtime().lock().expect("runtime lock");
                                        if running {
                                            rt.stop();
                                            s.notice = Some("已停止 frpc".to_string());
                                        } else {
                                            match rt.start(&id_for_start) {
                                                Ok(()) => {
                                                    s.notice = Some("frpc 已启动".to_string())
                                                }
                                                Err(e) => {
                                                    s.notice = Some(format!("启动失败：{e}"))
                                                }
                                            }
                                        }
                                    })
                                    .build(&kit)
                                    .key(format!("btn-server-toggle-{key_start}")),
                            )
                            .child(
                                Button::new("管理隧道")
                                    .variant(ButtonVariant::Neutral)
                                    .on_press(move |s: &mut AppState| {
                                        s.selected = Some(id_for_select.clone());
                                        s.tab = Tab::Tunnels;
                                    })
                                    .build(&kit)
                                    .key(format!("btn-server-tunnels-{key_select}")),
                            ),
                    ),
            );
        row_el = row_el.on_press(move |s: &mut AppState| {
            s.selected = Some(id.clone());
        });
        c = c.child(row_el);
    }
    c
}

fn server_form(s: &AppState) -> El {
    let kit = Kit::neutral(true);
    let t = tok::theme(true);
    el()
        .w_full()
        .padding(12.0)
        .radius(10.0)
        .fill(t.card)
        .border(1.0, t.card_border)
        .child(
            col()
                .w_full()
                .gap(8.0)
                .child(
                    text("添加 frps 服务器")
                        .font(tok::type_::LABEL)
                        .color(t.text),
                )
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .child(
                            text_input(&s.server_form.name, tok::type_::BODY)
                                .key("srv-name")
                                .label("名称")
                                .size(180.0, 30.0)
                                .on_edit(|s: &mut AppState| &mut s.server_form.name),
                        )
                        .child(
                            text_input(&s.server_form.addr, tok::type_::BODY)
                                .key("srv-addr")
                                .label("frps 地址")
                                .size(220.0, 30.0)
                                .on_edit(|s: &mut AppState| &mut s.server_form.addr),
                        )
                        .child(
                            text_input(&s.server_form.port, tok::type_::BODY)
                                .key("srv-port")
                                .label("端口")
                                .size(100.0, 30.0)
                                .on_edit(|s: &mut AppState| &mut s.server_form.port),
                        ),
                )
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .child(
                            text_input(&s.server_form.token, tok::type_::BODY)
                                .key("srv-token")
                                .label("Token")
                                .size(220.0, 30.0)
                                .on_edit(|s: &mut AppState| &mut s.server_form.token),
                        )
                        .child(
                            text_input(&s.server_form.protocol, tok::type_::BODY)
                                .key("srv-proto")
                                .label("协议 tcp/kcp/quic/websocket/wss")
                                .size(240.0, 30.0)
                                .on_edit(|s: &mut AppState| &mut s.server_form.protocol),
                        ),
                )
                .child(
                    row()
                        .gap(8.0)
                        .child(
                            Button::new("保存")
                                .variant(ButtonVariant::Contrast)
                                .on_press(|s: &mut AppState| {
                                    let name = s.server_form.name.text.trim().to_string();
                                    let addr = s.server_form.addr.text.trim().to_string();
                                    let port: u16 = s
                                        .server_form
                                        .port
                                        .text
                                        .trim()
                                        .parse()
                                        .unwrap_or(7000);
                                    if addr.is_empty() {
                                        s.notice = Some("请填写 frps 地址".to_string());
                                        return;
                                    }
                                    let label = if name.is_empty() {
                                        addr.clone()
                                    } else {
                                        name
                                    };
                                    let proto = {
                                        let p = s.server_form.protocol.text.trim().to_string();
                                        if p.is_empty() {
                                            "tcp".to_string()
                                        } else {
                                            p
                                        }
                                    };
                                    let id =
                                        frpc_ctl::model::ServerInstance::derive_id(&addr, port);
                                    let mut instance =
                                        frpc_ctl::model::ServerInstance::new(id, label, addr);
                                    instance.server_port = port;
                                    instance.transport_protocol = proto;
                                    instance.transport_tls = s.server_form.tls;
                                    let token = s.server_form.token.text.trim().to_string();
                                    let mut rt =
                                        crate::state::runtime().lock().expect("runtime lock");
                                    match rt.upsert_server(instance, Some(token)) {
                                        Ok(()) => {
                                            s.notice = Some("服务器已保存".to_string());
                                            s.show_server_form = false;
                                        }
                                        Err(e) => {
                                            s.notice = Some(format!("保存失败：{e}"))
                                        }
                                    }
                                })
                                .build(&kit)
                                .key("btn-save-server"),
                        )
                        .child(
                            Button::new("取消")
                                .variant(ButtonVariant::Ghost)
                                .on_press(|s: &mut AppState| {
                                    s.show_server_form = false;
                                })
                                .build(&kit)
                                .key("btn-cancel-server"),
                        ),
                ),
        )
}

fn tunnels(s: &AppState) -> El {
    let kit = Kit::neutral(true);
    let t = tok::theme(true);
    let mut c = col().w_full().gap(10.0);

    let Some(view) = s.current() else {
        c = c.child(
            text("先在「服务器」页添加一台 frps。")
                .font(tok::type_::LABEL)
                .color(t.text_secondary),
        );
        return c;
    };

    c = c.child(
        row()
            .w_full()
            .gap(8.0)
            .child(
                text(format!("{}　{}", view.instance.name, view.instance.server_addr))
                    .font(tok::type_::LABEL)
                    .color(t.text_secondary),
            )
            .child(
                Button::new(if s.show_tunnel_form {
                    "收起"
                } else {
                    "+ 添加隧道"
                })
                .variant(ButtonVariant::Neutral)
                .on_press(|s: &mut AppState| {
                    s.show_tunnel_form = !s.show_tunnel_form;
                })
                .build(&kit)
                .key("btn-toggle-tunnel-form"),
            ),
    );

    if s.show_tunnel_form {
        c = c.child(tunnel_form(s));
    }

    if view.instance.tunnels.is_empty() {
        c = c.child(
            text("还没有隧道。点「+ 添加隧道」创建一条，例如把本地 8080 映射到公网 20080。")
                .font(tok::type_::LABEL)
                .color(t.text_secondary),
        );
        return c;
    }

    for tunnel in &view.instance.tunnels {
        let name = tunnel.name.clone();
        let kind = tunnel.proxy_type.as_str().to_string();
        let server_id = view.instance.id.clone();
        let local = format!("{}:{}", tunnel.local_ip, tunnel.local_port);
        let remote = match tunnel.remote_port {
            Some(p) => format!("公网 {p}"),
            None => "-".to_string(),
        };
        let state = view
            .statuses
            .iter()
            .find(|st| st.name == tunnel.name)
            .map(|st| {
                if st.is_running() {
                    "运行中".to_string()
                } else if st.err.is_empty() {
                    st.status.clone()
                } else {
                    st.err.clone()
                }
            })
            .unwrap_or_else(|| if tunnel.enabled { "未启动".into() } else { "已停用".into() });

        let running = state == "运行中";
        let name2 = name.clone();
        let sid_toggle = server_id.clone();
        let sid_delete = server_id.clone();
        let key_toggle = name.clone();
        let key_delete = name2.clone();

        c = c.child(
            el()
                .w_full()
                .padding(10.0)
                .radius(8.0)
                .fill(t.card)
                .border(1.0, t.card_border)
                .child(
                    row()
                        .w_full()
                        .gap(12.0)
                        .child(
                            col()
                                .grow(1.0)
                                .gap(2.0)
                                .child(
                                    row()
                                        .gap(8.0)
                                        .child(
                                            text(name.clone())
                                                .font(tok::type_::LABEL)
                                                .color(t.text),
                                        )
                                        .child(
                                            text(kind.clone())
                                                .font(tok::type_::LABEL)
                                                .color(t.text_secondary),
                                        ),
                                )
                                .child(
                                    row()
                                        .gap(8.0)
                                        .child(
                                            text(format!("本地 {local}"))
                                                .font(tok::type_::LABEL)
                                                .color(t.text_secondary),
                                        )
                                        .child(
                                            text(remote)
                                                .font(tok::type_::LABEL)
                                                .color(t.text_secondary),
                                        )
                                        .child(
                                            text(state.clone())
                                                .font(tok::type_::LABEL)
                                                .color(t.text_secondary),
                                        ),
                                ),
                        )
                        .child(
                            Button::new(if running { "停用" } else { "启用" })
                                .variant(ButtonVariant::Neutral)
                                .on_press(move |s: &mut AppState| {
                                    let mut rt =
                                        crate::state::runtime().lock().expect("runtime lock");
                                    match rt.toggle_tunnel(&sid_toggle, &name) {
                                        Ok(()) => s.notice = Some("隧道状态已更新".to_string()),
                                        Err(e) => {
                                            s.notice = Some(format!("更新失败：{e}"))
                                        }
                                    }
                                })
                                .build(&kit)
                                .key(format!("btn-tunnel-toggle-{key_toggle}")),
                        )
                        .child(
                            Button::new("删除")
                                .variant(ButtonVariant::Danger)
                                .on_press(move |s: &mut AppState| {
                                    let mut rt =
                                        crate::state::runtime().lock().expect("runtime lock");
                                    match rt.remove_tunnel(&sid_delete, &name2) {
                                        Ok(()) => s.notice = Some("隧道已删除".to_string()),
                                        Err(e) => s.notice = Some(format!("删除失败：{e}")),
                                    }
                                })
                                .build(&kit)
                                .key(format!("btn-tunnel-delete-{key_delete}")),
                        ),
                ),
        );
    }
    c
}

fn tunnel_form(s: &AppState) -> El {
    let kit = Kit::neutral(true);
    let t = tok::theme(true);
    let server_id = s.current().map(|v| v.instance.id.clone()).unwrap_or_default();
    let sid = server_id.clone();
    el()
        .w_full()
        .padding(12.0)
        .radius(10.0)
        .fill(t.card)
        .border(1.0, t.card_border)
        .child(
            col()
                .w_full()
                .gap(8.0)
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .child(
                            text_input(&s.tunnel_form.name, tok::type_::BODY)
                                .key("tn-name")
                                .label("名称")
                                .size(180.0, 30.0)
                                .on_edit(|s: &mut AppState| &mut s.tunnel_form.name),
                        )
                        .child(
                            text_input(&s.tunnel_form.local_ip, tok::type_::BODY)
                                .key("tn-ip")
                                .label("本地 IP")
                                .size(160.0, 30.0)
                                .on_edit(|s: &mut AppState| &mut s.tunnel_form.local_ip),
                        )
                        .child(
                            text_input(&s.tunnel_form.local_port, tok::type_::BODY)
                                .key("tn-lport")
                                .label("本地端口")
                                .size(120.0, 30.0)
                                .on_edit(|s: &mut AppState| &mut s.tunnel_form.local_port),
                        )
                        .child(
                            text_input(&s.tunnel_form.remote_port, tok::type_::BODY)
                                .key("tn-rport")
                                .label("公网端口")
                                .size(120.0, 30.0)
                                .on_edit(|s: &mut AppState| &mut s.tunnel_form.remote_port),
                        ),
                )
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .child(
                            text_input(&s.tunnel_form.subdomain, tok::type_::BODY)
                                .key("tn-sub")
                                .label("子域名（http/https 可选）")
                                .size(260.0, 30.0)
                                .on_edit(|s: &mut AppState| &mut s.tunnel_form.subdomain),
                        )
                        .child(
                            text_input(&s.tunnel_form.secret, tok::type_::BODY)
                                .key("tn-secret")
                                .label("SecretKey（stcp/xtcp 可选）")
                                .size(260.0, 30.0)
                                .on_edit(|s: &mut AppState| &mut s.tunnel_form.secret),
                        ),
                )
                .child(
                    row()
                        .gap(8.0)
                        .child(
                            Button::new("保存")
                                .variant(ButtonVariant::Contrast)
                                .on_press(move |s: &mut AppState| {
                                    let name = s.tunnel_form.name.text.trim().to_string();
                                    if name.is_empty() {
                                        s.notice = Some("请填写隧道名称".to_string());
                                        return;
                                    }
                                    if sid.is_empty() {
                                        s.notice = Some("请先选择服务器".to_string());
                                        return;
                                    }
                                    let local_ip = {
                                        let v = s.tunnel_form.local_ip.text.trim().to_string();
                                        if v.is_empty() {
                                            "127.0.0.1".to_string()
                                        } else {
                                            v
                                        }
                                    };
                                    let local_port: u16 = s
                                        .tunnel_form
                                        .local_port
                                        .text
                                        .trim()
                                        .parse()
                                        .unwrap_or(0);
                                    if local_port == 0 {
                                        s.notice = Some("请填写本地端口".to_string());
                                        return;
                                    }
                                    let remote_port = s
                                        .tunnel_form
                                        .remote_port
                                        .text
                                        .trim()
                                        .parse::<u16>()
                                        .ok();
                                    let kind = s.tunnel_form.kind;
                                    let mut tunnel =
                                        frpc_ctl::model::Tunnel::new(name, kind, local_port);
                                    tunnel.local_ip = local_ip;
                                    tunnel.remote_port = remote_port;
                                    let sub = s.tunnel_form.subdomain.text.trim().to_string();
                                    if !sub.is_empty() {
                                        tunnel.subdomain = Some(sub);
                                    }
                                    let secret = s.tunnel_form.secret.text.trim().to_string();
                                    if !secret.is_empty() {
                                        tunnel.secret_key = Some(secret);
                                    }
                                    let mut rt =
                                        crate::state::runtime().lock().expect("runtime lock");
                                    match rt.upsert_tunnel(&sid, &tunnel) {
                                        Ok(()) => {
                                            s.notice = Some("隧道已保存（无需重启 frpc）".to_string());
                                            s.show_tunnel_form = false;
                                        }
                                        Err(e) => s.notice = Some(format!("保存失败：{e}")),
                                    }
                                })
                                .build(&kit)
                                .key("btn-save-tunnel"),
                        )
                        .child(
                            Button::new("取消")
                                .variant(ButtonVariant::Ghost)
                                .on_press(|s: &mut AppState| {
                                    s.show_tunnel_form = false;
                                })
                                .build(&kit)
                                .key("btn-cancel-tunnel"),
                        ),
                ),
        )
}

fn logs(s: &AppState) -> El {
    let _kit = Kit::neutral(true);
    let t = tok::theme(true);
    let mut c = col().w_full().gap(8.0);
    c = c.child(
        text(format!("共 {} 行", s.logs.len()))
            .font(tok::type_::LABEL)
            .color(t.text_secondary),
    );
    let mut list = col().w_full().gap(2.0);
    for line in s.logs.iter().rev().take(400).rev() {
        list = list.child(
            text(line.clone())
                .font(tok::type_::MONO_CAPTION)
                .color(t.text_secondary),
        );
    }
    c = c.child(list);
    c
}

fn log_tail(s: &AppState, n: usize) -> El {
    let _kit = Kit::neutral(true);
    let t = tok::theme(true);
    let mut list = col().w_full().gap(2.0);
    for line in s.logs.iter().rev().take(n).rev() {
        list = list.child(
            text(line.clone())
                .font(tok::type_::MONO_CAPTION)
                .color(t.text_secondary),
        );
    }
    list
}
