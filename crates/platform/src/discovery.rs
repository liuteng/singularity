//! Find candidate binaries. The bridge verifies each by starting the actual App Server.
#[cfg(any(windows, target_os = "macos", test))]
use std::path::Path;
use std::{env, path::PathBuf};

#[cfg(windows)]
mod appx;

pub fn codex_candidates() -> Vec<PathBuf> {
    // A manual selection pins the provider, even when the path is stale.
    if let Some(path) = env::var_os("LOCAL_CODEX_BIN") {
        return executable_paths([PathBuf::from(path)]);
    }

    let search = env::var_os("PATH").unwrap_or_default();
    let dirs: Vec<_> = env::split_paths(&search)
        .filter(|p| p.is_absolute())
        .collect();
    let name = if cfg!(windows) { "codex.exe" } else { "codex" };
    let mut paths: Vec<_> = dirs.iter().map(|dir| dir.join(name)).collect();

    #[cfg(target_os = "macos")]
    {
        let user = env::var_os("HOME").map(|p| PathBuf::from(p).join("Applications"));
        for dir in std::iter::once(PathBuf::from("/Applications")).chain(user) {
            paths.extend(mac_desktop(&dir));
        }
    }
    #[cfg(unix)]
    {
        paths.extend(["/opt/homebrew/bin/codex", "/usr/local/bin/codex"].map(PathBuf::from));
        if let Some(home) = env::var_os("HOME") {
            paths.push(PathBuf::from(home).join(".local/bin/codex"));
        }
    }
    #[cfg(windows)]
    {
        let local = env::var_os("LOCALAPPDATA").map(PathBuf::from);
        if let Some(dir) = &local {
            let bin = dir.join("OpenAI/Codex/bin");
            paths.extend(windows_runtimes(&bin));
            paths.push(bin.join("codex.exe"));
        }
        for package in appx::desktop_packages() {
            paths.extend(windows_resources(&package.join("app/resources")));
        }
        let programs = local.as_ref().map(|p| p.join("Programs"));
        for dir in programs
            .into_iter()
            .chain(env::var_os("ProgramFiles").map(PathBuf::from))
        {
            for app in ["Codex", "ChatGPT", "OpenAI/Codex", "OpenAI/ChatGPT"] {
                paths.extend(windows_resources(&dir.join(app).join("resources")));
            }
            paths.push(dir.join("OpenAI/Codex/bin/codex.exe"));
        }
        if let Some(home) = env::var_os("USERPROFILE") {
            paths.push(PathBuf::from(home).join(".local/bin/codex.exe"));
        }
        let npm = env::var_os("APPDATA").map(|p| PathBuf::from(p).join("npm"));
        let arch = if cfg!(target_arch = "aarch64") {
            "aarch64"
        } else {
            "x86_64"
        };
        for dir in dirs.into_iter().chain(npm) {
            paths.extend(windows_npm(&dir, arch));
        }
    }
    executable_paths(paths)
}

fn executable_paths(paths: impl IntoIterator<Item = PathBuf>) -> Vec<PathBuf> {
    let mut result = Vec::new();
    for path in paths {
        if !path.is_absolute() || result.contains(&path) {
            continue;
        }
        #[cfg(windows)]
        if !path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("exe"))
        {
            continue;
        }
        let Ok(meta) = path.metadata() else { continue };
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if meta.permissions().mode() & 0o111 == 0 {
                continue;
            }
        }
        if meta.is_file() {
            result.push(path);
        }
    }
    result
}

#[cfg(any(target_os = "macos", test))]
fn mac_desktop(applications: &Path) -> impl Iterator<Item = PathBuf> {
    ["ChatGPT.app", "Codex.app"]
        .into_iter()
        .flat_map(move |app| {
            let resources = applications.join(app).join("Contents/Resources");
            [
                "codex-cli/bin/codex",
                "codex-cli/CodexCLI.app/Contents/MacOS/codex",
                "codex",
                "bin/codex",
            ]
            .map(|path| resources.join(path))
        })
}

#[cfg(any(windows, test))]
fn windows_resources(resources: &Path) -> [PathBuf; 3] {
    ["codex-cli/bin/codex.exe", "codex.exe", "bin/codex.exe"].map(|path| resources.join(path))
}

