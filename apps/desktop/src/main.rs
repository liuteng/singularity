#![cfg_attr(windows, windows_subsystem = "windows")]
mod assets;
mod dashboard;
mod field;
use field::Field;
mod platform;
mod service;
mod station;
use dashboard::Page;
#[cfg(target_os = "macos")]
mod tray;
use gpui::{prelude::*, *};
use service::{Action as Cmd, Client, State};
const LOGO_PNG: &[u8] = include_bytes!("../../../assets/logo.png");
use std::sync::Arc;
#[cfg(target_os = "macos")]
use std::{sync::atomic::Ordering, time::Duration};

#[derive(Clone, Copy, PartialEq)]
enum PeerAction {
    Grant,
    Select,
}

impl PeerAction {
    fn available(self, state: &State, id: &str) -> bool {
        state.connected
            && !state.leaving
            && state.peers.iter().any(|p| {
                p.id == id
                    && match self {
                        Self::Grant => !singularity_p2p::allowed(&state.granted, id),
                        Self::Select => p.access && state.target != id,
                    }
            })
    }
}

struct Home {
    page: Page,
    mappings: dashboard::mappings::Mappings,
    collapsed: bool,
    diagnostics: bool,
    checking: Option<usize>,
    claude: bool,
    help: bool,
    logo: Arc<Image>,
    client: Client,
    state: State,
    pending: Option<(String, PeerAction)>,
    confirm_leave: bool,
    note: String,
    code: String,
    code_focus: FocusHandle,
    profile: station::Profile,
    policy: station::Policy,
    station_editor: Option<station::Editor>,
}
fn row() -> Div {
    div().flex().items_center().gap_3()
}
fn card() -> Div {
    div()
        .flex()
        .flex_col()
        .gap_3()
        .bg(white())
        .rounded_xl()
        .border_1()
        .border_color(rgb(0xe3e7ef))
        .p_5()
}
fn dim(s: impl Into<SharedString>) -> Div {
    div().text_sm().text_color(rgb(0x67748d)).child(s.into())
}
fn title(s: impl Into<SharedString>) -> Div {
    div()
        .font_weight(FontWeight::SEMIBOLD)
        .text_lg()
        .child(s.into())
}
fn short(s: &str) -> String {
    s.chars().take(10).collect()
}
fn button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    active: bool,
    click: impl Fn(&mut Home, &mut Context<Home>) + 'static,
    cx: &mut Context<Home>,
) -> impl IntoElement {
    div()
        .id(id)
        .cursor_pointer()
        .rounded_md()
        .px_3()
        .py_2()
        .text_sm()
        .bg(rgb(if active { 0x4659e8 } else { 0xeff2fc }))
        .text_color(if active { rgb(0xffffff) } else { rgb(0x384eb9) })
        .hover(move |s| s.bg(rgb(if active { 0x3447cb } else { 0xe2e7fc })))
        .child(label.into())
        .on_click(cx.listener(move |this, _, _, cx| click(this, cx)))
}
impl Home {
    fn send(&mut self, cmd: Cmd, cx: &mut Context<Self>) {
        self.pending = None;
        self.note = if self.client.tx.try_send(cmd).is_err() {
            "后台忙，请稍后再试".into()
        } else {
            String::new()
        };
        cx.notify();
    }
    fn copy(&mut self, s: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(s));
        self.note = "已复制".into();
        cx.notify()
    }
}
impl Home {
    fn settings(&self, cx: &mut Context<Self>) -> Div {
        let s = &self.state;
        let port = s.port;
        let lan = s.lan;
        let mut api = card().child(
            row().justify_between().child(title("API 接入")).child(
                row()
                    .child(dim(if lan {
                        "局域网免密已开启"
                    } else {
                        "仅本机免密"
                    }))
                    .child(button(
                        "lan",
                        if lan {
                            "关闭局域网"
                        } else {
                            "开启局域网"
                        },
                        false,
                        move |v, c| v.send(Cmd::Lan(!lan), c),
                        cx,
                    )),
            ),
        );
        let mut hosts = vec!["127.0.0.1".to_string()];
        if lan {
            hosts.extend(s.ips.clone());
        }
        for (i, host) in hosts.iter().enumerate() {
            let base = format!("http://{host}:{port}");
            let a = format!("{base}/openai/v1");
            let b = format!("{base}/claude");
            api = api.child(
                row()
                    .justify_between()
                    .child(
                        row()
                            .child(dim(if i == 0 { "本机" } else { "局域网" }))
                            .child(base),
                    )
                    .child(
                        row()
                            .child(button(
                                ("oa", i),
                                "复制 OpenAI 地址",
                                false,
                                move |v, c| v.copy(a.clone(), c),
                                cx,
                            ))
                            .child(button(
                                ("cl", i),
                                "复制 Claude 地址",
                                false,
                                move |v, c| v.copy(b.clone(), c),
                                cx,
                            )),
                    ),
            );
        }
        if lan {
            api = api.child(dim(
                "同网段设备可免密使用当前目标及其额度。HTTP 明文传输，请仅在可信网络开启。",
            ))
        }
        api
    }
    fn paste_code(&mut self, cx: &mut Context<Self>) {
        let raw = cx
            .read_from_clipboard()
            .and_then(|i| i.text())
            .unwrap_or_default();
        match singularity_p2p::enrollment::normalize(&raw) {
            Ok(code) => {
                self.code = code[2..].into();
                self.note.clear();
            }
            Err(_) => {
                self.code.clear();
                self.note = "请复制 SG 开头的完整邀请码。".into();
            }
        }
        cx.notify()
    }
    fn join_station(&mut self, cx: &mut Context<Self>) {
        if self.state.joining || self.station_editor.is_some() {
            return;
        }
        if self.policy.checking.is_some() || self.policy.error.is_some() {
            return;
        }
        if !self.policy.open && self.code.len() != 20 {
            self.note = "请填写完整的 5 组邀请码。".into();
            cx.notify();
            return;
        }
        let Ok(target) = self.profile.target() else {
            self.note = "请先检查中转站配置。".into();
            cx.notify();
            return;
        };
        let code = (!self.policy.open).then(|| format!("SG{}", self.code));
        self.send(Cmd::Join(target, code), cx)
    }
    fn join_card(&self, cx: &mut Context<Self>) -> Div {
        let code = self
            .code
            .as_bytes()
            .chunks(4)
            .map(|part| String::from_utf8_lossy(part))
            .collect::<Vec<_>>()
            .join("-");
        let input = div()
            .id("join-code")
            .track_focus(&self.code_focus)
            .cursor_text()
            .flex_1()
            .min_w_0()
            .bg(rgb(0xf8f9fd))
            .rounded_md()
            .border_1()
            .border_color(rgb(0xdce1ec))
            .focus(|s| s.border_color(rgb(0x4659e8)))
            .px_3()
            .py_2()
            .text_sm()
            .font_family(platform::MONO)
            .text_color(rgb(if code.is_empty() { 0x878fa3 } else { 0x192237 }))
            .child(if code.is_empty() {
                "SG-XXXX-XXXX-XXXX-XXXX-XXXX".into()
            } else {
                format!("SG-{code}")
            })
            .on_click(cx.listener(|v, _, w, c| {
                w.focus(&v.code_focus, c);
                c.notify()
            }))
            .on_key_down(cx.listener(|v, e: &KeyDownEvent, _, c| {
                if v.state.joining {
                    return;
                }
                let k = &e.keystroke;
                match k.key.as_str() {
                    "v" if k.modifiers.platform || (cfg!(windows) && k.modifiers.control) => {
                        return v.paste_code(c);
                    }
                    "enter" => return v.join_station(c),
                    "backspace" | "delete" => {
                        v.code.pop();
                    }
                    "escape" => v.code.clear(),
                    key if !k.modifiers.platform
                        && !k.modifiers.control
                        && key.len() == 1
                        && key.as_bytes()[0].is_ascii_hexdigit()
                        && v.code.len() < 20 =>
                    {
                        v.code.push_str(&key.to_ascii_uppercase())
                    }
                    _ => return,
                }
                v.note.clear();
                c.notify()
            }));
        let mut card = card()
            .child(row().justify_between().child(title("加入中转站")).when(
                !self.state.joining,
                |d| {
                    d.child(button(
                        "refresh-policy",
                        "刷新加入方式",
                        false,
                        Self::refresh_policy,
                        cx,
                    ))
                },
            ))
            .child(self.station_summary(cx));
        if self.profile.target().is_err() {
            return card;
        }
        if self.policy.checking.is_some() {
            return card.child(dim("正在获取站点的加入方式…"));
        }
        if let Some(error) = &self.policy.error {
            return card.child(dim(error.clone()).text_color(rgb(0xb43b30)));
        }
        let controls = if self.policy.open {
            row().child(dim("本站允许直接加入，无需邀请码。").flex_1())
        } else {
            row()
                .child(input)
                .child(button("paste", "粘贴", false, |v, c| v.paste_code(c), cx))
        };
        let label = if self.state.joining {
            "正在加入…"
        } else if self.policy.open {
            "直接加入"
        } else {
            "使用邀请码加入"
        };
        card = card
            .child(controls.child(button("join", label, true, Self::join_station, cx)))
            .child(dim(
                "加入后，站内成员可看到本机设备和网络地址。调用本机 Codex 仍需单独授权。",
            ));
        if !self.state.join_status.is_empty() {
            card = card.child(dim(self.state.join_status.clone()));
        }
        card
    }
    fn devices(&self, cx: &mut Context<Self>) -> Div {
        let s = &self.state;
        let local = s.target == "local";
        if s.loading_identity {
            return card()
                .child(title("正在准备中转站"))
                .child(dim("本机 HTTP 网关已启动。"));
        }
        if !s.station_error.is_empty() {
            let mut notice = card()
                .child(title("中转站暂不可用"))
                .child(dim(s.station_error.clone()))
                .child(button(
                    "retry-station",
                    "重试连接",
                    true,
                    |v, c| v.send(Cmd::RetryStation, c),
                    cx,
                ));
            if !local {
                notice = notice.child(button(
                    "local",
                    "切回本机",
                    false,
                    |v, c| v.send(Cmd::Select("local".into()), c),
                    cx,
                ));
            }
            return notice;
        }
        if s.station.is_empty() && !s.connected {
            return self.join_card(cx);
        }
        if s.leaving {
            return card().child(title("正在退出中转站")).child(dim(
                "共享已暂停，请求已切回本机。等待站点确认，网络恢复后会自动重试。",
            ));
        }
        if self.confirm_leave {
            return card()
                .child(title("退出中转站？"))
                .child(dim(
                    "将清除站内共享授权并切回本机。重新加入时按站点当前要求操作。",
                ))
                .child(dim("保留本机 Codex 登录、设备身份和局域网设置。"))
                .child(
                    row()
                        .child(button(
                            "cancel-leave",
                            "取消",
                            false,
                            |v, c| {
                                v.confirm_leave = false;
                                c.notify()
                            },
                            cx,
                        ))
                        .child(button(
                            "confirm-leave",
                            "确认退出",
                            true,
                            |v, c| {
                                v.confirm_leave = false;
                                v.send(Cmd::Leave, c)
                            },
                            cx,
                        )),
                );
        }
        let mut devices = card().child(
            row()
                .justify_between()
                .child(title(if s.connected {
                    format!("同站设备  ·  {}", s.peers.len() + 1)
                } else {
                    "中转站未连接".into()
                }))
                .child(
                    row()
                        .child(button(
                            "pause",
                            "暂停站内共享",
                            false,
                            |v, c| v.send(Cmd::Pause, c),
                            cx,
                        ))
                        .child(button(
                            "leave",
                            "退出中转站",
                            false,
                            |v, c| {
                                v.pending = None;
                                v.confirm_leave = true;
                                c.notify()
                            },
                            cx,
                        )),
                ),
        );
        devices = devices.child(self.station_summary(cx));
        let mut mine = row()
            .justify_between()
            .child(format!("本机   ·   {}", short(&s.id)));
        mine = if local {
            mine.child(dim("使用中"))
        } else {
            mine.child(button(
                "local",
                "切回本机",
                true,
                |v, c| v.send(Cmd::Select("local".into()), c),
                cx,
            ))
        };
        devices = devices.child(mine);
        if !s.peers.is_empty() {
            devices = devices.child(self.peer_table(cx));
        }
        if !s.connected {
            devices = devices.child(dim(format!(
                "正在连接 {}，若长时间未连接，请检查网络或联系管理员。",
                s.station
            )));
        } else if s.peers.is_empty() {
            devices = devices.child(dim("已连接，等待其他设备上线。"));
        }
        devices
    }
}
// Dock and menu callbacks can arrive while GPUI is still creating the window.
struct OpeningWindow;
impl Global for OpeningWindow {}

