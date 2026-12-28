//! The title of a permission request: what it asks, in plain words a person reads at a glance. It
//! says only facts of the request, never why the agent says it asks, and shows where it is cut.

use bazhen_core::text::hidden;
use bazhen_protocol::mail::ApprovalFiles;
use bazhen_protocol::views::NEED_SUMMARY_MAX_BYTES;

use crate::text::utf16_len;

/// The longest title, in UTF-16 units.
const TITLE_MAX: usize = 120;

/// A title, and whether it says all of the command or the path it is made of, letter for letter.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Title {
    pub(crate) text: String,
    pub(crate) whole: bool,
}

/// It quotes what the tool is called with: it shows only how long it is.
impl std::fmt::Debug for Title {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Title")
            .field("text", &self.text.len())
            .field("whole", &self.whole)
            .finish()
    }
}

impl Title {
    /// `text`, which stands for no command or path.
    pub(crate) fn words(text: &str) -> Self {
        Self {
            text: cut_end(on_one_line(text)),
            whole: false,
        }
    }
}

/// `line`, a shell's, after `before`: of a script the first line that does something, as a comment
/// is the agent's own words.
pub(crate) fn command(before: &str, line: &str) -> Title {
    let mut lines = line.lines().filter(|line| !line.trim().is_empty());
    let is_comment = |line: &&str| line.trim_start().starts_with('#');
    let first = lines.clone().find(|line| !is_comment(line));
    let first = first.or_else(|| lines.next()).unwrap_or_default();
    let shown = on_one_line(first);
    if first.trim() != line.trim() {
        let start = shown.trim_end_matches('\\').trim_end();
        let text = format!("{before}{start} …");
        return Title {
            text: cut_end(text),
            whole: false,
        };
    }
    let text = format!("{before}{shown}");
    let whole = shown == line.trim() && fits(&text);
    Title {
        text: cut_end(text),
        whole,
    }
}

/// `verb` on the file or folder `path`, called by its way from `cwd` where it is inside it. A long
/// one is cut at its front, as its end names the file.
pub(crate) fn on_path(verb: &str, path: &str, cwd: Option<&str>) -> Title {
    let inside = cwd.and_then(|cwd| inside(path, cwd));
    let shown = on_one_line(inside.unwrap_or(path));
    let text = format!("{verb} {shown}");
    if fits(&text) {
        return Title {
            text,
            whole: shown == path,
        };
    }
    // Its end is the start of it read backwards.
    let backwards: String = shown.chars().rev().collect();
    let before = utf16_len(verb) + 2;
    let bytes = NEED_SUMMARY_MAX_BYTES - verb.len() - 1 - '…'.len_utf8();
    let kept = start(&backwards, TITLE_MAX.saturating_sub(before), bytes).len();
    let end = shown.get(shown.len() - kept..).unwrap_or_default();
    let end = end.find('/').and_then(|at| end.get(at..)).unwrap_or(end);
    Title {
        text: format!("{verb} …{end}"),
        whole: false,
    }
}

/// The way from the folder `cwd` to `path`, where it is inside it and never climbs.
fn inside<'a>(path: &'a str, cwd: &str) -> Option<&'a str> {
    let climbs = |path: &str| path.split('/').any(|part| part == "..");
    let cwd = cwd.trim_end_matches('/');
    if !cwd.starts_with('/') || climbs(path) || climbs(cwd) {
        return None;
    }
    let inside = path.strip_prefix(cwd)?.strip_prefix('/')?;
    (!inside.is_empty() && !inside.starts_with('/')).then_some(inside)
}

/// To fetch `address`, by its host alone where that can't be misread, else by the whole of it.
pub(crate) fn fetch(address: &str) -> Title {
    Title::words(&format!("Fetch {}", host(address).unwrap_or(address)))
}

/// The host of the web `address`, with its port. None where a reader and a browser may take
/// different parts of it for the host, or where its letters may pass for others.
fn host(address: &str) -> Option<&str> {
    let (scheme, rest) = address.split_once("://")?;
    let is_web = ["http", "https"]
        .iter()
        .any(|web| scheme.eq_ignore_ascii_case(web));
    if !is_web || address.contains('\\') {
        return None;
    }
    let host = rest.split(['/', '?', '#']).next()?;
    let reads_plainly = |c: char| c.is_ascii_alphanumeric() || ".-:".contains(c);
    (host.starts_with(|c: char| c.is_ascii_alphanumeric()) && host.chars().all(reads_plainly))
        .then_some(host)
}

/// To change `files`, for an agent in `cwd`: by the file's name alone where that isn't known.
pub(crate) fn change(verb: &str, files: &ApprovalFiles, cwd: Option<&str>) -> Title {
    let text = match (files.names.as_slice(), files.total) {
        ([only], Some(1)) => {
            let folder = || only.rsplit_once('/').map(|(folder, _)| folder);
            on_path(verb, only, cwd.or_else(folder)).text
        }
        (_, Some(1)) => format!("{verb} 1 file"),
        (_, Some(count)) if count > 0 => format!("{verb} {count} files"),
        _ => format!("{verb} files"),
    };
    Title { text, whole: false }
}

/// `text` with each run of spaces and line breaks one space, and each character that doesn't show
/// spelled out.
fn on_one_line(text: &str) -> String {
    let mut shown = String::with_capacity(text.len());
    for word in text.split_ascii_whitespace() {
        if !shown.is_empty() {
            shown.push(' ');
        }
        for c in word.chars() {
            if hidden(c) {
                shown.extend(c.escape_unicode());
            } else {
                shown.push(c);
            }
        }
    }
    shown
}

/// Whether all of `text` can be a title: the inbox cuts one that JSON writes in more bytes.
fn fits(text: &str) -> bool {
    start(text, TITLE_MAX, NEED_SUMMARY_MAX_BYTES) == text
}

