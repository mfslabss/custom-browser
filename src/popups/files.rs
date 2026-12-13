//! File pickers (`<input type=file>`): the system's own "open file" window.
//!
//! No extra crates: each system already has a program that shows its native window, so
//! the browser starts that program and reads the chosen paths from its output.
//! Windows: PowerShell (Windows Forms OpenFileDialog), macOS: osascript, Linux: zenity,
//! or kdialog when zenity is not installed. The window is shown on a helper thread so the
//! browser keeps running while it is open.

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, channel};

/// What to ask the system window for.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Request {
    /// File name endings without the dot ("png", "pdf"). Empty: any file.
    pub extensions: Vec<String>,
    pub multiple: bool,
    pub directory: bool,
}

impl Request {
    /// Keep only plain endings; this text ends up in a command line.
    pub fn new(patterns: &[String], multiple: bool, directory: bool) -> Self {
        let extensions = patterns
            .iter()
            .map(|p| {
                p.trim()
                    .trim_start_matches("*.")
                    .trim_start_matches('.')
                    .to_owned()
            })
            .filter(|p| {
                !p.is_empty() && p.len() <= 16 && p.chars().all(|c| c.is_ascii_alphanumeric())
            })
            .collect();
        Self {
            extensions,
            multiple,
            directory,
        }
    }
}

/// Show the window on a helper thread. The answer arrives on the returned receiver:
/// `None` when the person cancelled or no window could be shown.
pub fn pick(request: Request, done: impl Fn() + Send + 'static) -> Receiver<Option<Vec<PathBuf>>> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let _ = tx.send(run(&request));
        done();
    });
    rx
}

fn lines(output: &[u8]) -> Option<Vec<PathBuf>> {
    let paths: Vec<PathBuf> = String::from_utf8_lossy(output)
        .lines()
        .map(|l| l.trim_end_matches('\r'))
        .filter(|l| !l.is_empty())
        .map(PathBuf::from)
        .collect();
    (!paths.is_empty()).then_some(paths)
}

/// Run a program; `Err` when it cannot be started, `Ok(None)` when cancelled.
fn exec(mut cmd: Command) -> Result<Option<Vec<PathBuf>>, ()> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // no console window
    }
    let out = cmd
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|_| ())?;
    Ok(if out.status.success() {
        lines(&out.stdout)
    } else {
        None
    })
}

#[cfg(windows)]
fn run(r: &Request) -> Option<Vec<PathBuf>> {
    let script = if r.directory {
        "Add-Type -AssemblyName System.Windows.Forms; \
         $d = New-Object System.Windows.Forms.FolderBrowserDialog; \
         if ($d.ShowDialog() -eq 'OK') { $d.SelectedPath }"
    } else {
        "Add-Type -AssemblyName System.Windows.Forms; \
         [Console]::OutputEncoding = [Text.Encoding]::UTF8; \
         $d = New-Object System.Windows.Forms.OpenFileDialog; \
         $d.Multiselect = ($env:CB_MULTI -eq '1'); \
         if ($env:CB_FILTER) { $d.Filter = $env:CB_FILTER + '|All files (*.*)|*.*' }; \
         $f = New-Object System.Windows.Forms.Form; $f.TopMost = $true; \
         if ($d.ShowDialog($f) -eq 'OK') { $d.FileNames }"
    };
    let globs: Vec<String> = r.extensions.iter().map(|e| format!("*.{e}")).collect();
    let filter = if globs.is_empty() {
        String::new()
    } else {
        format!("Allowed files ({0})|{0}", globs.join(";"))
    };
    let mut cmd = Command::new("powershell.exe");
    cmd.args(["-NoProfile", "-NonInteractive", "-STA", "-Command", script])
        .env("CB_FILTER", filter)
        .env("CB_MULTI", if r.multiple { "1" } else { "0" });
    exec(cmd).unwrap_or_else(|()| {
        eprintln!("files: could not start PowerShell for the file window");
        None
    })
}

#[cfg(target_os = "macos")]
fn run(r: &Request) -> Option<Vec<PathBuf>> {
    let kind = if r.directory { "folder" } else { "file" };
    let types = if r.extensions.is_empty() || r.directory {
        String::new()
    } else {
        let list: Vec<String> = r.extensions.iter().map(|e| format!("\"{e}\"")).collect();
        format!(" of type {{{}}}", list.join(", "))
    };
    let multi = if r.multiple {
        " with multiple selections allowed"
    } else {
        ""
    };
    let script = format!(
        "set fs to choose {kind}{types}{multi}\n\
         if class of fs is not list then set fs to {{fs}}\n\
         set out to \"\"\n\
         repeat with f in fs\n\
         set out to out & POSIX path of f & linefeed\n\
         end repeat\n\
         return out"
    );
    let mut cmd = Command::new("osascript");
    cmd.args(["-e", &script]);
    exec(cmd).unwrap_or_else(|()| {
        eprintln!("files: could not start osascript for the file window");
        None
    })
}

#[cfg(not(any(windows, target_os = "macos")))]
fn run(r: &Request) -> Option<Vec<PathBuf>> {
    let mut zenity = Command::new("zenity");
    zenity.args([
        "--file-selection",
        "--separator=\n",
        "--title=Choose a file",
    ]);
    if r.multiple {
        zenity.arg("--multiple");
    }
    if r.directory {
        zenity.arg("--directory");
    } else if !r.extensions.is_empty() {
        let globs: Vec<String> = r
            .extensions
            .iter()
            .map(|e| format!("*.{e} *.{}", e.to_uppercase()))
            .collect();
        zenity.arg(format!("--file-filter=Allowed files | {}", globs.join(" ")));
        zenity.arg("--file-filter=All files | *");
    }
    if let Ok(result) = exec(zenity) {
        return result;
    }
    let mut kdialog = Command::new("kdialog");
    if r.directory {
        kdialog.arg("--getexistingdirectory");
    } else {
        kdialog.arg("--getopenfilename");
        kdialog.arg(".");
        if !r.extensions.is_empty() {
            let globs: Vec<String> = r.extensions.iter().map(|e| format!("*.{e}")).collect();
            kdialog.arg(globs.join(" "));
        }
        if r.multiple {
            kdialog.args(["--multiple", "--separate-output"]);
        }
    }
    match exec(kdialog) {
        Ok(result) => result,
        Err(()) => {
            eprintln!("files: install zenity (or kdialog) so pages can ask for files");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_keeps_only_plain_endings() {
        let p = |s: &str| s.to_owned();
        let r = Request::new(
            &[p("png"), p(".PDF"), p("*.jpg"), p("a\";rm"), p("")],
            true,
            false,
        );
        assert_eq!(r.extensions, ["png", "PDF", "jpg"]);
    }

    #[test]
    fn output_lines_become_paths() {
        assert_eq!(lines(b"/a/b.txt\r\n/c d.png\n\n").unwrap().len(), 2);
        assert!(lines(b"\n").is_none());
    }
}
