use anyhow::{Result, ensure};
use windows_sys::Win32::{Foundation::ERROR_NOT_FOUND, Security::Credentials::*};
pub const MONO: &str = "Consolas";
pub const DEVICE: &str = if cfg!(target_arch = "aarch64") {
    "Windows · ARM64"
} else {
    "Windows · x64"
};
pub const USER: &str = "USERNAME";
pub const HOME: &str = "LOCALAPPDATA";
pub const DATA: &str = "Singularity";

fn secret(account: &str) -> Result<[u8; 32]> {
    let mut name: Vec<u16> = format!("{}/{}", super::SERVICE, account)
        .encode_utf16()
        .chain([0])
        .collect();
    let mut ptr = std::ptr::null_mut();
    // CredReadW owns the returned allocation until CredFree. Copy exactly one identity.
    if unsafe { CredReadW(name.as_ptr(), CRED_TYPE_GENERIC, 0, &mut ptr) } != 0 {
        let mut key = [0u8; 32];
        let valid = unsafe {
            let c = &*ptr;
            let valid = c.CredentialBlobSize == 32 && !c.CredentialBlob.is_null();
            if valid {
                std::ptr::copy_nonoverlapping(c.CredentialBlob, key.as_mut_ptr(), 32);
            }
            CredFree(ptr.cast());
            valid
        };
        ensure!(valid, "invalid credential");
        return Ok(key);
    }
    let err = std::io::Error::last_os_error();
    if err.raw_os_error() != Some(ERROR_NOT_FOUND as i32) {
        return Err(err.into());
    }
    let mut key = singularity_p2p::generate_secret();
    let credential = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: name.as_mut_ptr(),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        CredentialBlobSize: 32,
        CredentialBlob: key.as_mut_ptr(),
        ..Default::default()
    };
    // Both buffers outlive the synchronous write.
    if unsafe { CredWriteW(&credential, 0) } == 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(key)
}

pub fn identity(_dir: &std::path::Path) -> Result<([u8; 32], bool)> {
    Ok((secret("iroh-identity")?, false))
}
