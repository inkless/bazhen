//! What a permission request asks to do, as the inbox shows it.

use std::fmt;

use bazhen_core::text::fit_inputs;
use bazhen_protocol::mail::{ApprovalDetail, ApprovalDetailField, ApprovalFiles, ApprovalInput};

use crate::js::Js;
use crate::text::{utf16_len, whole};

/// The longest tool name kept, in UTF-16 units.
const TOOL_MAX: usize = 256;
/// The longest command, path or directory kept, in UTF-16 units: a path as long as Linux takes.
const TEXT_MAX: usize = 4096;
/// The longest an agent's own words are kept, in UTF-16 units.
const SAYS_MAX: usize = 300;

/// What a tool is called with that takes a guard away, unless it is false.
const LOOSENS: [&str; 2] = ["dangerouslyDisableSandbox", "additionalPermissions"];

/// What a request for `tool` asks to do, each field cut to its length and named in `cut` if it was.
pub(crate) fn approval(
    tool: &str,
    command: Option<&str>,
    path: Option<&str>,
    cwd: Option<&str>,
) -> ApprovalDetail {
    let mut cut = Vec::new();
    let mut keep = |text: &str, max, field| {
        let kept = whole(text, max);
        if kept.len() < text.len() {
            cut.push(field);
        }
        kept.to_owned()
    };
    let tool = keep(tool, TOOL_MAX, ApprovalDetailField::Tool);
    let command = command.map(|text| keep(text, TEXT_MAX, ApprovalDetailField::Command));
    let path = path.map(|text| keep(text, TEXT_MAX, ApprovalDetailField::Path));
    let cwd = cwd.map(|text| keep(text, TEXT_MAX, ApprovalDetailField::Cwd));
    ApprovalDetail {
        tool,
        command,
        path,
        cwd,
        files: None,
        input: Vec::new(),
        says: None,
        titled: false,
        cut,
    }
}

/// `detail` with what else the request asks, `fields`, each by its name, what loosens a guard
/// first, and named in `cut` where they are not all of it.
pub(crate) fn with_input<'a>(
    mut detail: ApprovalDetail,
    fields: impl IntoIterator<Item = (&'a str, &'a Js)>,
) -> ApprovalDetail {
    let loosens =
        |(name, value): &(&str, &Js)| LOOSENS.contains(name) && !matches!(value, Js::Bool(false));
    let input = fields.into_iter().map(|field| (loosens(&field), field));
    detail.input = input
        .map(|(loosens, (name, value))| ApprovalInput {
            name: name.to_owned(),
            text: value
                .as_str()
                .map_or_else(|| value.stringify(), str::to_owned),
            cut: false,
            loosens,
        })
        .collect();
    detail.input.sort_by_key(|input| !input.loosens);
    if fit_inputs(&mut detail.input, TEXT_MAX, char::len_utf16) {
        detail.cut.push(ApprovalDetailField::Input);
    }
    detail
}

/// `words` as what an agent says of its request, cut where they are long; none for blank ones.
pub(crate) fn says(words: &str) -> Option<String> {
    let words = words.trim();
    let kept = whole(words, SAYS_MAX);
    if kept.len() < words.len() {
        return Some(format!("{kept}…"));
    }
    (!words.is_empty()).then(|| words.to_owned())
}

/// What a request asks beside what its [`ApprovalDetail`] shows, as JSON.
#[derive(Clone, PartialEq, Eq)]
pub struct ToolInput {
    pub text: String,
    /// Whether that is only the start of it.
    pub cut: bool,
}

/// It may hold anything a person or an agent wrote: it shows only how long it is.
impl fmt::Debug for ToolInput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ToolInput")
            .field("text", &self.text.len())
            .field("cut", &self.cut)
            .finish()
    }
}

/// `text` as a tool's input, cut to [`TEXT_MAX`].
pub(crate) fn input(text: &str) -> ToolInput {
    let kept = whole(text, TEXT_MAX);
    ToolInput {
        text: kept.to_owned(),
        cut: kept.len() < text.len(),
    }
}

