//! The system's own chooser of files, by way of a helper every system has.
//!
//! It is asked off the window's thread, and only for something the user did. What comes from a
//! page (the endings of names) goes to the helper as a value, never as a part of what it runs.

use super::{App, Chosen};
use crate::files::Ask;
use crate::tabhost::Cmd;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc::Sender;

/// Pages and pictures, which the window can show itself.
const SHOWN: [&str; 10] = ["html", "htm", "xhtml", "svg", "txt", "png", "jpg", "jpeg", "gif", "webp"];

/// What the window asks for when the user wants to open a file.
pub(super) fn to_open() -> Ask {
    Ask { ends: SHOWN.map(String::from).to_vec(), ..Ask::default() }
}

/// The ways there are to ask, the best first. Each writes the paths chosen, one to a line.
fn commands(ask: &Ask) -> Vec<Command> {
    let title = match (ask.folder, ask.many) {
        (true, _) => "Choose a folder",
        (_, true) => "Open files",
        _ => "Open file",
    };
    let named: Vec<String> = ask.ends.iter().map(|e| format!("*.{e}")).collect();
    if cfg!(windows) {
        let script = "[Console]::OutputEncoding = [Text.Encoding]::UTF8; Add-Type -AssemblyName System.Windows.Forms; \
            $f = New-Object System.Windows.Forms.Form -Property @{ TopMost = $true }; \
            if ($env:SWISH_FOLDER) { \
                $d = New-Object System.Windows.Forms.FolderBrowserDialog; $d.Description = $env:SWISH_TITLE; \
                if ($d.ShowDialog($f) -eq 'OK') { [Console]::Out.Write($d.SelectedPath) } \
            } else { \
                $d = New-Object System.Windows.Forms.OpenFileDialog; $d.Title = $env:SWISH_TITLE; \
                $d.Filter = $env:SWISH_FILTER; $d.Multiselect = [bool]$env:SWISH_MANY; \
                if ($d.ShowDialog($f) -eq 'OK') { [Console]::Out.Write($d.FileNames -join \"`n\") } \
            }";
        let mut c = Command::new("powershell");
        c.args(["-NoProfile", "-NonInteractive", "-STA", "-Command", script]);
        let yes = |b: bool| if b { "1" } else { "" };
        let filter = if named.is_empty() { "All files|*.*".to_string() } else { format!("Files asked for|{}|All files|*.*", named.join(";")) };
        c.env("SWISH_TITLE", title).env("SWISH_FILTER", filter).env("SWISH_MANY", yes(ask.many)).env("SWISH_FOLDER", yes(ask.folder));
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // No console window of its own.
            c.creation_flags(0x0800_0000);
        }
        return vec![c];
    }
    if cfg!(target_os = "macos") {
        let mut c = Command::new("osascript");
        let what = if ask.folder { "folder" } else { "file" };
        let many = if ask.many && !ask.folder { " with multiple selections allowed" } else { "" };
        // The endings come after the script, as its arguments.
        let of = if ask.ends.is_empty() || ask.folder { "" } else { " of type argv" };
        for line in ["on run argv", &format!("set got to (choose {what} with prompt \"{title}\"{of}{many}) as list"), "set out to \"\"", "repeat with f in got", "set out to out & POSIX path of f & linefeed", "end repeat", "return out", "end run"] {
            c.args(["-e", line]);
        }
        if !ask.folder {
            c.args(&ask.ends);
        }
        return vec![c];
    }
    let mut z = Command::new("zenity");
    z.args(["--file-selection", &format!("--title={title}"), "--separator=\n"]);
    let mut k = Command::new("kdialog");
    k.args(["--title", title]);
    if ask.folder {
        z.arg("--directory");
        k.arg("--getexistingdirectory");
    } else {
        if ask.many {
            z.arg("--multiple");
            k.args(["--multiple", "--separate-output"]);
        }
        k.args(["--getopenfilename", "."]);
        if !named.is_empty() {
            z.args([format!("--file-filter=Files asked for | {}", named.join(" ")), "--file-filter=All files | *".into()]);
            k.arg(format!("{}|Files asked for", named.join(" ")));
        }
    }
    vec![z, k]
}

/// The paths a helper wrote. A name may begin or end with a space, so only the ends of lines go.
fn paths(out: &[u8]) -> Vec<PathBuf> {
    String::from_utf8_lossy(out).split('\n').map(|l| l.trim_end_matches('\r')).filter(|l| !l.is_empty()).map(PathBuf::from).collect()
}

/// Ask the user. `None` if there is no way to; nothing in it if the user chose nothing.
fn choose(ask: &Ask) -> Chosen {
    // No test ever opens one.
    if cfg!(test) {
        return None;
    }
    commands(ask).into_iter().find_map(|mut c| c.stdin(Stdio::null()).stderr(Stdio::null()).output().ok()).map(|out| paths(&out.stdout))
}

impl App {
    /// Ask the user for a file and show it. The answer is taken in `files_chosen`.
    pub(super) fn open_file(&mut self) {
        if self.choosing {
            return;
        }
        self.choosing = true;
        let (tx, wake) = (self.files.0.clone(), self.wake.clone());
        let spawned = std::thread::Builder::new().name("file chooser".into()).spawn(move || {
            let _ = tx.send((None, choose(&to_open())));
            wake();
        });
        if spawned.is_err() {
            let _ = self.files.0.send((None, None));
        }
    }

