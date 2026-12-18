//! `open "name"` on Linux and Windows: an app, a plain folder, a web link or a
//! mail draft. The rules follow the Mac app's `OpenTarget` (FreefallCore):
//! links are http, https or mailto only and never carry a user name or
//! password; paths resolve only to existing folders, never to a file or a
//! program; names resolve to a well-known home folder ("downloads") or to an
//! installed app found by its menu name. Resolution is pure (the file system
//! and the app list are passed in), so it is tested on every OS; the OS
//! binaries implement [`Opener`] to launch what was resolved.

use std::path::{Component, Path, PathBuf};

/// What `open` resolved to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenTarget {
    /// An existing folder, shown in the file manager.
    Folder(PathBuf),
    /// An installed app: its display name and how the OS launches it
    /// (a `.desktop` file path on Linux, a shortcut or exe on Windows).
    App { name: String, launch: PathBuf },
    /// A checked http, https or mailto link, opened by the default handler.
    Link(String),
}

impl OpenTarget {
    /// What the session reports back (`observed.opened`): never a full path
    /// of a user's file, only the kind and the name.
    pub fn summary(&self) -> String {
        match self {
            OpenTarget::Folder(p) => format!(
                "folder {}",
                p.file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "/".into())
            ),
            OpenTarget::App { name, .. } => format!("app {name}"),
            OpenTarget::Link(url) => {
                let scheme = url.split(':').next().unwrap_or("");
                if scheme.eq_ignore_ascii_case("mailto") {
                    "mail draft".into()
                } else {
                    format!("link {}", host(url).unwrap_or_default())
                }
            }
        }
    }
}

/// An app the OS lists in its menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledApp {
    /// The menu name ("Firefox Web Browser").
    pub name: String,
    /// Other names it answers to: the file stem ("firefox"), the generic
    /// name ("Web Browser") and the program name.
    pub aliases: Vec<String>,
    /// How to launch it (Linux: the `.desktop` file).
    pub launch: PathBuf,
}

/// Errors that the brain shows the model (same codes as the Mac app).
pub const SCHEME_REFUSED: &str = "open_scheme_refused";
pub const INVALID_URL: &str = "open_invalid_url";
pub const NOT_FOUND: &str = "open_not_found";

/// Spoken folder names -> a folder under home ("" = home itself).
pub const FOLDERS: [(&str, &str); 11] = [
    ("home", ""),
    ("home folder", ""),
    ("desktop", "Desktop"),
    ("documents", "Documents"),
    ("downloads", "Downloads"),
    ("pictures", "Pictures"),
    ("music", "Music"),
    ("videos", "Videos"),
    ("movies", "Videos"),
    ("public", "Public"),
    ("templates", "Templates"),
];

/// A link to open, Ok(None) when `name` is not a link at all, or the refusal.
/// A refused scheme never falls through to an app lookup.
pub fn link_url(name: &str) -> Result<Option<String>, &'static str> {
    let text = name.trim();
    let Some(colon) = text.find(':') else { return Ok(None) };
    let scheme = &text[..colon];
    let is_scheme = scheme.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
        && scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c));
    // "C:\Users" is a Windows path, not a link.
    if !is_scheme || (scheme.len() == 1 && text[colon + 1..].starts_with(['\\', '/'])) {
        return Ok(None);
    }
    let scheme = scheme.to_ascii_lowercase();
    if !["http", "https", "mailto"].contains(&scheme.as_str()) {
        return Err(SCHEME_REFUSED);
    }
    if text.len() > 200
        || text.contains('\\')
        || text.chars().any(|c| c.is_control() || c.is_whitespace())
        || percent_decodes_to_control(text)
    {
        return Err(INVALID_URL);
    }
    let rest = &text[colon + 1..];
    if scheme == "mailto" {
        let (addr, query) = rest.split_once('?').unwrap_or((rest, ""));
        let ok_addr = !addr.starts_with("//")
            && addr.matches('@').count() == 1
            && addr.split('@').all(|p| !p.is_empty())
            && !addr.contains(['/', ':', ',', ';', '&', '%', '#']);
        let ok_query = query.is_empty()
            || query.split('&').all(|kv| {
                let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
                ["subject", "body"].contains(&k.to_ascii_lowercase().as_str()) && !v.contains('#')
            });
        return if ok_addr && ok_query {
            Ok(Some(text.to_string()))
        } else {
            Err(INVALID_URL)
        };
    }
    let Some(after) = rest.strip_prefix("//") else {
        return Err(INVALID_URL);
    };
    let authority = after.split(['/', '?', '#']).next().unwrap_or("");
    if authority.contains('@') {
        return Err(INVALID_URL); // no user name or password in a link
    }
    let (hostname, port) = match authority.rsplit_once(':') {
        Some((h, p)) if !h.ends_with(']') || authority.starts_with('[') => (h, Some(p)),
        _ => (authority, None),
    };
    if hostname.is_empty() || hostname.contains('%') {
        return Err(INVALID_URL);
    }
    if let Some(p) = port
        && !p.parse::<u32>().is_ok_and(|n| (1..=65535).contains(&n))
    {
        return Err(INVALID_URL);
    }
    Ok(Some(text.to_string()))
}

