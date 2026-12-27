use anyhow::{Result, ensure};
use std::{
    fs::{self, OpenOptions},
    io::{ErrorKind, Read, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
    path::Path,
};

pub const MONO: &str = "Menlo";
pub const DEVICE: &str = if cfg!(target_arch = "aarch64") {
    "Mac · Apple Silicon"
} else {
    "Mac · Intel"
};
pub const USER: &str = "USER";
pub const HOME: &str = "HOME";
pub const DATA: &str = "Library/Application Support/Singularity";

// The data directory is private and locked by prepare(). A malformed or
// inaccessible identity must never be silently replaced by a different device.
pub fn identity(dir: &Path) -> Result<([u8; 32], bool)> {
    let path = dir.join("identity");
    match OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(&path)
    {
        Ok(mut file) => {
            let meta = file.metadata()?;
            ensure!(
                meta.is_file()
                    && meta.nlink() == 1
                    && meta.uid() == fs::metadata(dir)?.uid()
                    && meta.mode() & 0o777 == 0o600
                    && meta.len() == 32,
                "invalid device identity or permissions"
            );
            let mut key = [0u8; 32];
            file.read_exact(&mut key)?;
            Ok((key, false))
        }
        Err(e) if e.kind() == ErrorKind::NotFound => {
            let mut tmp = tempfile::Builder::new()
                .prefix(".identity.")
                .tempfile_in(dir)?;
            tmp.as_file()
                .set_permissions(fs::Permissions::from_mode(0o600))?;
            let key = singularity_p2p::generate_secret();
            tmp.write_all(&key)?;
            tmp.as_file().sync_all()?;
            tmp.persist_noclobber(path)?;
            Ok((key, true))
        }
        Err(e) => Err(e.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn identity_is_private_stable_and_directory_scoped() {
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        let (key, created) = identity(a.path()).unwrap();
        assert!(created);
        let meta = fs::metadata(a.path().join("identity")).unwrap();
        assert_eq!(meta.mode() & 0o777, 0o600);
        assert_eq!(meta.len(), 32);
        let (again, created) = identity(a.path()).unwrap();
        assert!(!created && key == again);
        assert!(key != identity(b.path()).unwrap().0);
    }

    #[test]
    fn reject_invalid_or_linked_files_without_replacing_them() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let path = dir.join("identity");
        let other = dir.join("other");
        fs::write(&path, b"short").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        assert!(identity(dir).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"short");
        fs::write(&path, [1; 32]).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(identity(dir).is_err());
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        fs::rename(&path, &other).unwrap();
        symlink(&other, &path).unwrap();
        assert!(identity(dir).is_err());
        assert!(path.is_symlink());
        fs::remove_file(&path).unwrap();
        fs::hard_link(&other, &path).unwrap();
        assert!(identity(dir).is_err());
    }
}
