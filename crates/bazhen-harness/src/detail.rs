//! What a permission request asks to do, as the inbox shows it.

use bazhen_protocol::mail::{ApprovalDetail, ApprovalDetailField};

use crate::text::whole;

/// The longest tool name kept, in UTF-16 units.
const TOOL_MAX: usize = 256;
/// The longest command, path or directory kept, in UTF-16 units: a path as long as Linux takes.
const TEXT_MAX: usize = 4096;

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
        cut,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
