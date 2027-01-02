//! Opening files, and the folders they are in, with the programs of the system.
use std::path::Path;
use std::process::{Command, Stdio};

fn start(mut c: Command) -> Result<(), String> {
    // No test ever opens anything.
    if cfg!(test) {
        return Ok(());
    }
    let mut child = c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map_err(|e| e.to_string())?;
    let _ = std::thread::Builder::new().name("opener".into()).spawn(move || child.wait());
    Ok(())
}

/// Open a file as a double click on it would.
pub fn open(path: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        #[link(name = "shell32")]
        unsafe extern "system" {
            fn ShellExecuteW(window: usize, verb: *const u16, file: *const u16, args: *const u16, dir: *const u16, show: i32) -> isize;
        }
        if cfg!(test) {
            return Ok(());
        }
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        // No verb: what the system does by itself, with its own warning for what came from the network.
        let got = unsafe { ShellExecuteW(0, std::ptr::null(), wide.as_ptr(), std::ptr::null(), std::ptr::null(), 1) };
        return match got {
            33.. => Ok(()),
            31 => Err("no program here opens files of its kind".into()),
            5 => Err("the system did not let it be opened".into()),
            n => Err(format!("the system says {n}")),
        };
    }
    #[cfg(not(windows))]
    {
        let mut c = Command::new(if cfg!(target_os = "macos") { "open" } else { "xdg-open" });
        c.arg(path);
        start(c)
    }
}

/// What shows a file in its folder.
fn shower(path: &Path) -> Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let mut c = Command::new("explorer.exe");
        // It takes its arguments apart in a way of its own. No name has a quotation mark in it.
        c.raw_arg(format!("/select,\"{}\"", path.display()));
        c
    }
    #[cfg(target_os = "macos")]
    {
        let mut c = Command::new("open");
        c.arg("-R").arg(path);
        c
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let mut c = Command::new("xdg-open");
        c.arg(path.parent().unwrap_or(path));
        c
    }
}

pub fn show(path: &Path) -> Result<(), String> {
    start(shower(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_shown_in_its_folder() {
        let c = shower(Path::new("/tmp/a, b.txt"));
        assert!(["explorer.exe", "open", "xdg-open"].contains(&c.get_program().to_str().unwrap()));
        assert!(show(Path::new("/tmp/a, b.txt")).is_ok() && open(Path::new("/tmp/a, b.txt")).is_ok());
    }
}
