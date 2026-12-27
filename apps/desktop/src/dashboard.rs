mod devices;
pub(crate) mod mappings;
use super::*;

const INK: u32 = 0x192237;
const DIM: u32 = 0x737d90;
const PALE: u32 = 0xeff2ff;
const BLUE: u32 = 0x4054dc;
const LINE: u32 = 0xe4e8f1;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Page {
    Codex,
    Station,
    Models,
    History,
    Client,
    Settings,
}
use Page::*;
impl Page {
    fn label(self) -> &'static str {
        match self {
            Codex => "我的 Codex",
            Station => "中转站",
            Models => "模型映射",
            History => "请求记录",
            Client => "客户端接入",
            Settings => "设置",
        }
    }
    fn icon(self) -> &'static str {
        match self {
            Codex => "square-terminal",
            Station => "network",
            Models => "boxes",
            History => "activity",
            Client => "cable",
            Settings => "settings",
        }
    }
}
fn icon(name: &'static str, size: f32, color: u32) -> Svg {
    svg()
        .path(name)
        .size(px(size))
        .flex_shrink_0()
        .text_color(rgb(color))
}
fn text(t: impl Into<SharedString>, size: f32, color: u32) -> Div {
    div()
        .text_size(px(size))
        .line_height(px(size * 1.48))
        .text_color(rgb(color))
        .child(t.into())
}
fn bold(t: impl Into<SharedString>, size: f32, color: u32) -> Div {
    text(t, size, color).font_weight(FontWeight::SEMIBOLD)
}
fn action(
    id: impl Into<ElementId>,
    label: &'static str,
    symbol: &'static str,
    filled: bool,
    click: impl Fn(&mut Home, &mut Context<Home>) + 'static,
    cx: &mut Context<Home>,
) -> impl IntoElement {
    let fg = if filled { 0xffffff } else { 0x344165 };
    row()
        .id(id)
        .gap_2()
        .cursor_pointer()
        .bg(rgb(if filled { BLUE } else { 0xffffff }))
        .border_1()
        .border_color(rgb(if filled { BLUE } else { 0xdce1ec }))
        .h(px(34.))
        .px_3()
        .rounded_lg()
        .hover(move |s| s.bg(rgb(if filled { 0x3044c6 } else { 0xf5f7ff })))
        .when(!symbol.is_empty(), |d| d.child(icon(symbol, 16., fg)))
        .child(text(label, 13., fg).font_weight(FontWeight::MEDIUM))
        .on_click(cx.listener(move |v, _, _, c| click(v, c)))
}
fn link(
    id: impl Into<ElementId>,
    label: &'static str,
    symbol: &'static str,
    click: impl Fn(&mut Home, &mut Context<Home>) + 'static,
    cx: &mut Context<Home>,
) -> impl IntoElement {
    let fg = if label.is_empty() { 0x66728b } else { BLUE };
    row()
        .id(id)
        .cursor_pointer()
        .rounded_md()
        .justify_center()
        .gap_1()
        .p_1()
        .min_w(px(28.))
        .hover(|s| s.bg(rgb(PALE)))
        .when(!label.is_empty(), |d| d.child(text(label, 13., fg)))
        .child(icon(symbol, if label.is_empty() { 17. } else { 14. }, fg))
        .on_click(cx.listener(move |v, _, _, c| click(v, c)))
}
fn section(label: &'static str) -> Div {
    row()
        .mt(px(19.))
        .mb(px(10.))
        .justify_between()
        .child(bold(label, 17., INK))
}
fn box_panel() -> Div {
    div()
        .flex()
        .flex_col()
        .border_1()
        .border_color(rgb(LINE))
        .rounded(px(14.))
        .overflow_hidden()
        .flex_shrink_0()
}
fn tip(message: impl Into<SharedString>) -> Div {
    text(message, 13., 0x485988)
        .bg(rgb(0xf2f5ff))
        .rounded_lg()
        .p_3()
        .mb_3()
}

