#[cfg(windows)]
const SERVICE: &str = "dev.singularity.desktop";

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::*;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::*;

pub fn client_example(claude: bool, url: &str) -> String {
    let assign = |key: &str, value: &str| {
        if cfg!(windows) {
            format!("$env:{key} = '{value}'")
        } else {
            format!("export {key}={value}")
        }
    };
    let (base, key, path) = if claude {
        ("ANTHROPIC_BASE_URL", "ANTHROPIC_AUTH_TOKEN", "v1/models")
    } else {
        ("OPENAI_BASE_URL", "OPENAI_API_KEY", "models")
    };
    let curl = if cfg!(windows) { "curl.exe" } else { "curl" };
    format!(
        "{}\n{}\n{curl} -fsS {url}/{path}",
        assign(base, url),
        assign(key, "local")
    )
}

#[test]
fn client_examples_query_the_selected_provider() {
    for (claude, base, endpoint) in [
        (true, "/claude", "/claude/v1/models"),
        (false, "/openai/v1", "/openai/v1/models"),
    ] {
        let example = client_example(claude, base);
        assert!(example.ends_with(endpoint));
        assert!(!example.contains("--model"));
    }
}