    /// A page asks for files of the user's. Only the page on show in a window has one asked, and
    /// one at a time; any other is told that there are none.
    pub(super) fn page_wants(&mut self, i: usize, ask: Ask, to: Sender<Cmd>) {
        if self.choosing || i != self.active || (self.window.is_none() && !cfg!(test)) {
            let _ = to.send(Cmd::Chosen(Vec::new()));
            return;
        }
        self.choosing = true;
        let (tx, wake, back) = (self.files.0.clone(), self.wake.clone(), to.clone());
        let spawned = std::thread::Builder::new().name("file chooser".into()).spawn(move || {
            // A folder is gone through here, where nothing waits for it.
            let _ = tx.send((Some((to, ask.folder)), choose(&ask)));
            wake();
        });
        if spawned.is_err() {
            let _ = self.files.0.send((Some((back, false)), None));
        }
    }

    pub(super) fn files_chosen(&mut self) {
        while let Ok((to, chosen)) = self.files.1.try_recv() {
            self.choosing = false;
            match (to, chosen) {
                (Some((to, folder)), chosen) => {
                    if chosen.is_none() {
                        self.notice = Some(("There is nothing on this system to choose files with".into(), std::time::Instant::now()));
                    }
                    let got = chosen.unwrap_or_default();
                    if folder {
                        // A folder may have a great many files in it.
                        std::thread::spawn(move || to.send(Cmd::Chosen(got.iter().flat_map(|f| crate::files::within(f)).collect())));
                    } else {
                        let _ = to.send(Cmd::Chosen(got.into_iter().map(|p| (p, String::new())).collect()));
                    }
                }
                (None, Some(got)) => {
                    if let Some(url) = got.first().and_then(|p| url::Url::from_file_path(p).ok()) {
                        self.load(url, true);
                    }
                }
                (None, None) => {
                    self.focus_address();
                    self.status = Some("There is no file chooser here: type the path of the file as the address".to_string());
                }
            }
            self.redraw();
        }
    }

    /// Files are held over the window, or no longer. The system does not say where, and tells of
    /// each of them by itself, as it does when they are let go.
    pub(super) fn files_over(&mut self, on: bool) {
        self.dragging = on;
        if !on {
            self.tabs[self.active].remote.send(Cmd::Drag(None));
        }
    }

    /// Tell the page where the files over it are, or that they were let go. Answers whether any are still held.
    pub(super) fn files_tick(&mut self) -> bool {
        if !self.dragging && self.dropped.is_empty() {
            return false;
        }
        if let Some(at) = self.window.as_ref().and_then(|w| pointer(w)) {
            self.cursor = at;
        }
        let on_page = self.hit(self.cursor.0, self.cursor.1) == super::Hit::Page;
        let at = self.on_page();
        let files = std::mem::take(&mut self.dropped);
        if files.is_empty() {
            self.tabs[self.active].remote.send(Cmd::Drag(on_page.then_some(at)));
            return true;
        }
        self.dragging = false;
        if on_page {
            self.tabs[self.active].remote.send(Cmd::Drop(at, files));
        } else {
            self.tabs[self.active].remote.send(Cmd::Drag(None));
            self.show_dropped(files);
        }
        false
    }

    /// Files the page had no use for are shown, as they are when they are dropped on the window's own bars.
    pub(super) fn show_dropped(&mut self, files: Vec<PathBuf>) {
        if let Some(url) = files.first().and_then(|p| url::Url::from_file_path(p).ok()) {
            self.load(url, true);
        }
    }
}

/// Where in the window the pointer is, which it is not told while something is dragged over it.
#[cfg(windows)]
fn pointer(w: &winit::window::Window) -> Option<(f32, f32)> {
    #[repr(C)]
    struct Point {
        x: i32,
        y: i32,
    }
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetCursorPos(at: *mut Point) -> i32;
    }
    let mut p = Point { x: 0, y: 0 };
    // SAFETY: the structure is the one the call fills in.
    let ok = unsafe { GetCursorPos(&mut p) } != 0;
    let from = w.inner_position().ok().filter(|_| ok)?;
    Some(((p.x - from.x) as f32, (p.y - from.y) as f32))
}

#[cfg(not(windows))]
fn pointer(_w: &winit::window::Window) -> Option<(f32, f32)> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told(ask: &Ask) -> (String, String) {
        let c = commands(ask).remove(0);
        let args: Vec<_> = c.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
        let envs: Vec<_> = c.get_envs().map(|(k, v)| format!("{}={}", k.to_string_lossy(), v.unwrap_or_default().to_string_lossy())).collect();
        (args.join(" "), envs.join(" "))
    }

    #[test]
    fn what_the_helper_is_asked() {
        let one = told(&Ask::default());
        let pictures = told(&Ask { ends: vec!["png".into(), "jpg".into()], many: true, folder: false });
        let folder = told(&Ask { folder: true, ..Ask::default() });
        assert!(one != pictures && one != folder);
        if cfg!(windows) {
            assert!(one.1.contains("SWISH_FILTER=All files|*.*") && one.1.contains("SWISH_TITLE=Open file"), "{}", one.1);
            assert!(pictures.1.contains("Files asked for|*.png;*.jpg|All files|*.*") && pictures.1.contains("SWISH_MANY=1"), "{}", pictures.1);
            assert!(folder.1.contains("SWISH_FOLDER=1"), "{}", folder.1);
            // What a page asks for is no part of what is run.
            assert_eq!(one.0, pictures.0);
        }
        assert!(to_open().ends.contains(&"html".to_string()));
    }

    #[test]
    fn what_the_helper_answers() {
        assert_eq!(paths(b"C:\\a b.txt\r\nC:\\c.txt\n"), [PathBuf::from("C:\\a b.txt"), PathBuf::from("C:\\c.txt")]);
        assert!(paths(b"").is_empty() && paths(b"\r\n").is_empty());
        assert!(choose(&Ask::default()).is_none(), "no test opens one");
    }
}