fn percent_decodes_to_control(text: &str) -> bool {
    let b = text.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] != b'%' {
            i += 1;
            continue;
        }
        // A stray % (not followed by two hex digits) is not a valid encoding.
        let Some(hex) = b.get(i + 1..i + 3).and_then(|h| std::str::from_utf8(h).ok()) else {
            return true;
        };
        match u8::from_str_radix(hex, 16) {
            Ok(v) if v < 0x20 || v == 0x7f => return true,
            Ok(_) => i += 3,
            Err(_) => return true,
        }
    }
    false
}

fn host(url: &str) -> Option<String> {
    let after = url.split_once("//")?.1;
    let authority = after.split(['/', '?', '#']).next()?;
    Some(authority.to_string())
}

/// Resolve `name` like the Mac app: a link, an absolute or `~` path to an
/// existing folder, a well-known folder name, then an installed app by its
/// menu name or one of its aliases (exact match first, then a unique prefix).
/// `is_folder` says whether a path is an existing folder.
pub fn resolve(
    name: &str,
    home: &Path,
    is_folder: &dyn Fn(&Path) -> bool,
    apps: &[InstalledApp],
) -> Result<OpenTarget, &'static str> {
    let n = name.trim();
    if n.is_empty() || n.contains('\0') {
        return Err(NOT_FOUND);
    }
    if let Some(url) = link_url(n)? {
        return Ok(OpenTarget::Link(url));
    }
    let is_path = n.starts_with('/') || n == "~" || n.starts_with("~/") || looks_like_windows_path(n);
    if is_path {
        let raw = if let Some(rest) = n.strip_prefix('~') {
            home.join(rest.trim_start_matches('/'))
        } else {
            PathBuf::from(n)
        };
        let path = normalize(&raw);
        return if is_folder(&path) {
            Ok(OpenTarget::Folder(path))
        } else {
            Err(NOT_FOUND)
        };
    }
    let low = n.to_lowercase();
    if let Some((_, sub)) = FOLDERS.iter().find(|(k, _)| *k == low) {
        let path = if sub.is_empty() {
            home.to_path_buf()
        } else {
            home.join(sub)
        };
        if is_folder(&path) {
            return Ok(OpenTarget::Folder(path));
        }
    }
    if n.contains(['/', '\\']) {
        return Err(NOT_FOUND);
    }
    let want = low.trim_end_matches(".desktop").trim_end_matches(".exe").to_string();
    let names = |a: &InstalledApp| -> Vec<String> {
        std::iter::once(a.name.to_lowercase())
            .chain(a.aliases.iter().map(|s| s.to_lowercase()))
            .collect()
    };
    let app = |a: &InstalledApp| OpenTarget::App {
        name: a.name.clone(),
        launch: a.launch.clone(),
    };
    if let Some(a) = apps.iter().find(|a| names(a).contains(&want)) {
        return Ok(app(a));
    }
    // "Visual Studio" for "Visual Studio Code": only when exactly one app matches.
    let prefixed: Vec<&InstalledApp> = apps
        .iter()
        .filter(|a| {
            names(a)
                .iter()
                .any(|s| s.starts_with(&want) || s.split(' ').any(|w| w == want))
        })
        .collect();
    match prefixed.as_slice() {
        [only] => Ok(app(only)),
        _ => Err(NOT_FOUND),
    }
}

fn looks_like_windows_path(n: &str) -> bool {
    let b = n.as_bytes();
    b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/')
}

/// `..` and `.` folded away without touching the disk (no symlink lookup).
fn normalize(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other),
        }
    }
    out
}

