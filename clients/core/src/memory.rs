//! The Mac app's `MemoryStore` on Linux and Windows: a small local memory of
//! the user's recent tasks and stated preferences, in the same file
//! (`~/.freefall/memory.json`, folder 0700, file 0600) and format, so a
//! memory written on one OS reads on another. It leaves the computer only
//! inside the planner prompt (`memory.set`).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub const MAX_TASKS: usize = 12;
pub const MAX_PREFERENCES: usize = 12;
pub const MAX_ENTRY_CHARS: usize = 200;
pub const MAX_CONTEXT_CHARS: usize = 1_500;

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Entry {
    pub text: String,
    /// ISO 8601 in UTC, as Swift's `.iso8601` writes it.
    pub at: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Contents {
    pub version: u32,
    pub tasks: Vec<Entry>,
    pub preferences: Vec<Entry>,
}

impl Default for Contents {
    fn default() -> Self {
        Contents {
            version: 1,
            tasks: Vec::new(),
            preferences: Vec::new(),
        }
    }
}

impl Contents {
    pub fn is_empty(&self) -> bool {
        self.tasks.is_empty() && self.preferences.is_empty()
    }

    /// The short context the planner gets ("" when empty).
    pub fn context(&self) -> String {
        if self.is_empty() {
            return String::new();
        }
        let join = |v: &[Entry]| v.iter().map(|e| e.text.as_str()).collect::<Vec<_>>().join(" | ");
        let mut lines = Vec::new();
        if !self.preferences.is_empty() {
            lines.push(format!("Stated preferences: {}", join(&self.preferences)));
        }
        if !self.tasks.is_empty() {
            lines.push(format!("Recent tasks (newest first): {}", join(&self.tasks)));
        }
        lines.join("\n").chars().take(MAX_CONTEXT_CHARS).collect()
    }
}

pub struct MemoryStore {
    pub dir: PathBuf,
    pub contents: Contents,
}

impl MemoryStore {
    /// `~/.freefall` (USERPROFILE first on Windows).
    pub fn default_dir() -> Option<PathBuf> {
        crate::consent::default_path().and_then(|p| p.parent().map(Path::to_path_buf))
    }

    pub fn open(dir: PathBuf) -> Self {
        let contents = std::fs::read_to_string(dir.join("memory.json"))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        MemoryStore { dir, contents }
    }

    pub fn path(&self) -> PathBuf {
        self.dir.join("memory.json")
    }

    /// Record a task the user asked for, plus the preference it states.
    /// `now`: ISO 8601 time (see [`iso8601_now`]).
    pub fn record(&mut self, task: &str, now: &str) -> Result<(), String> {
        let Some(t) = clean(task) else { return Ok(()) };
        let c = &mut self.contents;
        c.tasks.retain(|e| !e.text.eq_ignore_ascii_case(&t));
        c.tasks.insert(
            0,
            Entry {
                text: t,
                at: now.into(),
            },
        );
        c.tasks.truncate(MAX_TASKS);
        if let Some(p) = stated_preference(task).and_then(|p| clean(&p)) {
            c.preferences.retain(|e| !e.text.eq_ignore_ascii_case(&p));
            c.preferences.insert(
                0,
                Entry {
                    text: p,
                    at: now.into(),
                },
            );
            c.preferences.truncate(MAX_PREFERENCES);
        }
        self.save()
    }

    pub fn clear(&mut self) -> Result<(), String> {
        self.contents = Contents::default();
        match std::fs::remove_file(self.path()) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        }
    }

    /// Write 0600 in a 0700 folder; refuse a folder others can write.
    pub fn save(&self) -> Result<(), String> {
        create_private_dir(&self.dir)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::{MetadataExt, PermissionsExt};
            let meta = std::fs::metadata(&self.dir).map_err(|e| e.to_string())?;
            // The owner must be us and the folder not group or world writable.
            let uid = own_uid();
            if meta.permissions().mode() & 0o022 != 0 || uid.is_some_and(|u| u != meta.uid()) {
                return Err("memory folder is not private".into());
            }
        }
        let text = serde_json::to_string_pretty(&self.contents).map_err(|e| e.to_string())?;
        let tmp = self.dir.join(".memory.json.tmp");
        let _ = std::fs::remove_file(&tmp);
        write_private(&tmp, text.as_bytes())?;
        std::fs::rename(&tmp, self.path()).map_err(|e| e.to_string())
    }
}

