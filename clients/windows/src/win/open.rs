//! `open "name"` on Windows: apps from the Start menu's shortcuts, folders in
//! File Explorer and links in the default browser or mail app, through
//! `ShellExecuteW` (the shell's own rules apply). Resolution is the shared
//! [`freefall_client_core::open`] (the Mac app's OpenTarget rules).
//!
//! Not run on a real Windows desktop yet: compile-checked only.

use std::path::{Path, PathBuf};

use freefall_client_core::backend::Opener;
use freefall_client_core::open::{self, InstalledApp, OpenTarget};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{SW_SHOWNOACTIVATE, SW_SHOWNORMAL};
use windows::core::{HSTRING, PCWSTR, w};

pub struct WinOpener {
    home: PathBuf,
    apps: Vec<InstalledApp>,
}

impl WinOpener {
    pub fn new() -> Self {
        let home = std::env::var_os("USERPROFILE")
            .map(PathBuf::from)
            .unwrap_or_else(|| "C:\\".into());
        let mut dirs = Vec::new();
        if let Some(a) = std::env::var_os("APPDATA") {
            dirs.push(PathBuf::from(a).join("Microsoft\\Windows\\Start Menu\\Programs"));
        }
        if let Some(p) = std::env::var_os("ProgramData") {
            dirs.push(PathBuf::from(p).join("Microsoft\\Windows\\Start Menu\\Programs"));
        }
        let mut apps = Vec::new();
        for d in dirs {
            collect(&d, 0, &mut apps);
        }
        WinOpener { home, apps }
    }
}

impl Default for WinOpener {
    fn default() -> Self {
        Self::new()
    }
}

/// Start-menu shortcuts (`*.lnk`), named by their file name, two folders deep.
fn collect(dir: &Path, depth: u32, out: &mut Vec<InstalledApp>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let path = e.path();
        if path.is_dir() && depth < 2 {
            collect(&path, depth + 1, out);
        } else if path.extension().is_some_and(|x| x.eq_ignore_ascii_case("lnk"))
            && let Some(stem) = path.file_stem().map(|s| s.to_string_lossy().into_owned())
            && !stem.to_lowercase().contains("uninstall")
            && !out.iter().any(|a| a.name.eq_ignore_ascii_case(&stem))
        {
            out.push(InstalledApp {
                name: stem,
                aliases: Vec::new(),
                launch: path,
            });
        }
    }
}

impl Opener for WinOpener {
    fn available(&self) -> bool {
        true
    }

    fn resolve(&self, name: &str) -> Result<OpenTarget, String> {
        open::resolve(name, &self.home, &|p: &Path| p.is_dir(), &self.apps).map_err(String::from)
    }

    fn open(&mut self, target: &OpenTarget, activate: bool) -> Result<&'static str, String> {
        let what = match target {
            OpenTarget::App { launch, .. } => launch.to_string_lossy().into_owned(),
            OpenTarget::Folder(p) => p.to_string_lossy().into_owned(),
            OpenTarget::Link(url) => url.clone(),
        };
        let show = if activate { SW_SHOWNORMAL } else { SW_SHOWNOACTIVATE };
        let file = HSTRING::from(what);
        // SAFETY: every pointer is a valid NUL-terminated wide string for the call.
        let h = unsafe { ShellExecuteW(None, w!("open"), &file, PCWSTR::null(), PCWSTR::null(), show) };
        // ShellExecuteW returns a value greater than 32 on success.
        if h.0 as isize > 32 {
            Ok("shell-execute")
        } else {
            Err("open_failed".into())
        }
    }
}
