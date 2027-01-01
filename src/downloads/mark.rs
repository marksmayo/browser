//! Telling the system that a file came from the network, so that it warns before running it.
use std::path::Path;
use url::Url;

/// The address as the mark has it. What was made by a page, or is fetched privately, is from nowhere in particular.
#[cfg(any(windows, test))]
fn told(u: Option<&Url>, private: bool) -> Option<String> {
    u.filter(|u| !private && matches!(u.scheme(), "http" | "https")).map(|u| super::list::plain(u).to_string())
}

/// What the stream `Zone.Identifier` of a file says on Windows: zone 3 is the internet.
#[cfg(any(windows, test))]
fn zone(from: &Url, page: Option<&Url>, private: bool) -> String {
    let page = told(page, private).map(|p| format!("ReferrerUrl={p}\r\n")).unwrap_or_default();
    format!("[ZoneTransfer]\r\nZoneId=3\r\n{page}HostUrl={}\r\n", told(Some(from), private).unwrap_or_else(|| "about:internet".into()))
}

/// Mark a file as come from there. A disk that has no room for marks goes without.
pub fn mark(path: &Path, from: &Url, page: Option<&Url>, private: bool) {
    // What the browser made itself, or what was on the disk already, is not from the network.
    if !matches!(from.scheme(), "http" | "https" | "blob" | "data") {
        return;
    }
    #[cfg(windows)]
    {
        let mut stream = path.as_os_str().to_owned();
        stream.push(":Zone.Identifier");
        let _ = std::fs::write(stream, zone(from, page, private));
    }
    #[cfg(target_os = "macos")]
    {
        use std::ffi::{c_char, c_int, c_void, CString};
        use std::os::unix::ffi::OsStrExt;
        unsafe extern "C" {
            fn setxattr(path: *const c_char, name: *const c_char, value: *const c_void, size: usize, position: u32, options: c_int) -> c_int;
        }
        let _ = (page, private);
        let Ok(p) = CString::new(path.as_os_str().as_bytes()) else { return };
        // Flags (from a browser, not looked at yet), when, and by whom.
        let value = format!("0081;{:x};Swish;", super::now());
        unsafe { setxattr(p.as_ptr(), c"com.apple.quarantine".as_ptr(), value.as_ptr().cast(), value.len(), 0, 0) };
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    let _ = (path, page, private);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mark_says_where_a_file_is_from() {
        let u = |s: &str| Url::parse(s).unwrap();
        let (from, page) = (u("https://me:secret@a.test/x.exe"), u("https://a.test/page"));
        assert_eq!(zone(&from, Some(&page), false), "[ZoneTransfer]\r\nZoneId=3\r\nReferrerUrl=https://a.test/page\r\nHostUrl=https://a.test/x.exe\r\n");
        assert_eq!(zone(&from, Some(&page), true), "[ZoneTransfer]\r\nZoneId=3\r\nHostUrl=about:internet\r\n");
        assert_eq!(zone(&u("data:,x"), None, false), "[ZoneTransfer]\r\nZoneId=3\r\nHostUrl=about:internet\r\n");
    }
}