#[cfg(any(windows, test))]
fn windows_runtimes(bin: &Path) -> Vec<PathBuf> {
    // Desktop may stage its CLI outside WindowsApps. Never run a partial .staging-* copy.
    let mut runtimes = Vec::new();
    if bin.is_absolute()
        && let Ok(entries) = std::fs::read_dir(bin)
    {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let id = name.to_string_lossy();
            if !(16..=64).contains(&id.len()) || !id.bytes().all(|c| c.is_ascii_hexdigit()) {
                continue;
            }
            let Ok(meta) = entry.metadata() else { continue };
            if meta.is_dir() {
                runtimes.push((meta.modified().ok(), entry.path().join("codex.exe")));
            }
        }
    }
    runtimes.sort_unstable_by(|a, b| b.cmp(a));
    runtimes.into_iter().map(|(_, path)| path).collect()
}

#[cfg(any(windows, test))]
fn windows_npm(dir: &Path, arch: &str) -> Vec<PathBuf> {
    // Resolve npm's native payload directly. Never execute cmd.exe or shell shims.
    let mut paths = vec![dir.join("codex.exe")];
    let pkg = dir.join("node_modules/@openai/codex");
    let suffix = if arch == "aarch64" { "arm64" } else { "x64" };
    let package = format!("node_modules/@openai/codex-win32-{suffix}");
    for base in [pkg.join(&package), dir.join(&package), pkg] {
        let root = base.join(format!("vendor/{arch}-pc-windows-msvc"));
        paths.push(root.join("bin/codex.exe"));
        paths.push(root.join("codex/codex.exe"));
    }
    paths
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn mac_desktop_layouts() {
        let apps = Path::new("/Users/测试 用户/Applications");
        let paths: Vec<_> = mac_desktop(apps).collect();
        for app in ["Codex.app", "ChatGPT.app"] {
            let root = apps.join(app).join("Contents/Resources");
            for entry in [
                "codex-cli/bin/codex",
                "codex-cli/CodexCLI.app/Contents/MacOS/codex",
                "codex",
            ] {
                assert!(paths.contains(&root.join(entry)));
            }
        }
    }

    #[test]
    fn windows_staged_and_packaged_cli() {
        let tmp = tempfile::tempdir().unwrap();
        let bin = tmp.path().join("用户 目录/OpenAI/Codex/bin");
        let runtime = bin.join("8aaf1547b825b104");
        fs::create_dir_all(&runtime).unwrap();
        fs::create_dir(bin.join(".staging-8aaf1547b825b104")).unwrap();
        fs::create_dir(bin.join("not-a-runtime")).unwrap();
        assert_eq!(windows_runtimes(&bin), [runtime.join("codex.exe")]);
        let root = tmp
            .path()
            .join("WindowsApps/OpenAI.Codex_1.0.0.0_x64__2p2nqsd0c76g0/app/resources");
        let paths = windows_resources(&root);
        assert!(paths.contains(&root.join("codex.exe")));
        assert!(paths.contains(&root.join("codex-cli/bin/codex.exe")));
    }

    #[test]
    fn windows_npm_layouts() {
        let dir = Path::new("用户 目录/npm");
        let paths = windows_npm(dir, "x86_64");
        assert!(paths.contains(&dir.join("node_modules/@openai/codex/node_modules/@openai/codex-win32-x64/vendor/x86_64-pc-windows-msvc/codex/codex.exe")));
        assert!(windows_npm(dir, "aarch64").contains(&dir.join(
            "node_modules/@openai/codex-win32-arm64/vendor/aarch64-pc-windows-msvc/bin/codex.exe"
        )));
        assert!(paths.iter().all(|p| p.ends_with("codex.exe")));
    }

    #[test]
    fn executable_paths_preserve_order_without_duplicates_or_shims() {
        let tmp = tempfile::tempdir().unwrap();
        let a = tmp.path().join("first.exe");
        let b = tmp.path().join("second.exe");
        let shim = tmp.path().join("codex.cmd");
        fs::write(&shim, "").unwrap();
        for path in [&a, &b] {
            fs::write(path, "").unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
            }
        }
        let paths = [
            PathBuf::from("relative.exe"),
            shim,
            b.clone(),
            tmp.path().to_owned(),
            a.clone(),
            b.clone(),
        ];
        assert_eq!(executable_paths(paths), [b, a]);
    }
}