/// Parse one Linux `.desktop` file into an app the menu shows; None for
/// hidden entries, links, and anything that is not an application.
pub fn parse_desktop_entry(text: &str, path: &Path) -> Option<InstalledApp> {
    let mut in_entry = false;
    let (mut name, mut generic, mut exec, mut kind) = (None, None, None, None);
    let mut hidden = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        if !in_entry {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else { continue };
        match k.trim() {
            "Name" => name = Some(v.trim().to_string()),
            "GenericName" => generic = Some(v.trim().to_string()),
            "Exec" => exec = Some(v.trim().to_string()),
            "Type" => kind = Some(v.trim().to_string()),
            "NoDisplay" | "Hidden" if v.trim().eq_ignore_ascii_case("true") => hidden = true,
            _ => {}
        }
    }
    if hidden || kind.as_deref() != Some("Application") {
        return None;
    }
    let name = name?;
    let mut aliases = Vec::new();
    if let Some(stem) = path.file_stem() {
        let stem = stem.to_string_lossy().to_string();
        // org.kde.dolphin -> dolphin too.
        if let Some(last) = stem.rsplit('.').next()
            && last != stem
        {
            aliases.push(last.to_string());
        }
        aliases.push(stem);
    }
    if let Some(g) = generic {
        aliases.push(g);
    }
    if let Some(program) = exec.as_deref().and_then(|e| e.split_whitespace().next()) {
        let program = Path::new(program.trim_matches('"'));
        if let Some(base) = program.file_name() {
            aliases.push(base.to_string_lossy().into_owned());
        }
    }
    Some(InstalledApp {
        name,
        aliases,
        launch: path.to_path_buf(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apps() -> Vec<InstalledApp> {
        vec![
            parse_desktop_entry(
                "[Desktop Entry]\nType=Application\nName=Firefox Web Browser\nGenericName=Web Browser\nExec=firefox %u\n",
                Path::new("/usr/share/applications/firefox.desktop"),
            )
            .unwrap(),
            parse_desktop_entry(
                "[Desktop Entry]\nType=Application\nName=Dolphin\nExec=dolphin %u\n",
                Path::new("/usr/share/applications/org.kde.dolphin.desktop"),
            )
            .unwrap(),
            parse_desktop_entry(
                "[Desktop Entry]\nType=Application\nName=Visual Studio Code\nExec=/usr/share/code/code %F\n",
                Path::new("/usr/share/applications/code.desktop"),
            )
            .unwrap(),
        ]
    }

    fn folders(p: &Path) -> bool {
        ["/home/u", "/home/u/Downloads", "/tmp"].contains(&p.to_str().unwrap())
    }

    fn r(name: &str) -> Result<OpenTarget, &'static str> {
        resolve(name, Path::new("/home/u"), &folders, &apps())
    }

    #[test]
    fn links_are_http_https_or_mailto_and_never_carry_credentials() {
        assert_eq!(
            r("https://chatgpt.com"),
            Ok(OpenTarget::Link("https://chatgpt.com".into()))
        );
        assert!(matches!(r("http://localhost:8080/x?y=1"), Ok(OpenTarget::Link(_))));
        assert!(matches!(
            r("mailto:a@b.com?subject=Hi%20there"),
            Ok(OpenTarget::Link(_))
        ));
        assert_eq!(r("file:///etc/passwd"), Err(SCHEME_REFUSED));
        assert_eq!(r("javascript:alert(1)"), Err(SCHEME_REFUSED));
        assert_eq!(r("https://user:pw@evil.com"), Err(INVALID_URL));
        assert_eq!(r("https://a.com/%0a"), Err(INVALID_URL));
        assert_eq!(r("https://a.com:99999"), Err(INVALID_URL));
        assert_eq!(r("mailto:a@b.com?cc=x@y.com"), Err(INVALID_URL));
        assert_eq!(r("https://a b.com"), Err(INVALID_URL));
    }

    #[test]
    fn folders_resolve_only_when_they_exist() {
        assert_eq!(r("Downloads"), Ok(OpenTarget::Folder("/home/u/Downloads".into())));
        assert_eq!(r("home"), Ok(OpenTarget::Folder("/home/u".into())));
        assert_eq!(r("~/Downloads"), Ok(OpenTarget::Folder("/home/u/Downloads".into())));
        assert_eq!(r("/tmp/../tmp"), Ok(OpenTarget::Folder("/tmp".into())));
        assert_eq!(r("documents"), Err(NOT_FOUND), "missing folder");
        assert_eq!(r("/etc/passwd"), Err(NOT_FOUND), "a file is never opened");
    }

    #[test]
    fn apps_by_menu_name_alias_or_unique_prefix() {
        let app = |n: &str| match r(n) {
            Ok(OpenTarget::App { name, .. }) => name,
            other => panic!("{n}: {other:?}"),
        };
        assert_eq!(app("firefox"), "Firefox Web Browser");
        assert_eq!(app("Web Browser"), "Firefox Web Browser");
        assert_eq!(app("dolphin"), "Dolphin");
        assert_eq!(app("org.kde.dolphin"), "Dolphin");
        assert_eq!(app("code"), "Visual Studio Code");
        assert_eq!(app("Visual Studio"), "Visual Studio Code");
        assert_eq!(r("photoshop"), Err(NOT_FOUND));
        assert_eq!(r("bin/firefox"), Err(NOT_FOUND));
    }

    #[test]
    fn hidden_and_non_app_entries_are_skipped() {
        let p = Path::new("/x/a.desktop");
        assert!(parse_desktop_entry("[Desktop Entry]\nType=Application\nName=A\nNoDisplay=true\n", p).is_none());
        assert!(parse_desktop_entry("[Desktop Entry]\nType=Link\nName=A\n", p).is_none());
        assert!(parse_desktop_entry("[Desktop Entry]\nType=Application\n[Desktop Action new]\nName=A\n", p).is_none());
    }

    #[test]
    fn summaries_never_show_full_paths() {
        assert_eq!(
            OpenTarget::Folder("/home/u/Downloads".into()).summary(),
            "folder Downloads"
        );
        assert_eq!(
            OpenTarget::Link("https://chatgpt.com/c/1".into()).summary(),
            "link chatgpt.com"
        );
        assert_eq!(OpenTarget::Link("mailto:a@b.com".into()).summary(), "mail draft");
    }
}