impl Home {
    fn go(&mut self, page: Page, cx: &mut Context<Self>) {
        if page != Station {
            self.code.clear();
        }
        self.confirm_leave = false;
        self.station_editor = None;
        if matches!(page, Models | Client) {
            self.mappings = mappings::Mappings::load();
        }
        self.page = page;
        if page == Station {
            self.refresh_policy(cx);
        }
        self.pending = None;
        self.help = false;
        self.diagnostics = false;
        self.note.clear();
        cx.notify()
    }
    fn nav(&self, page: Page, cx: &mut Context<Self>) -> impl IntoElement {
        let active = self.page == page;
        let shade = if active { 0x3449da } else { 0x414d63 };
        row()
            .id(page.label())
            .cursor_pointer()
            .h(px(39.))
            .gap(px(11.))
            .px_3()
            .rounded_lg()
            .when(active, |d| d.bg(rgb(0xe1e7ff)))
            .when(!active, |d| d.hover(|s| s.bg(rgb(0xeceff7))))
            .child(icon(page.icon(), 18., shade))
            .child(text(page.label(), 14., shade).font_weight(if active {
                FontWeight::SEMIBOLD
            } else {
                FontWeight::MEDIUM
            }))
            .when(page == Station, |d| {
                d.child(div().flex_1()).child(text(
                    if self.state.connected {
                        self.state.peers.len() + 1
                    } else {
                        0
                    }
                    .to_string(),
                    12.,
                    DIM,
                ))
            })
            .on_click(cx.listener(move |v, _, _, c| v.go(page, c)))
    }
    fn sidebar(&self, cx: &mut Context<Self>) -> Div {
        let username = std::env::var(crate::platform::USER).unwrap_or_else(|_| "本机".into());
        let initials = username.chars().take(2).collect::<String>().to_uppercase();
        div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .w(px(204.))
            .bg(rgb(0xf5f6fb))
            .border_r_1()
            .border_color(rgb(LINE))
            .px(px(14.))
            .py(px(18.))
            .gap_1()
            .child(
                row()
                    .gap_2()
                    .mb(px(21.))
                    .child(img(self.logo.clone()).size(px(43.)))
                    .child(bold("Singularity", 20., INK)),
            )
            .children(
                [Codex, Station, Models]
                    .into_iter()
                    .map(|p| self.nav(p, cx).into_any_element()),
            )
            .child(bold("工具", 11., 0x8992a5).mt(px(19.)).mb_1().pl_3())
            .child(self.nav(History, cx))
            .child(self.nav(Client, cx))
            .child(div().flex_1())
            .child(self.nav(Settings, cx))
            .child(
                row()
                    .border_t_1()
                    .border_color(rgb(0xdee3ee))
                    .mt_2()
                    .pt_4()
                    .px_1()
                    .gap_2()
                    .child(
                        div()
                            .size(px(36.))
                            .flex_shrink_0()
                            .rounded_full()
                            .bg(rgb(0xdce4fc))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(bold(initials, 13., BLUE)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .overflow_hidden()
                            .child(bold(username, 13., INK).truncate())
                            .child(text(crate::platform::DEVICE, 12., DIM)),
                    ),
            )
    }
    fn header(&self, cx: &mut Context<Self>) -> Div {
        let up = self.state.connected;
        row()
            .px(px(26.))
            .border_b_1()
            .border_color(rgb(LINE))
            .h(px(58.))
            .flex_shrink_0()
            .child(link(
                "side",
                "",
                "panel-left",
                |v, c| {
                    v.collapsed = !v.collapsed;
                    c.notify()
                },
                cx,
            ))
            .child(text(self.page.label(), 13., DIM))
            .child(
                text(format!("v{}", env!("CARGO_PKG_VERSION")), 11., DIM)
                    .bg(rgb(0xf1f3f8))
                    .rounded_md()
                    .px_2()
                    .py_1(),
            )
            .child(div().flex_1())
            .child(
                row()
                    .id("connection")
                    .cursor_pointer()
                    .gap_2()
                    .rounded_full()
                    .border_1()
                    .border_color(rgb(LINE))
                    .px_3()
                    .py_1()
                    .hover(|s| s.bg(rgb(PALE)))
                    .child(icon("radio", 16., if up { 0x088563 } else { DIM }))
                    .child(text(
                        if up {
                            "中转站在线"
                        } else {
                            "中转站未连接"
                        },
                        12.,
                        if up { 0x088563 } else { DIM },
                    ))
                    .on_click(cx.listener(|v, _, _, c| v.go(Station, c))),
            )
            .child(link(
                "help",
                "",
                "circle-help",
                |v, c| {
                    v.help = !v.help;
                    c.notify()
                },
                cx,
            ))
    }
    fn endpoints(&self, cx: &mut Context<Self>) -> Div {
        let mut panel = box_panel();
        for (i, (label, slug, symbol)) in [
            ("OpenAI", "openai/v1", "cable"),
            ("Claude Code", "claude", "square-terminal"),
        ]
        .into_iter()
        .enumerate()
        {
            let url = format!("http://127.0.0.1:{}/{}", self.state.port, slug);
            panel = panel.child(
                row()
                    .px_4()
                    .py(px(11.))
                    .when(i == 1, |d| d.border_t_1().border_color(rgb(LINE)))
                    .child(
                        div()
                            .size(px(35.))
                            .rounded(px(10.))
                            .bg(rgb(if i == 0 { PALE } else { 0xfff0e6 }))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(icon(symbol, 19., if i == 0 { BLUE } else { 0xbc6331 })),
                    )
                    .child(bold(label, 14., INK).w(px(106.)))
                    .child(
                        text(url.clone(), 12., 0x53607a)
                            .font_family(crate::platform::MONO)
                            .flex_1(),
                    )
                    .child(link(
                        ("copy", i),
                        "",
                        "copy",
                        move |v, c| v.copy(url.clone(), c),
                        cx,
                    ))
                    .child(link(
                        ("setup", i),
                        "配置",
                        "chevron-right",
                        move |v, c| {
                            v.claude = i == 1;
                            v.go(Client, c)
                        },
                        cx,
                    )),
            );
        }
        div()
            .child(section("固定接入地址").child(text("切换节点后无需修改客户端", 12., DIM)))
            .child(panel)
    }
    fn codex(&self, cx: &mut Context<Self>) -> Div {
        let s = &self.state;
        let ready = s.backend == "已登录";
        let started = ready || s.backend == "需要登录";
        let installed = !s.cli.is_empty();
        let sharing = !s.granted.is_empty();
        let hint = match s.backend.as_str() {
            "已登录" => "两种客户端共用一个端口、一个常驻进程，按协议隔离会话。",
            "需要登录" => "请在 Codex 桌面版登录或执行 codex login，然后重新检测。",
            "未安装 Codex" => {
                "未找到可用的 Codex。安装桌面版或 CLI 后重新检测，或切换到远端设备。"
            }
            "启动失败" => "App Server 启动失败，请检查 CLI 版本和执行权限。",
            "演示模式" => "演示模式使用模拟数据。",
            _ => "正在检测本机 Codex 和登录状态…",
        };
        let mut body = div().flex().flex_col().child(
            div()
                .relative()
                .overflow_hidden()
                .rounded(px(15.))
                .bg(linear_gradient(
                    115.,
                    linear_color_stop(rgb(0x151e3d), 0.),
                    linear_color_stop(rgb(0x34478e), 1.),
                ))
                .child(
                    div()
                        .absolute()
                        .right_0()
                        .top(px(-15.))
                        .w(px(320.))
                        .h(px(170.))
                        .child(
                            img(ImageSource::Resource(Resource::Embedded(
                                "orbit.svg".into(),
                            )))
                            .size_full(),
                        ),
                )
                .child(
                    div()
                        .relative()
                        .px(px(23.))
                        .py(px(18.))
                        .child(bold("Codex App Server", 23., 0xffffff))
                        .child(
                            text(hint, 13., 0xc9d5fd)
                                .mt_1()
                                .mb_4()
                                .max_w(relative(0.71)),
                        )
                        .child(row().child(action(
                            "diag",
                            if self.diagnostics {
                                "收起诊断"
                            } else {
                                "启动诊断"
                            },
                            "activity",
                            false,
                            |v, c| {
                                v.diagnostics = !v.diagnostics;
                                c.notify()
                            },
                            cx,
                        ))),
                ),
        );
        let mut checks = row().mt_3().gap_1();
        for (name, detail, ok) in [
            (
                "Codex CLI",
                if !s.version.is_empty() {
                    s.version.clone()
                } else if installed {
                    "已安装".into()
                } else {
                    "未检测到".into()
                },
                installed,
            ),
            (
                "App Server",
                if started {
                    "stdio · 运行中"
                } else {
                    "等待就绪"
                }
                .into(),
                started,
            ),
            (
                "ChatGPT 账户",
                if started {
                    s.backend.clone()
                } else {
                    "等待就绪".into()
                },
                ready,
            ),
            ("HTTP 网关", format!("127.0.0.1:{}", s.port), true),
        ] {
            checks = checks.child(
                row()
                    .flex_1()
                    .py_2()
                    .gap_2()
                    .child(icon(
                        if ok {
                            "circle-check"
                        } else if s.backend == "检查中" {
                            "clock-3"
                        } else {
                            "triangle-alert"
                        },
                        17.,
                        if ok { 0x168d71 } else { 0xc4821d },
                    ))
                    .child(
                        div()
                            .child(bold(name, 12., INK))
                            .child(text(detail, 11., DIM)),
                    ),
            );
        }
        body = body.child(checks);
        if self.diagnostics {
            body = body.child(
                card()
                    .mt_2()
                    .child(
                        row()
                            .justify_between()
                            .child(title("启动诊断"))
                            .child(button(
                                "check",
                                if self.checking.is_some() {
                                    "检测中…"
                                } else {
                                    "重新检测"
                                },
                                true,
                                |v, c| {
                                    v.checking = Some(v.state.checks);
                                    v.send(Cmd::Check, c)
                                },
                                cx,
                            )),
                    )
                    .child(dim(format!(
                        "Codex CLI    {}",
                        if installed {
                            &s.cli
                        } else {
                            "未找到可执行文件"
                        }
                    )))
                    .child(dim(format!(
                        "本机状态    {}    ·    检测不消耗推理额度",
                        s.backend
                    ))),
            );
        }
        body.child(section("本机共享").child(link(
            "station-sharing",
            "管理设备",
            "shield-check",
            |v, c| v.go(Station, c),
            cx,
        )))
        .child(
            box_panel().child(
                row()
                    .px_5()
                    .py_4()
                    .justify_between()
                    .child(
                        div()
                            .flex_1()
                            .child(bold(
                                if !sharing {
                                    "已暂停"
                                } else if ready && s.connected {
                                    "已开启"
                                } else {
                                    "已授权 · 暂不可用"
                                },
                                14.,
                                INK,
                            ))
                            .child(
                                text(
                                    if sharing {
                                        "暂停将撤销全部站内授权，不改变请求目标。"
                                    } else {
                                        "只向指定站内设备开放，不影响局域网设置。"
                                    },
                                    13.,
                                    DIM,
                                )
                                .mt_1(),
                            ),
                    )
                    .child(action(
                        "share",
                        if sharing {
                            "暂停共享"
                        } else {
                            "开启共享"
                        },
                        "",
                        false,
                        move |v, c| {
                            if sharing {
                                v.send(Cmd::Pause, c)
                            } else {
                                v.go(Station, c)
                            }
                        },
                        cx,
                    )),
            ),
        )
        .child(self.endpoints(cx))
    }
    fn client_page(&self, cx: &mut Context<Self>) -> Div {
        let url = format!(
            "http://127.0.0.1:{}/{}",
            self.state.port,
            if self.claude { "claude" } else { "openai/v1" }
        );
        let example = crate::platform::client_example(self.claude, &url);
        div()
            .child(
                row()
                    .mb_4()
                    .child(button(
                        "openai",
                        "OpenAI 兼容",
                        !self.claude,
                        |v, c| {
                            v.claude = false;
                            v.note.clear();
                            c.notify()
                        },
                        cx,
                    ))
                    .child(button(
                        "claude",
                        "Claude Code",
                        self.claude,
                        |v, c| {
                            v.claude = true;
                            v.note.clear();
                            c.notify()
                        },
                        cx,
                    )),
            )
            .child(tip(
                "两种协议共用当前节点。切换节点后请重新查询可用模型，并新建会话。",
            ))
            .child(
                card()
                    .child(title("Base URL"))
                    .child(row().justify_between().child(url.clone()).child(link(
                        "copy-url",
                        "复制",
                        "copy",
                        move |v, c| v.copy(url.clone(), c),
                        cx,
                    )))
                    .child(dim(if self.claude {
                        "从列表选择模型 ID，用 claude --model <ID> 启动 Claude Code。"
                    } else {
                        "每次请求必须填写 model，请使用列表中的具体模型 ID。"
                    }))
                    .child(title("终端配置与模型查询"))
                    .child(
                        text(example.clone(), 13., INK)
                            .font_family(crate::platform::MONO)
                            .bg(rgb(0xf6f8fc))
                            .p_4()
                            .rounded_md(),
                    )
                    .child(
                        row()
                            .child(button(
                                "example",
                                "复制配置",
                                true,
                                move |v, c| v.copy(example.clone(), c),
                                cx,
                            ))
                            .child(button(
                                "settings",
                                "局域网地址",
                                false,
                                |v, c| v.go(Settings, c),
                                cx,
                            )),
                    ),
            )
    }
    fn content(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let s = &self.state;
        let port = s.port;
        let mut body = div()
            .flex()
            .flex_col()
            .text_size(px(14.))
            .text_color(rgb(INK));
        if !s.error.is_empty() {
            body = body.child(text(s.error.clone(), 14., 0xb43b30).mb_3())
        }
        if s.id.is_empty() {
            return body.child(if s.error.is_empty() {
                row().child("正在启动本机网关…")
            } else {
                row()
                    .child(button(
                        "retry",
                        "重试",
                        true,
                        move |v, c| v.send(Cmd::Retry(port), c),
                        cx,
                    ))
                    .child(button(
                        "alt",
                        "尝试 18787",
                        false,
                        |v, c| v.send(Cmd::Retry(18787), c),
                        cx,
                    ))
            });
        }
        if self.help {
            body=body.child(tip("在「我的 Codex」检查登录并复制接入地址，在「中转站」授权设备或切换请求目标，在「设置」控制局域网访问。"))
        }
        if let Some(editor) = &self.station_editor {
            return body.child(editor.render(self, window, cx));
        }
        let target = if s.target == "local" {
            "本机 Codex".into()
        } else {
            s.peers
                .iter()
                .find(|p| p.id == s.target)
                .map(|p| p.name.clone())
                .unwrap_or_else(|| format!("{} · 离线", short(&s.target)))
        };
        match self.page {
            Codex => body.child(self.codex(cx)),
            Station => {
                let path = match s.path.as_str() {
                    "local" => "本机",
                    "direct" => "P2P 直连",
                    "relay" => "中继转发",
                    "connecting" => "尝试直连中…",
                    _ if !s.peers.iter().any(|p| p.id == s.target && p.access) => "不可用",
                    _ => "待请求",
                };
                body.child(tip(format!(
                    "当前请求目标    {target}    ·    {path}    双向访问需分别授权，切换只影响新请求。"
                )))
                .child(self.devices(cx))
                .child(self.endpoints(cx))
            }
            Settings => body
                .child(self.settings(cx))
                .child(section("中转站").child(link(
                    "manage",
                    "管理连接",
                    "chevron-right",
                    |v, c| v.go(Station, c),
                    cx,
                )))
                .child(card().child(self.station_summary(cx))),
            Client => body.child(self.client_page(cx)),
            History => {
                body = body.child(tip(
                    "仅在内存保留最近 30 条标准接口请求的响应状态和响应头耗时，不记录请求内容。",
                ));
                if s.recent.is_empty() {
                    body.child(dim("暂无请求记录"))
                } else {
                    body.child(card().children(s.recent.iter().map(|r| dim(r.clone()))))
                }
            }
            Models => body.child(self.model_page(cx)),
        }
    }
}
impl Render for Home {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = self.page;
        let narrow = window.viewport_size().width < px(960.);
        let mut root = div().size_full().flex().bg(white()).text_color(rgb(INK));
        if !self.collapsed {
            root = root.child(self.sidebar(cx));
        }
        let heading = row()
            .justify_between()
            .mb(px(14.))
            .child(bold(page.label(), 25., INK));
        let heading = match page {
            Models => heading,
            Station => heading.child(action(
                "shortcut",
                "客户端接入",
                "cable",
                true,
                |v, c| v.go(Client, c),
                cx,
            )),
            _ => heading.child(action(
                "shortcut",
                "切换节点",
                "arrow-left-right",
                false,
                |v, c| v.go(Station, c),
                cx,
            )),
        };
        let page_area = div()
            .id(("content", page as usize))
            .flex_1()
            .overflow_y_scroll()
            .px(px(if narrow { 18. } else { 32. }))
            .pt(px(20.))
            .pb_6()
            .child(heading)
            .child(self.content(window, cx));
        let mut main = div()
            .flex()
            .flex_col()
            .min_w_0()
            .flex_1()
            .child(self.header(cx))
            .child(page_area);
        if !self.note.is_empty() {
            main = main.child(
                text(self.note.clone(), 13., BLUE)
                    .bg(rgb(PALE))
                    .px_5()
                    .py_2(),
            );
        }
        root.child(main).children(self.model_dialog(window, cx))
    }
}
