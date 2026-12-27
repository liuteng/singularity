use super::*;
use std::{collections::BTreeMap, fs};

pub const MODEL_CONFIG_FILE: &str = "model-mappings.json";

// One compatibility name per concrete provider model. Family shortcuts use the first match.
pub const ROUTES: &[(&str, &str, &str)] = &[
    ("claude-opus-5-6", "Claude Opus 5.6", "gpt-6.3-astra"),
    ("claude-opus-5-5", "Claude Opus 5.5", "gpt-6.2-astra"),
    ("claude-sonnet-5-6", "Claude Sonnet 5.6", "gpt-6.2-sol"),
    ("claude-fable-5-2", "Claude Fable 5.2", "gpt-6.1-terra"),
    ("claude-sonnet-5-5", "Claude Sonnet 5.5", "gpt-6.1-sol"),
    ("claude-mythos-5-2", "Claude Mythos 5.2", "gpt-6-astra"),
    ("claude-sonnet-5", "Claude Sonnet 5", "gpt-6-sol"),
    ("claude-haiku-5-5", "Claude Haiku 5.5", "gpt-6-luna"),
    (
        "claude-haiku-4-5-20251001",
        "Claude Haiku 4.5",
        "gpt-5.6-luna",
    ),
];

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ModelConfig {
    pub overrides: BTreeMap<String, String>,
    pub custom: BTreeMap<String, String>,
}

fn normalize(name: &str) -> &str {
    name.trim_end_matches("[1m]").trim_end_matches("-latest")
}

pub(super) fn explicit_model(id: &str) -> bool {
    valid_id(normalize(id))
}

fn valid_id(id: &str) -> bool {
    !matches!(normalize(id), "codex" | "default" | "claude-codex")
        && id.len() <= 128
        && id.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
}

// Normalize documented shortcuts, never match an arbitrary version by family.
fn builtin(id: &str) -> Option<(&'static str, &'static str)> {
    let name = id.strip_prefix("claude-").unwrap_or(id);
    let name = match name {
        "best" => "opus",
        "haiku-4-5" => "haiku-4-5-20251001",
        other => other,
    };
    ROUTES.iter().find_map(|&(id, _, target)| {
        let (_, version) = id.split_once('-')?;
        (version == name || version.split_once('-')?.0 == name).then_some((id, target))
    })
}

impl ModelConfig {
    pub fn load() -> Result<Self> {
        let Some(dir) = std::env::var_os("SG_DIR") else {
            return Ok(Self::default());
        };
        let bytes = match fs::read(std::path::Path::new(&dir).join(MODEL_CONFIG_FILE)) {
            Ok(bytes) => bytes,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(err) => return Err(err.into()),
        };
        Self::parse(&bytes)
    }

    fn parse(bytes: &[u8]) -> Result<Self> {
        let mut data: V = serde_json::from_slice(bytes)?;
        // Older desktop files included request defaults and targets that followed them.
        // Import only concrete choices. The next save writes the current schema.
        if let Some(fields) = data.as_object_mut()
            && (fields.contains_key("codex_default") || fields.contains_key("claude_default"))
        {
            fields.remove("codex_default");
            fields.remove("claude_default");
            if let Some(overrides) = fields.get_mut("overrides").and_then(V::as_object_mut) {
                overrides
                    .retain(|id, target| target != "codex" && ROUTES.iter().any(|r| r.0 == id));
            }
            if let Some(custom) = fields.get_mut("custom").and_then(V::as_object_mut) {
                custom.retain(|_, target| target != "codex");
            }
        }
        let config: Self = serde_json::from_value(data)?;
        config.validate()?;
        Ok(config)
    }

    // Persist only differences from built-ins. A missing model cache must not erase preferences.
    pub fn validate(&self) -> Result<()> {
        for (id, target) in &self.overrides {
            ensure!(
                ROUTES.iter().any(|r| r.0 == id) && valid_id(target),
                "内置映射无效。"
            );
        }
        for (id, target) in &self.custom {
            ensure!(
                valid_id(id) && id.len() <= 64,
                "别名以字母或数字开头，仅限英文、数字、点、短横线和下划线，最多 64 个字符。"
            );
            ensure!(
                builtin(id).is_none()
                    && !id.starts_with("claude-codex-")
                    && !id.ends_with("-latest"),
                "此名称已由内置模型或快捷别名使用。"
            );
            ensure!(valid_id(target), "无效的目标模型。");
        }
        Ok(())
    }

