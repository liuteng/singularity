//! Resolve the current user's MSIX install locations, including non-system drives.
use std::{ffi::OsString, os::windows::ffi::OsStringExt, path::PathBuf, ptr::null_mut};
use windows_sys::Win32::{
    Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS},
    Storage::Packaging::Appx::{
        FindPackagesByPackageFamily, GetPackagePathByFullName, PACKAGE_FILTER_HEAD,
    },
};

pub(super) fn desktop_packages() -> Vec<PathBuf> {
    [
        "OpenAI.Codex_2p2nqsd0c76g0",
        "OpenAI.ChatGPT-Desktop_2p2nqsd0c76g0",
    ]
    .into_iter()
    .flat_map(package_dirs)
    .collect()
}

fn package_dirs(family: &str) -> Vec<PathBuf> {
    let family: Vec<u16> = family.encode_utf16().chain([0]).collect();
    let (mut count, mut len) = (0, 0);
    // SAFETY: The first call sizes both outputs. The second fills the pointer
    // array with NUL-terminated names backed by 'buffer', kept alive below.
    unsafe {
        if FindPackagesByPackageFamily(
            family.as_ptr(),
            PACKAGE_FILTER_HEAD,
            &mut count,
            null_mut(),
            &mut len,
            null_mut(),
            null_mut(),
        ) != ERROR_INSUFFICIENT_BUFFER
            || count == 0
            || len == 0
        {
            return Vec::new();
        }
        let mut names = vec![null_mut(); count as usize];
        let mut buffer = vec![0u16; len as usize];
        if FindPackagesByPackageFamily(
            family.as_ptr(),
            PACKAGE_FILTER_HEAD,
            &mut count,
            names.as_mut_ptr(),
            &mut len,
            buffer.as_mut_ptr(),
            null_mut(),
        ) != ERROR_SUCCESS
        {
            return Vec::new();
        }
        let mut dirs = Vec::new();
        for name in names.into_iter().take(count as usize) {
            let mut size = 0;
            if GetPackagePathByFullName(name, &mut size, null_mut()) != ERROR_INSUFFICIENT_BUFFER {
                continue;
            }
            let mut path = vec![0u16; size as usize];
            if GetPackagePathByFullName(name, &mut size, path.as_mut_ptr()) == ERROR_SUCCESS
                && let Some(end) = path.iter().position(|c| *c == 0)
            {
                dirs.push(PathBuf::from(OsString::from_wide(&path[..end])));
            }
        }
        dirs
    }
}
