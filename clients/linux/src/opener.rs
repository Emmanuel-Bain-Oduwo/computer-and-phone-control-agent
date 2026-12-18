//! `open "name"` on Linux: apps from the menu's `.desktop` files, folders in
//! the file manager and links in the default browser or mail app.
//!
//! Apps launch through `gio launch` (or `gtk-launch`, `kioclient exec`), so
//! the desktop's own rules apply (startup notification, the app's Exec line,
//! DBus activation). Folders and links go through `xdg-open`, which never
//! runs a program for a folder: the file manager opens it. Nothing runs
//! through a shell, and every child is reaped on its own thread.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use freefall_client_core::backend::Opener;
use freefall_client_core::open::{self, InstalledApp, OpenTarget};

pub struct LinuxOpener {
    home: PathBuf,
    apps: Vec<InstalledApp>,
}

impl LinuxOpener {
    /// Reads the menu once: the user's apps first, so a user override of a
    /// system `.desktop` file wins (same id, first one kept).
    pub fn new() -> Self {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| "/".into());
        LinuxOpener {
            apps: installed_apps(&application_dirs(&home)),
            home,
        }
    }
}

impl Default for LinuxOpener {
    fn default() -> Self {
        Self::new()
    }
}

impl Opener for LinuxOpener {
    fn available(&self) -> bool {
        true
    }

    fn resolve(&self, name: &str) -> Result<OpenTarget, String> {
        open::resolve(name, &self.home, &|p: &Path| p.is_dir(), &self.apps).map_err(String::from)
    }

    fn open(&mut self, target: &OpenTarget, _activate: bool) -> Result<&'static str, String> {
        // X11 and Wayland compositors decide focus themselves (focus-stealing
        // prevention); there is no portable "open in the background".
        match target {
            OpenTarget::App { launch, .. } => {
                let path = launch.to_string_lossy().into_owned();
                let id = launch
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let attempts: [(&str, Vec<&str>); 3] = [
                    ("gio", vec!["launch", path.as_str()]),
                    ("gtk-launch", vec![id.trim_end_matches(".desktop")]),
                    ("kioclient", vec!["exec", path.as_str()]),
                ];
                for (program, args) in attempts {
                    if spawn(program, &args).is_ok() {
                        return Ok("xdg-launch");
                    }
                }
                Err("open_failed".into())
            }
            OpenTarget::Folder(path) => spawn("xdg-open", &[&path.to_string_lossy()]).map(|_| "xdg-open"),
            OpenTarget::Link(url) => spawn("xdg-open", &[url]).map(|_| "xdg-open"),
        }
    }
}

/// Start `program` detached from our terminal; Ok once it started. A
/// launcher that exits at once with an error (gio when the entry is broken)
/// counts as a failure, so the next launcher is tried.
fn spawn(program: &str, args: &[&str]) -> Result<(), String> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "open_failed".to_string())?;
    // Launchers hand off and exit quickly; wait briefly for a quick failure.
    for _ in 0..30 {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(_)) => return Err("open_failed".into()),
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(50)),
            Err(_) => return Err("open_failed".into()),
        }
    }
    // Still running (xdg-open may stay with the opened app): reap it later.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// `$XDG_DATA_HOME/applications`, then each `$XDG_DATA_DIRS/applications`.
fn application_dirs(home: &Path) -> Vec<PathBuf> {
    let data_home = std::env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".local/share"));
    let data_dirs = std::env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    std::iter::once(data_home)
        .chain(data_dirs.split(':').filter(|d| !d.is_empty()).map(PathBuf::from))
        .map(|d| d.join("applications"))
        .collect()
}

fn installed_apps(dirs: &[PathBuf]) -> Vec<InstalledApp> {
    let mut seen = std::collections::HashSet::new();
    let mut apps = Vec::new();
    for dir in dirs {
        let Ok(entries) = std::fs::read_dir(dir) else { continue };
        let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        paths.sort();
        for path in paths {
            if path.extension().is_none_or(|e| e != "desktop") {
                continue;
            }
            let Some(id) = path.file_name().map(|n| n.to_os_string()) else {
                continue;
            };
            if !seen.insert(id) {
                continue;
            }
            // Menus are small; a huge file is not a desktop entry.
            if std::fs::metadata(&path).is_ok_and(|m| m.len() > 256 * 1024) {
                continue;
            }
            if let Ok(text) = std::fs::read_to_string(&path)
                && let Some(app) = open::parse_desktop_entry(&text, &path)
            {
                apps.push(app);
            }
        }
    }
    apps
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_entries_override_system_ones_and_hidden_ones_vanish() {
        let root = std::env::temp_dir().join(format!("freefall-opener-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (user, system) = (root.join("user/applications"), root.join("system/applications"));
        std::fs::create_dir_all(&user).unwrap();
        std::fs::create_dir_all(&system).unwrap();
        let entry =
            |name: &str, extra: &str| format!("[Desktop Entry]\nType=Application\nName={name}\nExec=x\n{extra}");
        std::fs::write(system.join("firefox.desktop"), entry("Firefox", "")).unwrap();
        std::fs::write(user.join("firefox.desktop"), entry("My Firefox", "")).unwrap();
        std::fs::write(system.join("secret.desktop"), entry("Secret", "NoDisplay=true\n")).unwrap();
        std::fs::write(system.join("notes.txt"), "not an entry").unwrap();
        let apps = installed_apps(&[user, system]);
        let names: Vec<&str> = apps.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["My Firefox"]);
        std::fs::remove_dir_all(&root).unwrap();
    }
}
