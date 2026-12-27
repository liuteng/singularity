//! The provider owns its mappings. The desktop is the only writer.
use super::*;
use anyhow::{Result, ensure};
use singularity_bridge::{MODEL_CONFIG_FILE, ModelConfig, model_routes};
use singularity_p2p::write_state;

pub(crate) struct Mappings {
    saved: ModelConfig,
    invalid: bool,
    filter: &'static str,
    editor: Option<Editor>,
}

#[derive(Clone)]
enum Edit {
    Builtin(String),
    Custom(Option<String>),
    Delete(String),
    Reset,
}

struct Editor {
    edit: Edit,
    alias: Field,
    focus: FocusHandle,
    target: String,
    error: String,
}

impl Edit {
    fn apply(
        &self,
        saved: &ModelConfig,
        id: &str,
        target: &str,
        models: &[String],
    ) -> Result<ModelConfig> {
        let mut config = saved.clone();
        if matches!(self, Self::Builtin(_) | Self::Custom(_)) {
            ensure!(models.iter().any(|m| m == target), "请选择可用的本机模型。");
        }
        match self {
            Self::Builtin(alias) => {
                if model_routes.iter().any(|r| r.0 == alias && r.2 == target) {
                    config.overrides.remove(alias);
                } else {
                    config.overrides.insert(alias.clone(), target.into());
                }
            }
            Self::Custom(old) => {
                ensure!(!id.is_empty(), "请输入 Claude 别名。");
                ensure!(!models.iter().any(|m| m == id), "别名不能与本机模型重名。");
                if let Some(old) = old {
                    config.custom.remove(old);
                }
                ensure!(!config.custom.contains_key(id), "此别名已存在。");
                config.custom.insert(id.into(), target.into());
            }
            Self::Delete(alias) => {
                config.custom.remove(alias);
            }
            Self::Reset => config = ModelConfig::default(),
        }
        config.validate()?;
        Ok(config)
    }
}

impl Mappings {
    pub(crate) fn load() -> Self {
        let config = ModelConfig::load();
        Self {
            invalid: config.is_err(),
            saved: config.unwrap_or_default(),
            filter: "全部",
            editor: None,
        }
    }
}

impl Home {
    fn edit_model(&mut self, edit: Edit, cx: &mut Context<Self>) {
        let saved = &self.mappings.saved;
        let mut alias = Field::default();
        let target = match &edit {
            Edit::Builtin(id) => saved.aliases().find(|r| r.0 == id).unwrap().2.to_owned(),
            Edit::Custom(Some(id)) => {
                alias.set(id).expect("validated alias");
                saved.custom[id].clone()
            }
            _ => String::new(),
        };
        self.mappings.editor = Some(Editor {
            edit,
            alias,
            focus: cx.focus_handle(),
            target,
            error: String::new(),
        });
        self.note.clear();
        cx.notify();
    }

    fn save_model(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = &mut self.mappings.editor else {
            return;
        };
        let updated = editor.edit.apply(
            &self.mappings.saved,
            &editor.alias.value,
            &editor.target,
            &singularity_bridge::local_models(),
        );
        let result = updated.and_then(|config| {
            write_state(MODEL_CONFIG_FILE, &serde_json::to_vec_pretty(&config)?)
                .map_err(|_| anyhow::anyhow!("无法保存模型配置，请检查数据目录权限。"))?;
            Ok(config)
        });
        match result {
            Ok(config) => {
                match editor.edit {
                    Edit::Custom(_) => self.mappings.filter = "自定义",
                    Edit::Reset => self.mappings.filter = "全部",
                    Edit::Delete(_) if config.custom.is_empty() => self.mappings.filter = "全部",
                    _ => {}
                }
                self.mappings.saved = config;
                self.mappings.invalid = false;
                self.mappings.editor = None;
                self.note = "模型配置已保存，对新请求生效。".into();
            }
            Err(e) => editor.error = e.to_string(),
        }
        cx.notify()
    }