#[cfg(unix)]
fn own_uid() -> Option<u32> {
    // /proc/self belongs to this process's user: no libc call needed.
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata("/proc/self").ok().map(|m| m.uid())
}

fn write_private(path: &Path, bytes: &[u8]) -> Result<(), String> {
    use std::io::Write;
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts.open(path).map_err(|e| e.to_string())?;
    f.write_all(bytes).map_err(|e| e.to_string())
}

fn create_private_dir(dir: &Path) -> Result<(), String> {
    if dir.is_dir() {
        return Ok(());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
            .map_err(|e| e.to_string())
    }
    #[cfg(not(unix))]
    {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())
    }
}

/// "Remember that I use Firefox", "I prefer dark mode", "always reply in French".
pub fn stated_preference(text: &str) -> Option<String> {
    let t = text.trim();
    let lower = t.to_lowercase();
    for p in ["remember that ", "remember: ", "remember "] {
        if lower.starts_with(p) {
            return Some(t[p.len()..].to_string());
        }
    }
    let starts = [
        "i prefer ",
        "i always ",
        "i never ",
        "i like ",
        "i use ",
        "call me ",
        "always ",
        "never ",
        "my name is ",
    ];
    starts.iter().any(|p| lower.starts_with(p)).then(|| t.to_string())
}

/// One line, capped, with anything that looks like a key or password dropped;
/// None when the text talks about secrets at all.
pub fn clean(text: &str) -> Option<String> {
    let lower = text.to_lowercase();
    if ["password", "passcode", "api key", "secret", "token"]
        .iter()
        .any(|w| lower.contains(w))
    {
        return None;
    }
    let t: Vec<&str> = text.split_whitespace().filter(|w| !looks_secret(w)).collect();
    let t = t.join(" ");
    if t.is_empty() {
        return None;
    }
    Some(t.chars().take(MAX_ENTRY_CHARS).collect())
}

fn looks_secret(word: &str) -> bool {
    let core = word.trim_matches(|c: char| c.is_ascii_punctuation());
    core.chars().count() >= 20
        && core.chars().all(|c| c.is_alphanumeric() || "-_./+=".contains(c))
        && core.chars().any(|c| c.is_ascii_digit())
        && core.chars().any(|c| c.is_alphabetic())
}

/// Now as ISO 8601 UTC ("2026-12-18T10:04:05Z"), without a date library.
pub fn iso8601_now() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    iso8601(secs)
}

pub fn iso8601(unix: i64) -> String {
    let (days, rem) = (unix.div_euclid(86_400), unix.rem_euclid(86_400));
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_tasks_and_preferences_like_the_mac_app() {
        let dir = std::env::temp_dir().join(format!("freefall-memory-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut m = MemoryStore::open(dir.clone());
        m.record("open Firefox", "2026-12-18T10:00:00Z").unwrap();
        m.record("Remember that I use Brave", "2026-12-18T10:01:00Z").unwrap();
        m.record("OPEN FIREFOX", "2026-12-18T10:02:00Z").unwrap();
        m.record("my password is hunter2", "2026-12-18T10:03:00Z").unwrap();
        m.record("use key sk1234567890abcdefghij now", "2026-12-18T10:04:00Z")
            .unwrap();
        let texts: Vec<&str> = m.contents.tasks.iter().map(|e| e.text.as_str()).collect();
        assert_eq!(texts, ["use key now", "OPEN FIREFOX", "Remember that I use Brave"]);
        assert_eq!(m.contents.preferences[0].text, "I use Brave");
        assert_eq!(
            m.contents.context(),
            "Stated preferences: I use Brave\nRecent tasks (newest first): use key now | OPEN FIREFOX | Remember that I use Brave"
        );
        // Reads back, in the Mac's format.
        let again = MemoryStore::open(dir.clone());
        assert_eq!(again.contents, m.contents);
        let raw = std::fs::read_to_string(dir.join("memory.json")).unwrap();
        assert!(
            raw.contains("\"version\": 1") && raw.contains("\"at\": \"2026-12-18T10:04:00Z\""),
            "{raw}"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(dir.join("memory.json")).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        m.clear().unwrap();
        assert!(!dir.join("memory.json").exists() && m.contents.context().is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn iso8601_matches_known_dates() {
        assert_eq!(iso8601(0), "1970-01-01T00:00:00Z");
        assert_eq!(iso8601(1_797_588_245), "2026-12-18T10:04:05Z");
        assert_eq!(iso8601(951_782_400), "2000-02-29T00:00:00Z");
    }
}
