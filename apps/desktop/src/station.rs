//! Local enrollment preferences, separate from the active membership.
use super::*;
use anyhow::Result;
use singularity_p2p::{
    enrollment::{JoinTarget, join_target},
    file, write_state,
};
use std::{env, fs};

const PROFILE: &str = "join-target.json";
const BUILTIN: &[u8] = br#""builtin""#;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Profile {
    Builtin,
    Environment,
    Manual(JoinTarget),
    Invalid,
}

fn has_environment() -> bool {
    env::var_os("SG_JOIN_HOST").is_some() || env::var_os("SG_JOIN_ID").is_some()
}

impl Profile {
    fn decode(bytes: &[u8]) -> Self {
        if bytes == BUILTIN {
            return Self::Builtin;
        }
        JoinTarget::from_json(bytes)
            .map(Self::Manual)
            .unwrap_or(Self::Invalid)
    }

    pub fn load() -> Self {
        match fs::read(file(PROFILE)) {
            Ok(bytes) => Self::decode(&bytes),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                if has_environment() {
                    Self::Environment
                } else {
                    Self::Builtin
                }
            }
            Err(_) => Self::Invalid,
        }
    }

    pub fn target(&self) -> Result<JoinTarget> {
        match self {
            Self::Builtin => JoinTarget::bundled(),
            Self::Manual(t) => Ok(t.clone()),
            Self::Environment => join_target()
                .map_err(|_| anyhow::anyhow!("请同时检查 SG_JOIN_HOST 和 SG_JOIN_ID。")),
            Self::Invalid => anyhow::bail!("保存的站点配置无效"),
        }
    }

    fn label(&self) -> &'static str {
        match self {
            Self::Builtin => "默认站点",
            Self::Environment => "环境变量",
            Self::Manual(_) => "自定义站点",
            Self::Invalid => "无效配置",
        }
    }

    fn save(&self) -> Result<()> {
        match self {
            Self::Manual(t) => {
                t.remember()?;
                write_state(PROFILE, &serde_json::to_vec_pretty(t)?)
            }
            Self::Builtin if has_environment() => write_state(PROFILE, BUILTIN),
            _ => match fs::remove_file(file(PROFILE)) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
                _ => Ok(()),
            },
        }
    }
}

impl Home {
    pub(super) fn station_summary(&self, cx: &mut Context<Self>) -> Div {
        let state = &self.state;
        let mut summary = div().flex().flex_col().gap_1().min_w_0().flex_1();
        let joined = !state.station.is_empty();
        if joined {
            let target = self.profile.target().ok();
            let shown = target
                .as_ref()
                .filter(|t| t.host() == state.station && t.station_id() == state.station_id)
                .map_or(state.station.as_str(), JoinTarget::entry);
            summary = summary.child(dim(format!("当前站点   {shown}")).truncate());
        }
        match self.profile.target() {
            Ok(t) => {
                let next =
                    joined && (t.host() != state.station || t.station_id() != state.station_id);
                if !joined || next {
                    let label = if next {
                        "下次加入"
                    } else {
                        self.profile.label()
                    };
                    summary = summary.child(
                        dim(format!(
                            "{label}   {}   ·   公钥 {}…",
                            t.entry(),
                            short(t.station_id())
                        ))
                        .truncate(),
                    );
                }
            }
            Err(_) => summary = summary.child(dim("站点配置无效，请手动配置或恢复默认。")),
        }
        row()
            .justify_between()
            .child(summary)
            .when(!state.joining && !state.leaving, |d| {
                d.child(button(
                    "configure-station",
                    "手动配置",
                    false,
                    |v, c| {
                        v.station_editor = Some(Editor::new(&v.profile, c));
                        v.note.clear();
                        v.pending = None;
                        v.confirm_leave = false;
                        c.notify();
                    },
                    cx,
                ))
            })
    }

    fn set_profile(&mut self, profile: Profile, cx: &mut Context<Self>) {
        if self.state.joining || self.state.leaving {
            return;
        }
        let target = match profile.target() {
            Ok(target) => target,
            Err(e) => {
                self.note = e.to_string();
                cx.notify();
                return;
            }
        };
        if profile.save().is_err() {
            self.note = "配置保存失败，请检查用户目录写入权限。".into();
            cx.notify();
            return;
        }
        if self.profile.target().ok() != Some(target) {
            // Never carry a pending invitation across a change of station or pin.
            self.code.clear();
            let _ = self.client.tx.try_send(Cmd::ClearJoinStatus);
        }
        self.profile = profile;
        self.station_editor = None;
        self.refresh_policy(cx);
        self.note = if self.state.station.is_empty() {
            "已保存站点配置，请确认后加入。"
        } else {
            "已保存下次加入的站点。当前连接未变，换站需先退出当前站点。"
        }
        .into();
        cx.notify();
    }

