//! The git worktrees agents work in, as they are listed and taken away.

use serde::{Deserialize, Serialize};

const ID: &str = "{task}";
const SLUG: &str = "{slug}";

/// The most of a title a branch's name holds, in bytes.
const SLUG_MAX: usize = 40;

/// The longest pattern, in bytes, so that with a title and an id it still names a file.
const PATTERN_MAX: usize = 100;

/// How the branch of a worktree is named, `worktrees.branch` in `config.toml`: a name with `{task}`
/// in it, for the id of what the worktree is made for, and maybe `{slug}`, for its title.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BranchPattern(String);

impl Default for BranchPattern {
    fn default() -> Self {
        Self(ID.to_owned())
    }
}

impl BranchPattern {
    /// `text` as a pattern, each name of which is one git gives a branch.
    ///
    /// # Errors
    ///
    /// Why it can't be one, to follow what it is called.
    pub fn parse(text: &str) -> Result<Self, String> {
        if !text.contains(ID) {
            return Err("must have {task} in it, or two tasks could want one branch".to_owned());
        }
        if text.replace(ID, "").replace(SLUG, "").contains(['{', '}']) {
            return Err("takes {task} and {slug} in braces, and nothing else".to_owned());
        }
        if text.len() > PATTERN_MAX {
            return Err(format!("must be at most {PATTERN_MAX} bytes long"));
        }
        let pattern = Self(text.to_owned());
        let names = ["", "title"].map(|slug| pattern.filled("LK-1", slug));
        if !names.iter().all(|name| names_a_branch(name)) {
            return Err(
                "must be a name git takes for a branch, such as me/{task}-{slug}".to_owned(),
            );
        }
        Ok(pattern)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The branch of what is called `task` and has this `title`. The id is always whole in it: only
    /// the title is cut short, or left out where git takes no name with it.
    pub fn name(&self, task: &str, title: &str) -> String {
        let name = self.filled(task, &slug(title));
        if names_a_branch(&name) {
            name
        } else {
            self.filled(task, "")
        }
    }

    /// The pattern with both filled in. An empty `slug` goes with what joins it to the rest.
    fn filled(&self, task: &str, slug: &str) -> String {
        let mut name = self.0.clone();
        while let Some((before, after)) = name.split_once(SLUG).filter(|_| slug.is_empty()) {
            let joins = ['-', '_', '.', '/'];
            let (before, after) = if !before.is_empty() && !before.ends_with('/') {
                (before.strip_suffix(joins).unwrap_or(before), after)
            } else if after.is_empty() {
                (before.trim_end_matches('/'), after)
            } else {
                (before, after.strip_prefix(joins).unwrap_or(after))
            };
            name = format!("{before}{after}");
        }
        name.replace(SLUG, slug).replace(ID, task)
    }
}

/// `title` in small letters, digits and dashes, as many of its words as fit. It is empty for one
/// with no letter or digit of ASCII.
fn slug(title: &str) -> String {
    let title = title.replace(['\'', '\u{2019}'], "").to_ascii_lowercase();
    let mut words = title
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty());
    let mut slug = words.next().unwrap_or_default().to_owned();
    slug.truncate(SLUG_MAX);
    for word in words {
        if slug.len() + 1 + word.len() > SLUG_MAX {
            break;
        }
        slug = format!("{slug}-{word}");
    }
    slug
}

/// Whether git takes `name`, which holds an id, for a branch, as `git check-ref-format --branch`
/// says, asked here with no git run.
fn names_a_branch(name: &str) -> bool {
    let refused = |c: char| c.is_ascii_control() || " ~^:?*[\\".contains(c);
    let part = |part: &str| {
        !part.is_empty() && !part.starts_with('.') && part.strip_suffix(".lock").is_none()
    };
    !name.starts_with('-')
        && !name.ends_with('.')
        && !name.contains("..")
        && !name.contains("@{")
        && !name.contains(refused)
        && name.split('/').all(part)
}

/// `GET /v1/worktrees`: every worktree there is, by the name it was made for, or with
/// `?repository=<folder>` those of the repository whose worktrees share that folder of git's.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "WorktreesResponse", rename_all = "camelCase")]
pub struct WorktreesResponse {
    pub worktrees: Vec<ListedWorktree>,
    /// How many more there are, of other repositories than the one asked for.
    pub others: u64,
}

