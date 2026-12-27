// OS-specific process and filesystem policy shared by the desktop and station.
mod discovery;
pub use discovery::codex_candidates;

use anyhow::{Result, ensure};
#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::{env, fs, path::Path};

pub fn private_dir(path: &Path, recursive: bool) -> Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(recursive);
    #[cfg(unix)]
    builder.mode(0o700);
    builder.create(path)?;
    let meta = path.symlink_metadata()?;
    ensure!(meta.is_dir(), "invalid data directory");
    #[cfg(unix)]
    ensure!(
        meta.permissions().mode() & 0o077 == 0,
        "private directory (0700) required"
    );
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // User profile directories inherit the profile ACL. Never follow junctions here.
        ensure!(
            meta.file_attributes() & 0x400 == 0,
            "reparse point not allowed"
        );
    }
    Ok(())
}

pub fn new_file(path: &Path) -> std::io::Result<fs::File> {
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    opts.mode(0o600);
    opts.open(path)
}

pub fn codex_command(path: &Path) -> tokio::process::Command {
    let mut cmd = tokio::process::Command::new(path);
    #[cfg(windows)]
    cmd.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
    codex_env(&mut cmd);
    cmd.kill_on_drop(true);
    cmd
}

fn codex_env(cmd: &mut tokio::process::Command) {
    cmd.env_clear();
    for k in [
        "HOME",
        "USER",
        "TMPDIR",
        "LANG",
        "CODEX_HOME",
        "HTTPS_PROXY",
        "HTTP_PROXY",
        "NO_PROXY",
    ] {
        if let Some(v) = env::var_os(k) {
            cmd.env(k, v);
        }
    }
    #[cfg(windows)]
    for k in [
        "USERPROFILE",
        "USERNAME",
        "APPDATA",
        "LOCALAPPDATA",
        "SystemRoot",
        "SystemDrive",
        "ProgramData",
        "ProgramFiles",
        "TEMP",
        "TMP",
        "PATH",
        "PATHEXT",
        "COMSPEC",
        "HOMEDRIVE",
        "HOMEPATH",
    ] {
        if let Some(v) = env::var_os(k) {
            cmd.env(k, v);
        }
    }
    #[cfg(unix)]
    cmd.env(
        "PATH",
        format!(
            "{}:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin",
            env::var("PATH").unwrap_or_default()
        ),
    );
}