    pub(super) fn refresh_policy(&mut self, cx: &mut Context<Self>) {
        self.policy = Policy::default();
        if !self.state.station.is_empty() {
            return;
        }
        let Ok(target) = self.profile.target() else {
            return;
        };
        let (tx, rx) = tokio::sync::oneshot::channel();
        if self.client.tx.try_send(Cmd::Policy(target, tx)).is_err() {
            self.policy.error = Some("后台忙，请刷新重试。".into());
            return;
        }
        self.policy.checking = Some(cx.spawn(async move |this, cx| {
            let result = rx
                .await
                .unwrap_or_else(|_| Err(anyhow::anyhow!("查询已中断。")));
            let _ = this.update(cx, |v, cx| {
                v.policy.checking = None;
                match result {
                    Ok(required) => {
                        v.policy.open = !required;
                        if !required {
                            v.code.clear();
                        }
                    }
                    Err(e) => v.policy.error = Some(e.to_string()),
                }
                cx.notify();
            });
        }));
    }

    fn save_station(&mut self, cx: &mut Context<Self>) {
        if let Some(target) = self.station_editor.as_ref().and_then(|e| e.checked.clone()) {
            self.set_profile(Profile::Manual(target), cx);
        } else {
            self.check_station(true, cx);
        }
    }

    fn check_station(&mut self, save: bool, cx: &mut Context<Self>) {
        let Some(editor) = &mut self.station_editor else {
            return;
        };
        if editor.testing.is_some() {
            return;
        }
        editor.changed();
        let (tx, rx) = tokio::sync::oneshot::channel();
        if self
            .client
            .tx
            .try_send(Cmd::Probe(editor.field.value.clone(), tx))
            .is_err()
        {
            editor.message = Some(Err("后台忙，请稍后重试。".into()));
        } else {
            editor.testing = Some(cx.spawn(async move |this, cx| {
                let result = rx
                    .await
                    .unwrap_or_else(|_| Err(anyhow::anyhow!("连接测试已中断。")));
                let _ = this.update(cx, |v, cx| {
                    let old = v.profile.target().ok();
                    let Some(editor) = &mut v.station_editor else {
                        return;
                    };
                    editor.testing = None;
                    let result = result.and_then(|info| {
                        let t = &info.target;
                        let previous =
                            if v.state.station == t.host() && !v.state.station_id.is_empty() {
                                Some(v.state.station_id.clone())
                            } else if let Some(prev) = &old
                                && (prev.entry() == t.entry() || prev.host() == t.host())
                            {
                                Some(prev.station_id().to_string())
                            } else {
                                t.changed_pin()?
                            };
                        if let Some(key) = previous.filter(|key| key != t.station_id()) {
                            editor.previous = Some(key);
                        }
                        let policy = if info.require_invite {
                            "需要邀请码"
                        } else {
                            "可直接加入"
                        };
                        let label = format!(
                            "连接成功 · {policy} · 身份 {}…　未登记设备",
                            short(t.station_id())
                        );
                        editor.checked = Some(info.target);
                        Ok(label)
                    });
                    editor.message = Some(result.map_err(|e| e.to_string()));
                    if save && editor.previous.is_none() && editor.checked.is_some() {
                        v.save_station(cx);
                    }
                    cx.notify();
                });
            }));
        }
        cx.notify();
    }
}

#[derive(Default)]
pub(super) struct Policy {
    pub open: bool,
    pub checking: Option<Task<()>>,
    pub error: Option<String>,
}

pub(super) struct Editor {
    field: Field,
    focus: FocusHandle,
    checked: Option<JoinTarget>,
    previous: Option<String>,
    message: Option<Result<String, String>>,
    testing: Option<Task<()>>,
}

impl Editor {
    fn new(profile: &Profile, cx: &mut Context<Home>) -> Self {
        let mut field = Field::default();
        if let Ok(t) = profile.target()
            && t.entry().starts_with("https://")
        {
            field.set(t.entry()).expect("validated HTTPS entry");
        }
        Self {
            field,
            focus: cx.focus_handle(),
            checked: None,
            previous: None,
            message: None,
            testing: None,
        }
    }

    fn changed(&mut self) {
        self.checked = None;
        self.previous = None;
        self.message = None;
        self.testing = None;
    }

    fn key(v: &mut Home, k: &Keystroke, cx: &mut Context<Home>) {
        let Some(editor) = &mut v.station_editor else {
            return;
        };
        match k.key.as_str() {
            "escape" => v.station_editor = None,
            "enter" if editor.previous.is_none() => return v.save_station(cx),
            _ => {
                let old = editor.field.value.clone();
                if let Err(e) = editor.field.handle(k, cx) {
                    editor.changed();
                    editor.message = Some(Err(e.to_string()));
                } else if editor.field.value != old {
                    editor.changed();
                }
            }
        }
        cx.notify()
    }