    pub(super) fn model_page(&self, cx: &mut Context<Self>) -> Div {
        let page = &self.mappings;
        let actions = row().gap_2().flex_shrink_0().child(action(
            "models-reset",
            "恢复内置映射",
            "",
            false,
            |v, c| v.edit_model(Edit::Reset, c),
            cx,
        ));
        if page.invalid {
            return card()
                .child(text(
                    "无法读取 model-mappings.json，请修正配置文件或恢复内置映射。",
                    14.,
                    0xb43b30,
                ))
                .child(actions);
        }

        let actions = actions.child(action(
            "add-model",
            "新增映射",
            "",
            true,
            |v, c| v.edit_model(Edit::Custom(None), c),
            cx,
        ));
        let mut tabs = row().gap_1().flex_wrap().mb_3();
        for tab in [
            "全部",
            "Opus",
            "Sonnet",
            "Haiku",
            "Fable",
            "Mythos",
            "自定义",
        ] {
            let selected = page.filter == tab;
            tabs = tabs.child(
                text(tab, 13., if selected { BLUE } else { DIM })
                    .id(tab)
                    .rounded_md()
                    .px_3()
                    .py_1p5()
                    .cursor_pointer()
                    .when(selected, |d| {
                        d.bg(rgb(PALE)).font_weight(FontWeight::SEMIBOLD)
                    })
                    .hover(|d| d.bg(rgb(0xeff2ff)))
                    .on_click(cx.listener(move |v, _, _, c| {
                        v.mappings.filter = tab;
                        v.note.clear();
                        c.notify()
                    })),
            );
        }

        let mut panel = box_panel().child(
            row()
                .bg(rgb(0xf7f8fc))
                .h(px(38.))
                .px_4()
                .child(text("Claude 模型与别名", 13., DIM).flex_1())
                .child(text("本机 Codex 模型", 13., DIM).w(px(198.))),
        );
        let mut count = 0usize;
        let mappings = &page.saved;
        let published = mappings.published(&self.state.models);
        for (id, label, model) in mappings.aliases() {
            let custom = mappings.custom.contains_key(id);
            let group = if custom {
                "自定义"
            } else {
                label.split_whitespace().nth(1).unwrap()
            };
            if page.filter != "全部" && page.filter != group {
                continue;
            }
            let available = mappings.resolve(&self.state.models, id, true).is_some();
            let caption = if available && !published.iter().any(|row| row.0 == id) {
                "未列出"
            } else if custom {
                "自定义"
            } else if mappings.overrides.contains_key(id) {
                "已修改"
            } else {
                ""
            };
            let value = id.to_owned();
            let edit = if custom {
                Edit::Custom(Some(value.clone()))
            } else {
                Edit::Builtin(value.clone())
            };
            let alias = div()
                .flex_1()
                .min_w_0()
                .child(
                    row()
                        .gap_2()
                        .child(bold(label.to_owned(), 14., INK).truncate())
                        .when(!caption.is_empty(), |d| {
                            d.child(
                                text(caption, 11., BLUE)
                                    .flex_shrink_0()
                                    .px_1p5()
                                    .rounded_md()
                                    .bg(rgb(PALE)),
                            )
                        }),
                )
                .when(!custom, |d| {
                    d.child(
                        text(value, 12., DIM)
                            .font_family(crate::platform::MONO)
                            .truncate(),
                    )
                });
            panel = panel.child(
                row()
                    .id(("mapping", count))
                    .cursor_pointer()
                    .px_4()
                    .py_2()
                    .border_t_1()
                    .border_color(rgb(LINE))
                    .hover(|s| s.bg(rgb(0xf7f9ff)))
                    .child(alias)
                    .child(
                        row()
                            .w(px(198.))
                            .justify_between()
                            .child(
                                div()
                                    .min_w_0()
                                    .child(
                                        text(
                                            model.to_owned(),
                                            14.,
                                            if available { BLUE } else { DIM },
                                        )
                                        .truncate(),
                                    )
                                    .when(!available, |d| {
                                        d.child(text("本机不可用", 12., 0xb45309))
                                    }),
                            )
                            .child(icon("chevron-right", 16., DIM)),
                    )
                    .on_click(cx.listener(move |v, _, _, c| v.edit_model(edit.clone(), c))),
            );
            count += 1;
        }
        if count == 0 {
            panel = panel.child(text("还没有自定义别名，点击「新增映射」添加。", 14., DIM).p_5())
        }
        let totals = format!(
            "已列出 {} / {} · 自定义 {}",
            published.len(),
            model_routes.len(),
            mappings.custom.len()
        );
        let catalog = self.state.models.iter().map(|m| {
            text(m.clone(), 13., DIM)
                .bg(rgb(0xf5f7fc))
                .rounded_md()
                .px_2()
                .py_1()
        });
        let hint = "每个 Codex 模型只展示一个 Claude 名称，优先展示自定义别名。切换到远端后使用对方的映射。";
        div()
            .child(tip(hint))
            .child(
                section("Claude 模型映射")
                    .items_center()
                    .child(text(totals, 12., DIM).flex_1())
                    .child(actions),
            )
            .child(tabs)
            .child(panel)
            .child(section("本机模型目录"))
            .child(row().gap_2().flex_wrap().children(catalog))
    }

