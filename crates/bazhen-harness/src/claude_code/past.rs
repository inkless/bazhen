//! Claude Code's past conversations: the transcripts its projects folder keeps for a directory.

use super::{ClaudeCode, is_conversation_entry, joined};
use crate::js::Js;
use crate::past::title;
use crate::{Listed, PAST_SESSIONS_MAX, PastSession};

/// The most transcripts one listing reads, newest first, so a folder of thousands costs no more.
const READ_MAX: usize = 4 * PAST_SESSIONS_MAX;

/// The folder Claude Code keeps a directory's transcripts in: every character but an ASCII letter
/// or digit as `-`.
fn folder_name(cwd: &str) -> String {
    cwd.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect()
}

/// Whether `text` is a UUID as Claude Code names its sessions, lowercase or not.
fn is_session_id(text: &str) -> bool {
    text.len() == 36
        && text.char_indices().all(|(at, c)| match at {
            8 | 13 | 18 | 23 => c == '-',
            _ => c.is_ascii_hexdigit(),
        })
}

/// What a transcript says of itself, as far as it has been read.
#[derive(Default)]
struct Seen {
    conversation: bool,
    /// Whether the first entry naming a directory named this one.
    here: Option<bool>,
    custom: Option<String>,
    ai: Option<String>,
}

impl Seen {
    /// Takes one line in: whether reading on can change what it says, so none of a transcript
    /// another folder's is read past its first entry naming one.
    fn read(&mut self, line: &str, cwd: &str) -> bool {
        let settled = self.conversation && self.here.is_some();
        if settled && !line.contains("-title\"") {
            return false;
        }
        let Some(entry) = Js::parse(line.as_bytes()) else {
            return false;
        };
        let text = |name: &str| entry.field(name).and_then(Js::as_str);
        match text("type") {
            Some("custom-title") => self.custom = text("customTitle").and_then(title),
            Some("ai-title") => self.ai = text("aiTitle").and_then(title),
            _ => {}
        }
        if self.here.is_none()
            && let Some(dir) = text("cwd")
        {
            self.here = Some(dir == cwd);
        }
        self.conversation = self.conversation || is_conversation_entry(line);
        self.here == Some(false)
    }
}

impl ClaudeCode {
    pub(super) fn past(&self, cwd: &str) -> Vec<PastSession> {
        let folder = joined(&self.config_dir(), &["projects", &folder_name(cwd)]);
        let mut files: Vec<Listed> = (self.deps.list_dir)(&folder)
            .into_iter()
            .filter(|file| file.name.strip_suffix(".jsonl").is_some_and(is_session_id))
            .collect();
        files.sort_by(|a, b| {
            b.modified_ms
                .cmp(&a.modified_ms)
                .then_with(|| a.name.cmp(&b.name))
        });
        files
            .into_iter()
            .take(READ_MAX)
            .filter_map(|file| self.past_one(&folder, &file, cwd))
            .take(PAST_SESSIONS_MAX)
            .collect()
    }

    /// The conversation a transcript holds, if it holds one of this folder's.
    fn past_one(&self, folder: &str, file: &Listed, cwd: &str) -> Option<PastSession> {
        let mut seen = Seen::default();
        (self.deps.scan_transcript)(&joined(folder, &[&file.name]), &mut |line| {
            seen.read(line, cwd)
        });
        let id = file.name.strip_suffix(".jsonl")?;
        let updated_at = jiff::Timestamp::from_millisecond(file.modified_ms).ok()?;
        (seen.conversation && seen.here == Some(true)).then(|| PastSession {
            id: id.to_owned(),
            title: seen.custom.or(seen.ai),
            updated_at: format!("{updated_at:.3}"),
        })
    }
}