    pub fn aliases(&self) -> impl Iterator<Item = (&str, &str, &str)> {
        ROUTES
            .iter()
            .map(|&(id, label, target)| {
                (
                    id,
                    label,
                    self.overrides.get(id).map_or(target, String::as_str),
                )
            })
            .chain(
                self.custom
                    .iter()
                    .map(|(id, target)| (id.as_str(), id.as_str(), target.as_str())),
            )
    }

    /// Publish one name per target, preferring custom names and then edited built-ins.
    /// Keep the provider's model order even when a user renames an entry.
    pub fn published(&self, list: &[String]) -> Vec<(&str, &str, &str)> {
        let mut rows: Vec<_> = self
            .aliases()
            .filter(|r| list.iter().any(|m| m == r.2))
            .collect();
        rows.sort_by_key(|r| {
            (
                !self.custom.contains_key(r.0),
                !self.overrides.contains_key(r.0),
            )
        });
        let mut seen = std::collections::BTreeSet::new();
        rows.retain(|r| seen.insert(r.2));
        rows.truncate(ROUTES.len());
        rows.sort_by_key(|r| list.iter().position(|m| m == r.2));
        rows
    }

    pub fn resolve<'a>(&self, list: &'a [String], name: &str, claude: bool) -> Option<&'a str> {
        if !explicit_model(name) {
            return None;
        }
        let target = if claude {
            let name = normalize(name);
            if let Some((id, original)) = builtin(name) {
                self.overrides.get(id).map_or(original, String::as_str)
            } else {
                self.custom.get(name)?.as_str()
            }
        } else {
            name
        };
        list.iter()
            .find(|m| m.as_str() == target)
            .map(String::as_str)
    }
}

