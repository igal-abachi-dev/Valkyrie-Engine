//! The three things Windows does for saving: random bytes, DPAPI and a durable rename.

use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Cryptography::{
    BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom, CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData,
    CryptUnprotectData,
};
use windows_sys::Win32::Storage::FileSystem::{MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW};

pub fn random_key() -> io::Result<[u8; 32]> {
    let mut key = [0u8; 32];
    // SAFETY: the buffer is 32 bytes long, as the call is told, and outlives it.
    let status = unsafe { BCryptGenRandom(null_mut(), key.as_mut_ptr(), 32, BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
    if status != 0 {
        return Err(io::Error::other("no random bytes"));
    }
    Ok(key)
}

fn dpapi(data: &[u8], seal: bool) -> io::Result<Vec<u8>> {
    let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
    let mut output = CRYPT_INTEGER_BLOB { cbData: 0, pbData: null_mut() };
    // SAFETY: `input` points at `data`, which outlives the call and is only read. The other
    // pointers are null where the call allows it, and `output` is ours to receive the result.
    let ok = unsafe {
        if seal {
            CryptProtectData(&input, null(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut output)
        } else {
            CryptUnprotectData(&input, null_mut(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut output)
        }
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: on success Windows filled `output` with `cbData` bytes that we own.
    let result = unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize) }.to_vec();
    // SAFETY: the buffer came from the call above, which asks for `LocalFree`, and `result`
    // is a copy, so nothing points into it any more.
    unsafe { LocalFree(output.pbData.cast()) };
    Ok(result)
}

pub fn protect(data: &[u8]) -> io::Result<Vec<u8>> {
    dpapi(data, true)
}

pub fn unprotect(data: &[u8]) -> io::Result<Vec<u8>> {
    dpapi(data, false)
}

/// Renames over the destination and returns once the change is on disk. Virus scanners hold
/// new files for a moment, so a refusal is retried.
pub fn replace(from: &Path, to: &Path) -> io::Result<()> {
    let wide = |p: &Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<u16>>();
    let (from, to) = (wide(from), wide(to));
    for attempt in 0.. {
        // SAFETY: both strings are zero-terminated and alive for the whole call.
        if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH) } != 0 {
            break;
        }
        let error = io::Error::last_os_error();
        if attempt == 10 {
            return Err(error);
        }
        std::thread::sleep(std::time::Duration::from_millis(5 << attempt.min(4)));
    }
    Ok(())
}