/// `GET /v1/worktrees/root`: the folder each is in, two below it, as `LK-214/shop`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "WorktreesRoot", rename_all = "camelCase")]
pub struct WorktreesRoot {
    pub folder: String,
    /// How the branch of a new one is named, as [`BranchPattern`] reads it.
    pub branch: String,
}

/// One of them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ListedWorktree", rename_all = "camelCase")]
pub struct ListedWorktree {
    /// What it was made for: its task's short id.
    pub name: String,
    pub folder: String,
    /// Its repository's main folder. Absent where that can't be told.
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub repository: Option<String>,
    /// The branch checked out in it. Absent where none is, or that can't be told.
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub branch: Option<String>,
    /// Why it can't go, each to show. None where it can.
    pub keeps: Vec<String>,
}

/// `POST /v1/worktrees/:name/remove`: takes away every worktree made for `name`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "RemoveWorktreeRequest", rename_all = "camelCase")]
pub struct RemoveWorktreeRequest {
    /// The human's alone: whatever is in it goes too, but never one somebody is in, nor a branch
    /// with commits that are nowhere else.
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "bool"))]
    pub force: Option<bool>,
}

/// What became of each.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "RemoveWorktreeResponse", rename_all = "camelCase")]
pub struct RemoveWorktreeResponse {
    /// What there is to say of each that is gone.
    pub removed: Vec<String>,
    /// Of each that stays, with why.
    pub kept: Vec<String>,
}

crate::object::objects!(
    WorktreesResponse,
    WorktreesRoot,
    ListedWorktree,
    RemoveWorktreeRequest,
    RemoveWorktreeResponse,
);

#[cfg(test)]
mod tests {
    use super::*;

    fn named(pattern: &str, title: &str) -> String {
        BranchPattern::parse(pattern).unwrap().name("LK-1", title)
    }

    #[test]
    fn a_branch_is_named_by_its_pattern_with_the_title_in_small_letters_digits_and_dashes() {
        let title = "Fix the holder's 2nd  RESTART: \u{201c}now\u{201d}!";
        assert_eq!(
            [
                BranchPattern::default().name("LK-1", title),
                named("me/{task}-{slug}", title),
                named("{slug}/{task}", title),
                named("{task}", title),
            ],
            [
                "LK-1",
                "me/LK-1-fix-the-holders-2nd-restart-now",
                "fix-the-holders-2nd-restart-now/LK-1",
                "LK-1",
            ]
        );
    }

    #[test]
    fn a_long_title_is_cut_at_a_word_and_the_id_after_it_stays_whole() {
        let words = "abcdefghi ".repeat(20);
        let long = "a".repeat(200);
        assert_eq!(
            [&words, &long].map(|title| named("me/{slug}-{task}", title)),
            [
                "me/abcdefghi-abcdefghi-abcdefghi-abcdefghi-LK-1".to_owned(),
                format!("me/{}-LK-1", "a".repeat(40)),
            ]
        );
    }

    #[test]
    fn a_title_with_no_letter_for_a_name_is_left_out_with_what_joins_it() {
        let of = |pattern| named(pattern, "\u{4fee}\u{590d}!");
        assert_eq!(
            [
                "me/{task}-{slug}",
                "me/{slug}-{task}",
                "me/{slug}/{task}",
                "me/{task}/{slug}",
                "{slug}.{task}",
                "{task}_{slug}/{slug}",
                "{task}{slug}-x",
            ]
            .map(of),
            [
                "me/LK-1", "me/LK-1", "me/LK-1", "me/LK-1", "LK-1", "LK-1", "LK-1-x"
            ]
        );
    }

    #[test]
    fn a_title_git_takes_no_name_with_is_left_out() {
        assert_eq!(named("{task}.{slug}", "Lock"), "LK-1");
        assert_eq!(named("{task}.{slug}", "Locks"), "LK-1.locks");
    }

    #[test]
    fn a_pattern_without_the_id_or_with_other_braces_or_too_long_is_refused_with_why() {
        let why = |pattern: &str| BranchPattern::parse(pattern).unwrap_err();
        let no_id = "must have {task} in it, or two tasks could want one branch";
        let braces = "takes {task} and {slug} in braces, and nothing else";
        assert_eq!(
            ["", "me/{slug}", "{Task}", "{task}-{title}", "{task}}"].map(why),
            [no_id, no_id, no_id, braces, braces]
        );
        let long = |n: usize| BranchPattern::parse(&format!("{}{{task}}", "a".repeat(n)));
        assert!(long(94).is_ok());
        assert_eq!(long(95).unwrap_err(), "must be at most 100 bytes long");
    }
}
