//! What an agent told Bazhen's words is reminded of as its memory fills up and is shortened: Bazhen's
//! own words, or the user's, from two files of the config folder, read again at each sending. A
//! blank file turns its reminder off.

use std::path::Path;

use bazhen_client::{Unread, errno_name, read_regular};
use bazhen_daemon::layer::{MemoryMoment, Reminder, Reminds};
use bazhen_protocol::presets::{ReminderText, Reminders};
use bazhen_work_config::reminders;

pub(crate) const NEARLY_FULL: &str = "reminders/nearly-full.md";
pub(crate) const SHORTENED: &str = "reminders/shortened.md";

/// The longest a reminder may be, in characters as JavaScript counts them: a harness takes 9,000
/// of those of mail into a running turn, with what frames it.
const MAX_CHARS: usize = 8_000;

/// The most bytes that many characters take.
const MAX_BYTES: u64 = 4 * 8_000;

/// What reminds agents from the config folder `config`.
pub(crate) fn reminds(config: &Path) -> Reminds {
    let config = config.to_owned();
    Reminds::new(move |moment| {
        let (name, text) = at(&config, moment);
        match text {
            Ok(text) => text.map(|text| Reminder { text, name }),
            Err(why) => {
                tracing::warn!("bazhen: {name} is sent to no agent: {why}");
                None
            }
        }
    })
}

/// The file that words the reminder at `moment`, and its text now, as [`read`] gives it.
fn at(config: &Path, moment: MemoryMoment) -> (&'static str, Result<Option<String>, String>) {
    let (name, shipped) = match moment {
        MemoryMoment::NearlyFull => (NEARLY_FULL, reminders::NEARLY_FULL),
        MemoryMoment::Shortened => (SHORTENED, reminders::SHORTENED),
    };
    (name, read(&config.join(name), shipped))
}

/// What an agent told Bazhen's words would be sent now at each moment.
pub(crate) fn texts(config: &Path) -> Reminders {
    let text = |moment| match at(config, moment).1 {
        Ok(Some(text)) => ReminderText::Sent { text },
        Ok(None) => ReminderText::Off,
        Err(why) => ReminderText::Unusable { why },
    };
    Reminders {
        nearly_full: text(MemoryMoment::NearlyFull),
        shortened: text(MemoryMoment::Shortened),
    }
}

/// The text of the file at `path`, `shipped` where there is no file, and none where it is blank; or
/// why it can't be sent, in words that quote neither the text nor the path.
fn read(path: &Path, shipped: &str) -> Result<Option<String>, String> {
    let too_long = || format!("it is longer than {MAX_CHARS} characters");
    let bytes = match read_regular(path, MAX_BYTES) {
        Ok(bytes) => bytes,
        Err(Unread::Io(err)) if err.kind() == std::io::ErrorKind::NotFound => {
            return Ok(Some(shipped.to_owned()));
        }
        Err(Unread::Io(err)) => return Err(format!("it can't be read: {}", errno_name(&err))),
        Err(Unread::NotAFile) => return Err("it is not a regular file".to_owned()),
        Err(Unread::TooLarge { .. }) => return Err(too_long()),
    };
    let text = String::from_utf8(bytes).map_err(|_| "it is not UTF-8 text")?;
    if text.encode_utf16().count() > MAX_CHARS {
        return Err(too_long());
    }
    Ok(Some(text).filter(|text| !text.trim().is_empty()))
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use super::*;

    /// A config folder of the test's own, removed when it is dropped, whether the test passed or
    /// not.
    struct Folder(PathBuf);

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    impl Folder {
        fn new(name: &str) -> Self {
            let name = format!("bz-work-reminders-{name}-{}", std::process::id());
            let folder = Self(std::env::temp_dir().join(name));
            fs::create_dir_all(folder.0.join("reminders")).unwrap();
            folder
        }

        fn write(&self, name: &str, text: impl AsRef<[u8]>) {
            fs::write(self.0.join(name), text).unwrap();
        }

        /// The reminder at `moment`.
        fn reminder(&self, moment: MemoryMoment) -> Option<String> {
            let reminder = reminds(&self.0).now(moment)?;
            Some(reminder.text)
        }
    }

    #[test]
    fn gives_each_moments_file_as_it_is_now() {
        let folder = Folder::new("moments");
        folder.write(NEARLY_FULL, "Write it down.\n");
        folder.write(SHORTENED, "Read it again.\n");
        let both = [MemoryMoment::NearlyFull, MemoryMoment::Shortened];
        let first = both.map(|moment| folder.reminder(moment));
        folder.write(SHORTENED, "Read it twice.\n");
        let edited = folder.reminder(MemoryMoment::Shortened);
        assert_eq!(
            (first, edited),
            (
                [
                    Some("Write it down.\n".to_owned()),
                    Some("Read it again.\n".to_owned())
                ],
                Some("Read it twice.\n".to_owned())
            )
        );
    }

    #[test]
    fn sends_bazhens_own_words_until_a_file_of_the_users_replaces_them_or_a_blank_one_ends_them() {
        let folder = Folder::new("shipped");
        let both = || {
            [MemoryMoment::NearlyFull, MemoryMoment::Shortened]
                .map(|moment| folder.reminder(moment))
        };
        let shipped = both();
        folder.write(NEARLY_FULL, "Write it down.\n");
        folder.write(SHORTENED, " \n\n");
        let written = both();
        folder.write(NEARLY_FULL, "");
        assert_eq!(
            (shipped, written, both()),
            (
                [reminders::NEARLY_FULL, reminders::SHORTENED].map(|text| Some(text.to_owned())),
                [Some("Write it down.\n".to_owned()), None],
                [None, None]
            )
        );
    }

    #[test]
    fn ships_reminders_no_longer_than_a_users_may_be() {
        for text in [reminders::NEARLY_FULL, reminders::SHORTENED] {
            let chars = text.encode_utf16().count();
            assert!((1..=MAX_CHARS).contains(&chars), "{chars}: {text}");
        }
    }

    #[test]
    fn takes_a_file_as_long_as_a_reminder_may_be_and_through_a_link() {
        let folder = Folder::new("longest");
        let longest = "é".repeat(MAX_CHARS);
        folder.write("elsewhere.md", &longest);
        let link = folder.0.join(SHORTENED);
        std::os::unix::fs::symlink(folder.0.join("elsewhere.md"), &link).unwrap();
        assert_eq!(super::read(&link, ""), Ok(Some(longest)));
    }

    #[test]
    fn refuses_what_is_too_long_no_file_or_no_text_without_quoting_it() {
        let folder = Folder::new("refused");
        folder.write("chars", "secret".repeat(MAX_CHARS / 6 + 1));
        folder.write("pairs", "😀".repeat(MAX_CHARS / 2 + 1));
        folder.write("bytes", "é".repeat(MAX_CHARS * 3));
        folder.write("binary", b"secret \xff");
        let why = |name: &str| super::read(&folder.0.join(name), "").unwrap_err();
        assert_eq!(
            [
                why("chars"),
                why("pairs"),
                why("bytes"),
                why("binary"),
                why("reminders")
            ],
            [
                "it is longer than 8000 characters",
                "it is longer than 8000 characters",
                "it is longer than 8000 characters",
                "it is not UTF-8 text",
                "it is not a regular file",
            ]
        );
    }
}