pub fn available() -> Vec<String> {
    let home = std::env::var_os("CODEX_HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::env::home_dir().unwrap_or_default().join(".codex"));
    let data = std::fs::read(home.join("models_cache.json"))
        .ok()
        .and_then(|v| serde_json::from_slice::<V>(&v).ok())
        .unwrap_or_default();
    let mut list = Vec::new();
    for m in data["models"].as_array().into_iter().flatten() {
        if let Some(slug) = m["slug"].as_str()
            && m["visibility"] == "list"
            && valid_id(slug)
            && !list.iter().any(|s| s == slug)
        {
            list.push(slug.into());
        }
    }
    list
}
fn info(id: &str, name: &str) -> V {
    json!({"id":id,"type":"model","display_name":name,"created_at":"1970-01-01T00:00:00Z"})
}
pub fn catalog(config: &ModelConfig, path: &str, list: &[String], claude: bool) -> Http {
    let (path, query) = path.split_once('?').unwrap_or((path, ""));
    let single = path.split_once("/models/").map(|(_, s)| s);
    let data = if claude {
        config
            .published(list)
            .into_iter()
            .map(|(id, name, _)| info(id, name))
            .collect::<Vec<_>>()
    } else {
        list.iter()
            .map(|m| json!({"id":m, "object":"model", "created":0, "owned_by":"openai"}))
            .collect()
    };
    // A single lookup uses the full public catalog before pagination.
    if let Some(id) = single {
        return match data.into_iter().find(|m| m["id"] == id) {
            Some(model) => ok(model),
            None => failure(404, "Unknown model"),
        };
    }
    if !claude {
        return ok(json!({"object":"list","data":data}));
    }
    let (mut start, mut end, mut limit) = (0, data.len(), 100usize);
    for (k, v) in query.split('&').filter_map(|s| s.split_once('=')) {
        match k {
            "limit" => {
                limit = v.parse().unwrap_or(0);
                if !(1..=1000).contains(&limit) {
                    return failure(400, "Invalid limit");
                }
            }
            "before_id" | "after_id" => {
                let Some(pos) = data.iter().position(|r| r["id"] == v) else {
                    return failure(400, "Unknown cursor");
                };
                if k == "after_id" {
                    start = pos + 1
                } else {
                    end = pos
                }
            }
            _ => {}
        }
    }
    let page = &data[start.min(end)..(start + limit).min(end)];
    ok(
        json!({"data":page,"has_more":start+page.len()<end,"first_id":page.first().map(|m|&m["id"]),"last_id":page.last().map(|m|&m["id"])}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Vec<String> {
        ROUTES.iter().map(|r| r.2.to_owned()).collect()
    }

    #[test]
    fn nine_distinct_routes_and_known_shortcuts() {
        let config = ModelConfig::default();
        let list = fixture();
        assert_eq!(ROUTES.len(), 9);
        assert_eq!(config.published(&list), ROUTES);
        for &(id, _, model) in ROUTES {
            assert_eq!(config.resolve(&list, id, true), Some(model));
            assert_eq!(config.resolve(&list, model, false), Some(model));
        }
        for (name, expected) in [
            ("best", "gpt-6.3-astra"),
            ("opus[1m]", "gpt-6.3-astra"),
            ("claude-sonnet-latest", "gpt-6.2-sol"),
            ("claude-haiku-4-5", "gpt-5.6-luna"),
            ("fable", "gpt-6.1-terra"),
            ("claude-mythos-5-2", "gpt-6-astra"),
        ] {
            assert_eq!(config.resolve(&list, name, true), Some(expected));
            assert_eq!(config.resolve(&list, name, false), None);
        }
        for id in [
            "",
            " ",
            "default",
            "codex",
            "claude-codex",
            "default[1m]",
            "claude-codex-latest",
            "claude-sonnet-4-6",
            "claude-opus-4-7",
            "claude-codex-gpt-6.3-astra",
            "opus-15-9",
        ] {
            assert_eq!(config.resolve(&list, id, true), None);
            assert_eq!(config.resolve(&list, id, false), None);
        }
    }

    #[test]
    fn discovery_deduplicates_custom_and_edited_targets() {
        let mut config = ModelConfig::default();
        let mut list = fixture();
        list.reverse();
        config
            .overrides
            .insert("claude-sonnet-5-6".into(), "gpt-6.3-astra".into());
        assert_eq!(
            config.published(&list).last().unwrap().0,
            "claude-sonnet-5-6"
        );
        config
            .custom
            .insert("claude-team".into(), "gpt-6.3-astra".into());
        config
            .custom
            .insert("claude-backup".into(), "missing".into());
        config.validate().unwrap();
        let rows = config.published(&list);
        assert_eq!(rows.len(), 8);
        assert_eq!(rows[0].2, list[0]);
        assert_eq!(rows.last().unwrap().0, "claude-team");
        assert_eq!(
            config.resolve(&list, "claude-team", true),
            Some("gpt-6.3-astra")
        );
        assert_eq!(config.resolve(&list, "claude-team", false), None);
        assert_eq!(config.resolve(&list, "claude-backup", true), None);
        assert!(config.published(&[]).is_empty());
        list.extend(["new".into(), "extra".into()]);
        config.custom.insert("new-name".into(), "new".into());
        config.custom.insert("extra-name".into(), "extra".into());
        assert_eq!(config.published(&list).len(), 9);
    }

    #[test]
    fn previous_settings_keep_only_concrete_mappings() {
        let old = json!({
            "codex_default":"gpt-6.2-sol", "claude_default":"claude-opus-4-7",
            "overrides":{"claude-opus-4-7":"gpt-6.2-sol","claude-opus-5-6":"codex","claude-sonnet-5-6":"gpt-6-sol"},
            "custom":{"follow":"codex","lab":"gpt-6-sol"}
        });
        let c = ModelConfig::parse(&serde_json::to_vec(&old).unwrap()).unwrap();
        assert_eq!(
            serde_json::to_value(&c).unwrap(),
            json!({
                "overrides":{"claude-sonnet-5-6":"gpt-6-sol"},"custom":{"lab":"gpt-6-sol"}
            })
        );
        assert_eq!(c.resolve(&fixture(), "default", true), None);
        assert!(ModelConfig::parse(br#"{"custom":{"lab":"codex"}}"#).is_err());
        assert!(ModelConfig::parse(br#"{"overrides":{"claude-opus-5-6":"default"}}"#).is_err());
    }

    #[test]
    fn invalid_configuration_cannot_shadow_aliases() {
        for name in [
            "",
            "a/b",
            "claude-codex",
            "codex",
            "default",
            "opus",
            "claude-fable-5-2",
            "claude-codex-foo",
            "bad alias",
            "test-latest",
        ] {
            let mut c = ModelConfig::default();
            c.custom.insert(name.into(), "gpt-6.2-sol".into());
            assert!(c.validate().is_err(), "{name}");
        }
    }
}
