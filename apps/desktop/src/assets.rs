use gpui::{AssetSource, SharedString};
use std::borrow::Cow;

pub struct Artwork;
impl AssetSource for Artwork {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        let data: &'static [u8] = match path {
            "orbit.svg" => include_bytes!("../assets/orbit.svg"),
            "activity" => include_bytes!("../assets/icons/activity.svg"),
            "arrow-left-right" => include_bytes!("../assets/icons/arrow-left-right.svg"),
            "boxes" => include_bytes!("../assets/icons/boxes.svg"),
            "cable" => include_bytes!("../assets/icons/cable.svg"),
            "chevron-right" => include_bytes!("../assets/icons/chevron-right.svg"),
            "circle-check" => include_bytes!("../assets/icons/circle-check.svg"),
            "circle-help" => include_bytes!("../assets/icons/circle-help.svg"),
            "clock-3" => include_bytes!("../assets/icons/clock-3.svg"),
            "copy" => include_bytes!("../assets/icons/copy.svg"),
            "network" => include_bytes!("../assets/icons/network.svg"),
            "panel-left" => include_bytes!("../assets/icons/panel-left.svg"),
            "radio" => include_bytes!("../assets/icons/radio.svg"),
            "settings" => include_bytes!("../assets/icons/settings.svg"),
            "shield-check" => include_bytes!("../assets/icons/shield-check.svg"),
            "square-terminal" => include_bytes!("../assets/icons/square-terminal.svg"),
            "triangle-alert" => include_bytes!("../assets/icons/triangle-alert.svg"),
            _ => return Ok(None),
        };
        Ok(Some(Cow::Borrowed(data)))
    }
    fn list(&self, _: &str) -> anyhow::Result<Vec<SharedString>> {
        Ok(Vec::new())
    }
}
