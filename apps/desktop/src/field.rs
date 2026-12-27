//! Single-line ASCII editing shared by server addresses, keys and model IDs.
use super::*;
use anyhow::{Result, ensure};
#[derive(Default)]
pub(super) struct Field {
    pub value: String,
    cursor: usize,
    pub selected: bool,
}

impl Field {
    pub fn set(&mut self, text: &str) -> Result<()> {
        let value = text.trim();
        ensure!(
            value.len() <= 260 && value.bytes().all(|c| c.is_ascii_graphic()),
            "请使用不含空格的单行英文字符，最多 260 个字符。"
        );
        self.value = value.to_owned();
        self.cursor = self.value.len();
        self.selected = false;
        Ok(())
    }

    pub fn edit(&mut self, key: &Keystroke) -> bool {
        let len = self.value.len();
        match key.key.as_str() {
            "left" => {
                self.cursor = if self.selected {
                    0
                } else {
                    self.cursor.saturating_sub(1)
                }
            }
            "right" => {
                self.cursor = if self.selected {
                    len
                } else {
                    (self.cursor + 1).min(len)
                }
            }
            "home" => self.cursor = 0,
            "end" => self.cursor = len,
            "backspace" | "delete" if self.selected => *self = Self::default(),
            "backspace" if self.cursor > 0 => {
                self.cursor -= 1;
                self.value.remove(self.cursor);
            }
            "delete" if self.cursor < len => {
                self.value.remove(self.cursor);
            }
            _ => {
                let raw = key.key_char.as_deref().unwrap_or(&key.key);
                if raw.len() != 1
                    || !raw.as_bytes()[0].is_ascii_graphic()
                    || (len >= 260 && !self.selected)
                {
                    return false;
                }
                if self.selected {
                    *self = Self::default();
                }
                self.value.insert_str(self.cursor, raw);
                self.cursor += 1;
            }
        }
        self.selected = false;
        true
    }

    pub fn handle(&mut self, k: &Keystroke, cx: &mut Context<Home>) -> Result<()> {
        if k.modifiers.secondary(cx) {
            match k.key.as_str() {
                "a" => self.selected = true,
                "c" | "x" if self.selected => {
                    cx.write_to_clipboard(ClipboardItem::new_string(self.value.clone()));
                    if k.key == "x" {
                        *self = Self::default();
                    }
                }
                "v" => self.paste(cx)?,
                _ => {}
            }
        } else if !k.modifiers.platform && !k.modifiers.control {
            self.edit(k);
        }
        Ok(())
    }

    pub fn paste(&mut self, cx: &mut Context<Home>) -> Result<()> {
        let text = cx
            .read_from_clipboard()
            .and_then(|item| item.text())
            .unwrap_or_default();
        ensure!(!text.trim().is_empty(), "剪贴板中没有文本。");
        self.set(&text)
    }

    pub fn lines(&self, focused: bool, width: usize, placeholder: &'static str) -> Div {
        let mut lines = div()
            .flex()
            .flex_col()
            .min_w_0()
            .text_size(px(13.))
            .font_family(platform::MONO);
        if self.value.is_empty() {
            return lines.text_color(rgb(0x838ea4)).child(placeholder);
        }
        for (index, chunk) in self.value.as_bytes().chunks(width).enumerate() {
            let value = std::str::from_utf8(chunk).expect("ASCII");
            let start = index * width;
            let end = start + value.len();
            let cursor = focused
                && !self.selected
                && (start..=end).contains(&self.cursor)
                && (self.cursor != end || end == self.value.len());
            let mut line = div()
                .flex()
                .items_center()
                .when(focused && self.selected, |d| d.bg(rgb(0xd7e0ff)));
            if cursor {
                let (a, b) = value.split_at(self.cursor - start);
                line = line
                    .child(a.to_owned())
                    .child(div().h(px(16.)).w(px(1.)).bg(rgb(0x4054dc)))
                    .child(b.to_owned());
            } else {
                line = line.child(value.to_owned());
            }
            lines = lines.child(line);
        }
        lines
    }
}