    pub(super) fn model_dialog(&self, window: &Window, cx: &mut Context<Self>) -> Option<Div> {
        let editor = self.mappings.editor.as_ref()?;
        let (heading, description) = match &editor.edit {
            Edit::Builtin(id) => ("修改模型映射", id.clone()),
            Edit::Custom(None) => (
                "新增映射",
                "输入 Claude 客户端使用的别名，再选择本机目标模型。".into(),
            ),
            Edit::Custom(Some(_)) => (
                "编辑自定义映射",
                "可修改别名和目标模型。改名后请同步更新客户端。".into(),
            ),
            Edit::Delete(id) => (
                "删除自定义映射",
                format!("删除 {id} 后，使用此别名的请求将无法调用。"),
            ),
            Edit::Reset => (
                "恢复内置映射",
                "将恢复 9 组内置映射，并删除全部自定义别名。".into(),
            ),
        };
        let mut dialog = card()
            .w(px(476.))
            .shadow_lg()
            .child(bold(heading, 19., INK))
            .child(text(description, 13., DIM));
        if matches!(editor.edit, Edit::Custom(_)) {
            dialog = dialog.child(
                div()
                    .id("custom-alias")
                    .cursor_text()
                    .bg(rgb(0xf8f9fd))
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(0xdce1ec))
                    .px_3()
                    .py_2()
                    .track_focus(&editor.focus)
                    .focus(|d| d.border_color(rgb(BLUE)))
                    .child(editor.alias.lines(
                        editor.focus.is_focused(window),
                        46,
                        "例如 claude-fast",
                    ))
                    .on_click(cx.listener(|v, _, w, c| {
                        if let Some(e) = &v.mappings.editor {
                            w.focus(&e.focus, c);
                        }
                        c.notify();
                    }))
                    .on_key_down(cx.listener(|v, event: &KeyDownEvent, _, cx| {
                        match event.keystroke.key.as_str() {
                            "escape" => v.mappings.editor = None,
                            "enter" => return v.save_model(cx),
                            _ => {
                                if let Some(e) = &mut v.mappings.editor {
                                    e.error = e
                                        .alias
                                        .handle(&event.keystroke, cx)
                                        .err()
                                        .map(|e| e.to_string())
                                        .unwrap_or_default();
                                }
                            }
                        }
                        cx.notify()
                    })),
            );
        }