/// What `asked`, an object, holds beside the fields `shown` elsewhere, if anything. One to be
/// cut has its longest field last, so that no short one, such as a flag, is hidden behind it.
pub(crate) fn rest(asked: &Js, shown: impl Fn(&str, &Js) -> bool) -> Option<ToolInput> {
    let Js::Object(fields) = asked else {
        return None;
    };
    let others = fields.iter().filter(|(name, value)| !shown(name, value));
    let mut others: Vec<_> = others.cloned().collect();
    if others.is_empty() {
        return None;
    }
    let whole = input(&Js::Object(others.clone()).stringify());
    if !whole.cut {
        return Some(whole);
    }
    others.sort_by_cached_key(|(_, value)| value.stringify().len());
    Some(input(&Js::Object(others).stringify()))
}

/// The first of `names` that fit [`TEXT_MAX`] together, each whole, and how many there are.
pub(crate) fn files(names: &[&str]) -> ApprovalFiles {
    let mut room = TEXT_MAX;
    let kept = names.iter().map_while(|name| {
        room = room.checked_sub(utf16_len(name))?;
        Some((*name).to_owned())
    });
    ApprovalFiles {
        names: kept.collect(),
        total: u64::try_from(names.len()).ok(),
    }
}

/// `detail` as a request to change `files`, named in `cut` where any is left out or none is known.
pub(crate) fn changing(mut detail: ApprovalDetail, files: ApprovalFiles) -> ApprovalDetail {
    let shown = u64::try_from(files.names.len()).ok();
    if files.names.is_empty() || files.total != shown {
        detail.cut.push(ApprovalDetailField::Files);
    }
    detail.files = Some(files);
    detail
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cuts_only_the_longest_of_what_a_request_asks_beside() {
        let asked = format!(r#"{{"text":"{}","dangerous":true}}"#, "x".repeat(TEXT_MAX));
        let given = rest(&Js::parse(asked.as_bytes()).unwrap(), |_, _| false).unwrap();
        assert!(given.cut);
        assert!(given.text.starts_with(r#"{"dangerous":true,"text":"xx"#));
    }

    #[test]
    fn cuts_each_field_to_its_length_never_inside_a_pair_and_names_each_it_cut() {
        let long = format!("{}😀", "a".repeat(TEXT_MAX - 1));
        let detail = approval(
            &"t".repeat(TOOL_MAX + 1),
            Some(&long),
            Some("/p"),
            Some(&long),
        );
        assert_eq!(detail.tool, "t".repeat(TOOL_MAX));
        assert_eq!(
            detail.command.as_deref(),
            Some("a".repeat(TEXT_MAX - 1).as_str())
        );
        assert_eq!(detail.path.as_deref(), Some("/p"));
        assert_eq!(
            detail.cut,
            [
                ApprovalDetailField::Tool,
                ApprovalDetailField::Command,
                ApprovalDetailField::Cwd
            ]
        );
        let whole = approval("Bash", Some(&"a".repeat(TEXT_MAX)), None, None);
        assert_eq!(whole.command.map(|c| c.len()), Some(TEXT_MAX));
        assert_eq!(whole.cut, Vec::<ApprovalDetailField>::new());
    }

    #[test]
    fn keeps_the_first_files_that_fit_together_each_whole_and_counts_them_all() {
        let half = "é".repeat(TEXT_MAX / 2);
        let kept = |names: &[&str]| {
            let kept = files(names);
            (kept.names, kept.total)
        };
        assert_eq!(
            kept(&["/w/a", "/w/b"]),
            (vec!["/w/a".to_owned(), "/w/b".to_owned()], Some(2))
        );
        assert_eq!(
            kept(&[&half, &half, "/w/c"]),
            (vec![half.clone(), half.clone()], Some(3))
        );
        assert_eq!(
            kept(&[&format!("{half}{half}é"), "/w/c"]),
            (vec![], Some(2))
        );
    }

    #[test]
    fn marks_a_change_cut_unless_it_names_every_file() {
        let cut = |names: &[&str], total| {
            let files = ApprovalFiles {
                names: names.iter().map(|&name| name.to_owned()).collect(),
                total,
            };
            let detail = changing(approval("fileChange", None, None, None), files.clone());
            assert_eq!(detail.files, Some(files));
            detail.cut
        };
        assert_eq!(cut(&["/w/a", "/w/b"], Some(2)), []);
        assert_eq!(cut(&["/w/a"], Some(2)), [ApprovalDetailField::Files]);
        assert_eq!(cut(&[], None), [ApprovalDetailField::Files]);
        assert_eq!(cut(&[], Some(0)), [ApprovalDetailField::Files]);
    }
}