fn cut_end(text: String) -> String {
    if fits(&text) {
        return text;
    }
    let kept = start(
        &text,
        TITLE_MAX - 1,
        NEED_SUMMARY_MAX_BYTES - '…'.len_utf8(),
    );
    format!("{}…", kept.trim_end())
}

/// As much of `text`, which holds no control character, as takes at most `units` in UTF-16 and
/// `bytes` in JSON.
fn start(text: &str, mut units: usize, mut bytes: usize) -> &str {
    let end = text.char_indices().find_map(|(at, c)| {
        let escaped = usize::from(matches!(c, '"' | '\\'));
        let left = units
            .checked_sub(c.len_utf16())
            .zip(bytes.checked_sub(c.len_utf8() + escaped));
        let Some(left) = left else { return Some(at) };
        (units, bytes) = left;
        None
    });
    end.and_then(|end| text.get(..end)).unwrap_or(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(title: &Title) -> (&str, bool) {
        (&title.text, title.whole)
    }

    #[test]
    fn titles_a_script_by_its_first_line_that_does_something_and_shows_that_more_follows() {
        let titles = [
            command("", "git push\n"),
            command("", "# Tidy up\n\nrm -rf build\nls"),
            command("", "#!/bin/sh\n  rm -rf build"),
            command("", "docker run \\\n  --privileged x"),
            command("", "# only words"),
            command("With network access: ", "curl x"),
        ];
        assert_eq!(
            titles.each_ref().map(read),
            [
                ("git push", true),
                ("rm -rf build …", false),
                ("rm -rf build …", false),
                ("docker run …", false),
                ("# only words", true),
                ("With network access: curl x", true),
            ]
        );
    }

    #[test]
    fn never_says_a_command_is_whole_that_it_shows_otherwise_than_it_is() {
        let long = "x".repeat(TITLE_MAX);
        let titles = [
            command("", "echo 'a  b'"),
            command("", "rm a\u{202e}b"),
            command("", "ls\u{a0}-l"),
            command("", &long),
            command("", &format!("{long}x")),
            command("A: ", &long),
        ];
        assert_eq!(
            titles.each_ref().map(read),
            [
                ("echo 'a b'", false),
                ("rm a\\u{202e}b", false),
                ("ls\\u{a0}-l", false),
                (long.as_str(), true),
                (format!("{}…", "x".repeat(TITLE_MAX - 1)).as_str(), false),
                (format!("A: {}…", "x".repeat(TITLE_MAX - 4)).as_str(), false),
            ]
        );
    }

    #[test]
    fn calls_a_file_by_its_way_from_the_agents_folder_only_where_it_is_inside_it() {
        let title = |path: &str| on_path("Edit", path, Some("/w/app/"));
        let titles = [
            title("/w/app/src/a.ts"),
            title("/w/app/../key"),
            title("/w/apple/a.ts"),
            title("/w/app"),
            title("a.ts"),
            on_path("Edit", "/w/a.ts", None),
        ];
        assert_eq!(
            titles.each_ref().map(read),
            [
                ("Edit src/a.ts", false),
                ("Edit /w/app/../key", true),
                ("Edit /w/apple/a.ts", true),
                ("Edit /w/app", true),
                ("Edit a.ts", true),
                ("Edit /w/a.ts", true),
            ]
        );
    }

    #[test]
    fn cuts_a_long_path_at_its_front_so_that_the_file_is_named() {
        let title = on_path("Edit", &format!("{}/upload.ts", "/deep".repeat(40)), None);
        assert_eq!(
            read(&title),
            (
                format!("Edit …{}/upload.ts", "/deep".repeat(20)).as_str(),
                false
            )
        );
        let name = on_path("Edit", &"n".repeat(200), None);
        assert_eq!(utf16_len(&name.text), TITLE_MAX);
    }

    #[test]
    fn keeps_a_title_within_the_bytes_the_inbox_shows_of_one() {
        let wide = "界".repeat(110);
        let json = |title: Title| {
            assert!(title.text.contains('…'), "{title:?}");
            serde_json::to_string(&title.text).unwrap().len() - 2
        };
        let long = [command("", &wide), on_path("Edit", &wide, None)].map(json);
        assert_eq!(long, [300, 299]);
        assert_eq!(json(command("", &"\"".repeat(200))), 241);
    }

    #[test]
    fn names_only_the_host_of_an_address_and_all_of_one_that_could_mislead() {
        let titles = [
            "https://example.com/docs?a=1",
            "HTTP://localhost:3000",
            "https://github.com@evil.example/x",
            "https://evil.example\\@github.com/",
            "https://ex\u{430}mple.com/",
            "file:///etc/hosts",
            "https:///x",
        ]
        .map(|address| fetch(address).text);
        assert_eq!(
            titles,
            [
                "Fetch example.com",
                "Fetch localhost:3000",
                "Fetch https://github.com@evil.example/x",
                "Fetch https://evil.example\\@github.com/",
                "Fetch https://ex\u{430}mple.com/",
                "Fetch file:///etc/hosts",
                "Fetch https:///x",
            ]
        );
    }

    #[test]
    fn counts_the_files_of_a_change_and_names_an_only_one() {
        let title = |names: &[&str], total| {
            let names = names.iter().map(|&name| name.to_owned()).collect();
            change("Change", &ApprovalFiles { names, total }, Some("/w")).text
        };
        assert_eq!(
            [
                title(&["/w/a.ts"], Some(1)),
                title(&["/w/a.ts", "/w/b.ts"], Some(3)),
                title(&[], Some(1)),
                title(&[], None),
            ],
            [
                "Change a.ts",
                "Change 3 files",
                "Change 1 file",
                "Change files"
            ]
        );
    }
}