        if !matches!(editor.edit, Edit::Delete(_) | Edit::Reset) {
            let options = &self.state.models;
            if options.is_empty() {
                dialog = dialog.child(text(
                    "暂无可用模型，请检查本机 Codex 登录状态和模型缓存。",
                    13.,
                    DIM,
                ));
            } else if options.len() > 6 {
                let current = if options.contains(&editor.target) {
                    editor.target.as_str()
                } else {
                    "请选择"
                };
                dialog = dialog.child(
                    row()
                        .child(
                            text(format!("已选  {current}"), 12., BLUE)
                                .truncate()
                                .flex_1(),
                        )
                        .child(text(
                            format!("共 {} 项，可滚动查看更多", options.len()),
                            12.,
                            DIM,
                        )),
                );
            }
            let mut choices = div()
                .id("mapping-targets")
                .overflow_y_scroll()
                .h(px(228f32.min(options.len() as f32 * 38.)))
                .flex_shrink_0();
            for (i, model) in options.iter().enumerate() {
                let selected = model == &editor.target;
                let id = model.clone();
                let recommended = matches!(
                    &editor.edit,
                    Edit::Builtin(key) if model_routes.iter().any(|r| r.0 == key && r.2 == id)
                );
                choices = choices.child(
                    row()
                        .id(("option", i))
                        .h(px(38.))
                        .px_3()
                        .rounded_md()
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(0xf1f4ff)))
                        .when(selected, |s| s.bg(rgb(PALE)))
                        .child(
                            text(model.clone(), 14., if selected { BLUE } else { INK })
                                .truncate()
                                .flex_1(),
                        )
                        .when(recommended, |d| d.child(text("内置映射", 12., DIM)))
                        .when(selected, |d| d.child(icon("circle-check", 17., BLUE)))
                        .on_click(cx.listener(move |v, _, _, c| {
                            if let Some(e) = &mut v.mappings.editor {
                                e.target = id.clone();
                                e.error.clear();
                            }
                            c.notify()
                        })),
                );
            }
            dialog = dialog.child(box_panel().p_1().child(choices));
        }
        if !editor.error.is_empty() {
            dialog = dialog.child(text(editor.error.clone(), 13., 0xb43b30))
        }
        let mut actions = row().gap_2();
        if let Edit::Custom(Some(id)) = &editor.edit {
            let id = id.clone();
            actions = actions.child(action(
                "mapping-delete",
                "删除",
                "",
                false,
                move |v, c| v.edit_model(Edit::Delete(id.clone()), c),
                cx,
            ));
        }
        let submit = match editor.edit {
            Edit::Delete(_) => "确认删除",
            Edit::Reset => "确认恢复",
            _ => "保存",
        };
        actions = actions
            .child(div().flex_1())
            .child(action(
                "mapping-cancel",
                "取消",
                "",
                false,
                |v, c| {
                    v.mappings.editor = None;
                    c.notify()
                },
                cx,
            ))
            .child(action(
                "mapping-save",
                submit,
                "",
                true,
                Self::save_model,
                cx,
            ));
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .flex()
                .items_center()
                .justify_center()
                .bg(rgba(0x151f404d))
                .child(dialog.child(actions)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{Edit, ModelConfig, model_routes};

    fn models() -> Vec<String> {
        ["local-model", model_routes[0].2]
            .map(str::to_string)
            .to_vec()
    }

    #[test]
    fn custom_alias_requires_an_explicit_local_target() {
        let list = models();
        let config = ModelConfig::default();
        let add = Edit::Custom(None);
        let added = add.apply(&config, "team", "local-model", &list).unwrap();
        for (name, target) in [
            ("", "local-model"),
            ("team", "local-model"),
            ("opus", "local-model"),
            ("local-model", "local-model"),
            ("demo", "unknown"),
            ("demo", "codex"),
            ("demo", ""),
        ] {
            assert!(add.apply(&added, name, target, &list).is_err());
        }
        let renamed = Edit::Custom(Some("team".into()))
            .apply(&added, "lab", "local-model", &list)
            .unwrap();
        assert_eq!(renamed.resolve(&list, "lab", true), Some("local-model"));
        assert!(!renamed.custom.contains_key("team"));
        let removed = Edit::Delete("lab".into())
            .apply(&renamed, "", "", &list)
            .unwrap();
        assert_eq!(removed, config);
        assert_eq!(Edit::Reset.apply(&renamed, "", "", &list).unwrap(), config);
    }

    #[test]
    fn builtin_override_can_be_restored() {
        let list = models();
        let (id, _, original) = model_routes[0];
        let config = ModelConfig::default();
        let edit = Edit::Builtin(id.into());
        let changed = edit.apply(&config, "", "local-model", &list).unwrap();
        assert_eq!(changed.resolve(&list, id, true), Some("local-model"));
        assert!(edit.apply(&changed, "", "codex", &list).is_err());
        assert_eq!(edit.apply(&changed, "", original, &list).unwrap(), config);
    }
}
