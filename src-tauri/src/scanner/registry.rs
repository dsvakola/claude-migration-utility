//! Small read-only helpers over the Windows registry.

use windows::Win32::Foundation::{ERROR_NO_MORE_ITEMS, ERROR_SUCCESS};
use windows::Win32::System::Registry::{
    HKEY, KEY_READ, REG_EXPAND_SZ, REG_SZ, REG_VALUE_TYPE, RegCloseKey, RegEnumValueW,
    RegOpenKeyExW, RegQueryValueExW,
};
use windows::core::PCWSTR;

pub use windows::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn from_wide(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: the handle was opened by RegOpenKeyExW and is closed once.
        unsafe {
            let _ = RegCloseKey(self.0);
        }
    }
}

fn open(root: HKEY, subkey: &str) -> Option<Key> {
    let sub = wide(subkey);
    let mut out = HKEY::default();
    // SAFETY: `sub` is a valid null-terminated UTF-16 string that outlives the call,
    // and `out` is a valid pointer to an HKEY.
    let rc = unsafe { RegOpenKeyExW(root, PCWSTR(sub.as_ptr()), None, KEY_READ, &mut out) };
    (rc == ERROR_SUCCESS).then_some(Key(out))
}

fn is_text(t: REG_VALUE_TYPE) -> bool {
    t == REG_SZ || t == REG_EXPAND_SZ
}

/// Reads one string value, or None when it is missing or not text.
pub fn read_string(root: HKEY, subkey: &str, value: &str) -> Option<String> {
    let key = open(root, subkey)?;
    let name = wide(value);
    let mut kind = REG_VALUE_TYPE::default();
    let mut size: u32 = 0;
    // SAFETY: querying the size only; all pointers are valid for the call.
    let rc = unsafe {
        RegQueryValueExW(
            key.0,
            PCWSTR(name.as_ptr()),
            None,
            Some(&mut kind),
            None,
            Some(&mut size),
        )
    };
    if rc != ERROR_SUCCESS || !is_text(kind) {
        return None;
    }
    let mut buf = vec![0u16; (size as usize).div_ceil(2) + 1];
    let mut bytes = u32::try_from(buf.len() * 2).ok()?;
    // SAFETY: `buf` has room for `bytes` bytes.
    let rc = unsafe {
        RegQueryValueExW(
            key.0,
            PCWSTR(name.as_ptr()),
            None,
            Some(&mut kind),
            Some(buf.as_mut_ptr().cast()),
            Some(&mut bytes),
        )
    };
    (rc == ERROR_SUCCESS).then(|| from_wide(&buf))
}

/// All text values of a key as (name, value) pairs.
pub fn string_values(root: HKEY, subkey: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let Some(key) = open(root, subkey) else {
        return out;
    };
    let mut index = 0u32;
    loop {
        let mut name = vec![0u16; 16_384];
        let mut name_len = u32::try_from(name.len()).unwrap_or(0);
        let mut data = vec![0u16; 16_384];
        let mut data_len = u32::try_from(data.len() * 2).unwrap_or(0);
        let mut kind = 0u32;
        // SAFETY: the buffers are sized as reported in the length arguments.
        let rc = unsafe {
            RegEnumValueW(
                key.0,
                index,
                Some(windows::core::PWSTR(name.as_mut_ptr())),
                &mut name_len,
                None,
                Some(&mut kind),
                Some(data.as_mut_ptr().cast()),
                Some(&mut data_len),
            )
        };
        if rc == ERROR_NO_MORE_ITEMS {
            break;
        }
        index += 1;
        if rc != ERROR_SUCCESS || !is_text(REG_VALUE_TYPE(kind)) {
            continue;
        }
        name.truncate(name_len as usize);
        out.push((String::from_utf16_lossy(&name), from_wide(&data)));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_value_every_windows_pc_has() {
        let v = read_string(
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\Microsoft\Windows NT\CurrentVersion",
            "ProductName",
        );
        assert!(v.is_some_and(|s| s.contains("Windows")));
    }

    #[test]
    fn missing_key_gives_nothing() {
        assert!(read_string(HKEY_CURRENT_USER, r"Software\NoSuchKey\Really", "x").is_none());
        assert!(string_values(HKEY_CURRENT_USER, r"Software\NoSuchKey\Really").is_empty());
    }
}