fn show(cx: &mut App, client: Client) {
    if cx.has_global::<OpeningWindow>() {
        return;
    }
    if let Some(w) = cx.windows().first().copied() {
        cx.activate(true);
        let _ = w.update(cx, |_, w, _| w.activate_window());
        return;
    }
    let bounds = Bounds::centered(None, size(px(1120.), px(780.)), cx);
    cx.set_global(OpeningWindow);
    let window = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(800.), px(560.))),
            ..Default::default()
        },
        move |w, cx| {
            w.set_window_title("Singularity");
            // HTTP can start even if AppKit stalls. Check the first callback after GPUI's
            // initial draw; macOS may suspend further frames for an occluded window.
            if std::env::var_os("SG_DEMO").is_some() {
                w.on_next_frame(|_, _| println!("Singularity window ready"));
            }
            cx.new(|cx| {
                let mut rx = client.rx.clone();
                let state = rx.borrow_and_update().clone();
                cx.spawn(async move |this, cx| {
                    while rx.changed().await.is_ok() {
                        let state = rx.borrow_and_update().clone();
                        if this
                            .update(cx, |v: &mut Home, cx| {
                                if v.checking.is_some_and(|n| state.checks != n) {
                                    v.checking = None;
                                }
                                if state.station != v.state.station {
                                    v.confirm_leave = false;
                                    v.pending = None;
                                    v.note.clear();
                                }
                                if v.pending
                                    .as_ref()
                                    .is_some_and(|(id, action)| !action.available(&state, id))
                                {
                                    v.pending = None;
                                }
                                if !state.station.is_empty() {
                                    v.code.clear();
                                }
                                let refresh = v.page == Page::Station
                                    && !v.state.station.is_empty()
                                    && state.station.is_empty();
                                v.state = state;
                                if refresh {
                                    v.refresh_policy(cx);
                                }
                                cx.notify()
                            })
                            .is_err()
                        {
                            break;
                        }
                    }
                })
                .detach();
                Home {
                    page: Page::Codex,
                    mappings: dashboard::mappings::Mappings::load(),
                    collapsed: false,
                    diagnostics: false,
                    checking: None,
                    claude: false,
                    help: false,
                    logo: Arc::new(Image::from_bytes(ImageFormat::Png, LOGO_PNG.to_vec())),
                    client,
                    state,
                    pending: None,
                    confirm_leave: false,
                    code: String::new(),
                    code_focus: cx.focus_handle(),
                    profile: station::Profile::load(),
                    policy: station::Policy::default(),
                    station_editor: None,
                    note: String::new(),
                }
            })
        },
    );
    cx.spawn(async move |cx| {
        let result = window.await;
        cx.update(|cx| {
            cx.remove_global::<OpeningWindow>();
            match result {
                Ok(_) => cx.activate(true),
                Err(err) => {
                    eprintln!("Failed to open Singularity window: {err:#}");
                    cx.quit();
                }
            }
        });
    })
    .detach();
}
actions!(singularity, [Quit, Open, Pause]);
fn main() -> anyhow::Result<()> {
    // Portable archives can be checked before touching credentials, ports or the GPU.
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--version")) {
        println!("Singularity {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    let (dir, _lock) = service::prepare()?;
    let rt = tokio::runtime::Runtime::new()?;
    let (client, task) = {
        let _guard = rt.enter();
        service::start(dir)
    };
    let tx = client.tx.clone();
    #[cfg(target_os = "macos")]
    let reopen = client.clone();
    let app = gpui_platform::application().with_assets(assets::Artwork);
    #[cfg(target_os = "macos")]
    app.on_reopen(move |cx| show(cx, reopen.clone()));
    app.run(move |cx| {
        #[cfg(target_os = "macos")]
        {
            tray::install();
            let menu = client.clone();
            let pause = client.tx.clone();
            cx.on_action(move |_: &Open, cx| show(cx, menu.clone()));
            cx.on_action(move |_: &Pause, _| {
                let _ = pause.try_send(Cmd::Pause);
            });
            cx.on_action(|_: &Quit, cx| cx.quit());
            cx.bind_keys([KeyBinding::new("cmd-q", Quit, None)]);
            cx.set_menus(vec![Menu {
                name: "Singularity".into(),
                disabled: false,
                items: vec![
                    MenuItem::action("打开窗口", Open),
                    MenuItem::action("暂停站内共享", Pause),
                    MenuItem::separator(),
                    MenuItem::action("退出 Singularity", Quit),
                ],
            }]);
        }
        show(cx, client.clone());
        #[cfg(target_os = "macos")]
        cx.spawn(async move |cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(200))
                    .await;
                if tray::OPEN.swap(false, Ordering::Acquire) {
                    cx.update(|cx| show(cx, client.clone()));
                }
            }
        })
        .detach();
    });
    rt.block_on(async {
        let _ = tx.send(Cmd::Quit).await;
        let _ = task.await;
    });
    Ok(())
}