    fn input(&self, w: &Window, cx: &mut Context<Home>) -> Div {
        let width = if w.viewport_size().width < px(980.) {
            32
        } else {
            64
        };
        let lines = self.field.lines(
            self.focus.is_focused(w),
            width,
            "例如 station.example.org 或 https://192.0.2.10",
        );
        let input = div()
            .id("station-field")
            .track_focus(&self.focus)
            .cursor_text()
            .flex_1()
            .min_w_0()
            .bg(rgb(0xf8f9fd))
            .rounded_md()
            .border_1()
            .border_color(rgb(0xdce1ec))
            .focus(|d| d.border_color(rgb(0x4659e8)))
            .px_3()
            .py_2()
            .child(lines)
            .on_click(cx.listener(|v, _, w, cx| {
                if let Some(editor) = &v.station_editor {
                    w.focus(&editor.focus, cx);
                }
                cx.notify()
            }))
            .on_key_down(cx.listener(|v, e: &KeyDownEvent, _, cx| Self::key(v, &e.keystroke, cx)));
        row().child(input).child(button(
            "station-paste",
            "粘贴",
            false,
            |v, c| {
                if let Some(editor) = &mut v.station_editor {
                    editor.changed();
                    if let Err(e) = editor.field.paste(c) {
                        editor.message = Some(Err(e.to_string()));
                    }
                }
                c.notify()
            },
            cx,
        ))
    }

    pub fn render(&self, home: &Home, window: &Window, cx: &mut Context<Home>) -> Div {
        let shortcuts = row()
            .when(has_environment(), |d| {
                d.child(button(
                    "env-station",
                    "使用环境配置",
                    false,
                    |v, c| v.set_profile(Profile::Environment, c),
                    cx,
                ))
            })
            .child(button(
                "reset-station",
                "恢复默认",
                false,
                |v, c| v.set_profile(Profile::Builtin, c),
                cx,
            ));
        let mut panel = card().child(
            row()
                .justify_between()
                .child(title("手动配置中转站"))
                .child(shortcuts),
        );
        if !home.state.station.is_empty() {
            panel = panel.child(dim(format!(
                "当前连接 {}。保存仅影响下次加入，切换前需退出当前站点。",
                home.state.station
            )));
        }
        panel = panel
            .child(dim("站点地址　填写 IP、域名或完整 HTTPS 地址"))
            .child(self.input(window, cx))
            .child(dim(
                "通过 HTTPS 自动获取站点公钥和加入方式。连接测试不会登记设备。",
            ));
        if let (Some(old), Some(new)) = (&self.previous, &self.checked) {
            panel = panel
                .child(
                    dim("站点公钥已变化。请向管理员核对后再确认更换。").text_color(rgb(0xb43b30)),
                )
                .child(dim(format!("原公钥  {old}")))
                .child(dim(format!("新公钥  {}", new.station_id())));
        } else if let Some(message) = &self.message {
            panel = panel.child(match message {
                Ok(msg) => dim(msg.clone()).text_color(rgb(0x16815b)),
                Err(msg) => dim(msg.clone()).text_color(rgb(0xb43b30)),
            });
        }
        panel.child(
            row()
                .justify_between()
                .child(button(
                    "test-station",
                    if self.testing.is_some() {
                        "连接中…"
                    } else {
                        "测试连接"
                    },
                    false,
                    |v, c| v.check_station(false, c),
                    cx,
                ))
                .child(
                    row()
                        .child(button(
                            "cancel-station",
                            "取消",
                            false,
                            |v, c| {
                                v.station_editor = None;
                                v.note.clear();
                                c.notify();
                            },
                            cx,
                        ))
                        .child(button(
                            "save-station",
                            if self.previous.is_some() {
                                "确认更换并保存"
                            } else {
                                "保存配置"
                            },
                            true,
                            Home::save_station,
                            cx,
                        )),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{BUILTIN, Field, JoinTarget, Keystroke, Profile};

    #[test]
    fn preferences_only_store_the_next_station() {
        let key = singularity_p2p::public_identity(singularity_p2p::generate_secret());
        let target = JoinTarget::new("127.0.0.1:4141", &key).unwrap();
        let mut data = serde_json::to_value(&target).unwrap();
        assert_eq!(
            data,
            serde_json::json!({"host":"127.0.0.1:4141","station_id":key})
        );
        assert_eq!(
            Profile::decode(&serde_json::to_vec(&data).unwrap()),
            Profile::Manual(target)
        );
        data["relay"] = "https://relay.example.org/".into();
        assert!(
            Profile::decode(&serde_json::to_vec(&data).unwrap())
                .target()
                .is_err()
        );
        assert!(Profile::decode(b"{}").target().is_err());
        assert_eq!(Profile::decode(BUILTIN), Profile::Builtin);
    }

    #[test]
    fn station_fields_handle_paste_cursor_and_replace() {
        let mut field = Field::default();
        field.set("  my.host:42\n").unwrap();
        assert_eq!(field.value, "my.host:42");
        for key in ["left", "2", "4", "right", "backspace", "2"] {
            field.edit(&Keystroke::parse(key).unwrap());
        }
        assert_eq!(field.value, "my.host:4242");
        assert!(field.set("my.host\nwrong").is_err());
        assert!(field.set(&"x".repeat(261)).is_err());
        assert_eq!(field.value, "my.host:4242");
        field.selected = true;
        field.edit(&Keystroke::parse("a").unwrap());
        assert_eq!(field.value, "a");
        field.set(&"a".repeat(65)).unwrap();
        assert_eq!(field.value.len(), 65);
    }
}
