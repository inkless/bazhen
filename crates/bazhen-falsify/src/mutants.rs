//! The mutants cargo-mutants lists, and where a line of a mutated file was before the mutant.

use std::collections::VecDeque;

use serde_json::Value;

use crate::Unreadable;

/// A mutant, with a patch `git apply` takes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mutant {
    pub name: String,
    pub file: String,
    pub patch: String,
}

/// The listing in what a `cargo mutants --list --json` that succeeded printed. Given a diff with
/// no code it would mutate, cargo-mutants logs "No mutants to filter", exits 0 and prints
/// nothing, not even `[]`: that is the one empty output read as no mutants.
///
/// # Errors
///
/// Output that isn't JSON.
pub fn mutant_listing(stdout: &str) -> Result<Value, Unreadable> {
    if stdout.trim().is_empty() {
        return Ok(Value::Array(Vec::new()));
    }
    serde_json::from_str(stdout).map_err(Unreadable::ListingNotJson)
}

/// A patch `git apply` takes from a diff cargo-mutants wrote of a mutant of `file`, or `None` for
/// one that isn't such a diff: cargo-mutants names the mutant where a file name belongs.
#[must_use]
pub fn patch_of(file: &str, diff: &Value) -> Option<String> {
    let diff = diff.as_str()?.strip_prefix("--- ")?;
    let (_, rest) = diff.split_once('\n')?;
    let rest = rest.strip_prefix("+++ ")?;
    let (_, body) = rest.split_once('\n')?;
    body.starts_with("@@")
        .then(|| format!("--- a/{file}\n+++ b/{file}\n{body}"))
}

/// The mutants of `cargo mutants --list --json --diff`, each with a patch `git apply` takes.
///
/// # Errors
///
/// A listing that isn't an array, or a mutant with no name, file or diff.
pub fn parse_mutants(listing: &Value) -> Result<Vec<Mutant>, Unreadable> {
    let not = |why: &str| Unreadable::NotMutants(why.to_owned());
    let entries = listing.as_array().ok_or_else(|| not("not an array"))?;
    entries
        .iter()
        .map(|entry| {
            let field = |key: &str| entry.get(key).and_then(Value::as_str);
            let (Some(name), Some(file)) = (field("name"), field("file")) else {
                return Err(not("a mutant has no name or file"));
            };
            let patch = patch_of(file, entry.get("diff").unwrap_or(&Value::Null))
                .ok_or_else(|| not(&format!("{name} has no diff")))?;
            Ok(Mutant {
                name: name.to_owned(),
                file: file.to_owned(),
                patch,
            })
        })
        .collect()
}

/// `mutants` taken one file at a time in turn, files in the order they first appear and each
/// file's mutants in their own order, so a cap on how many run reaches every changed file.
#[must_use]
pub fn in_turn_by_file(mutants: Vec<Mutant>) -> Vec<Mutant> {
    let mut by_file: Vec<VecDeque<Mutant>> = Vec::new();
    for mutant in mutants {
        match by_file
            .iter_mut()
            .find(|f| f.front().is_some_and(|m| m.file == mutant.file))
        {
            Some(file) => file.push_back(mutant),
            None => by_file.push(VecDeque::from([mutant])),
        }
    }
    let mut in_turn = Vec::new();
    while !by_file.is_empty() {
        for file in &mut by_file {
            in_turn.extend(file.pop_front());
        }
        by_file.retain(|f| !f.is_empty());
    }
    in_turn
}

/// A hunk's header: the lines it replaces, from `old_start`, and those it writes, from `new_start`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hunk {
    pub old_start: i64,
    pub old_count: i64,
    pub new_start: i64,
    pub new_count: i64,
}

/// Maps a line of the file a patch mutates back to the line it was before: a mutant that
/// replaces a function's body moves every later line, and spans are read from the unmutated file.
#[derive(Debug, Clone)]
pub struct Unmutate {
    file: String,
    hunks: Vec<Hunk>,
}

/// `@@ -a[,b] +c[,d] @@`: a, b, c and d, a count left out being 1.
fn hunk(line: &str) -> Option<Hunk> {
    let numbers = |text: &str| -> Option<(i64, i64)> {
        let (start, count) = text.split_once(',').unwrap_or((text, "1"));
        let digits = |t: &str| -> Option<i64> {
            if t.is_empty() || !t.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            t.parse().ok()
        };
        Some((digits(start)?, digits(count)?))
    };
    let rest = line.strip_prefix("@@ -")?;
    let (old, rest) = rest.split_once(" +")?;
    let (new, _) = rest.split_once(" @@")?;
    let ((old_start, old_count), (new_start, new_count)) = (numbers(old)?, numbers(new)?);
    Some(Hunk {
        old_start,
        old_count,
        new_start,
        new_count,
    })
}

/// The headers of `patch`'s hunks, in order.
#[must_use]
pub fn hunks(patch: &str) -> Vec<Hunk> {
    patch.lines().filter_map(hunk).collect()
}

/// How the lines of `file` moved under `patch`.
#[must_use]
pub fn unmutate(patch: &str, file: &str) -> Unmutate {
    Unmutate {
        file: file.to_owned(),
        hunks: hunks(patch),
    }
}

impl Unmutate {
    /// Where `line` of `file` was before the mutant, or `None` for a line the mutant wrote.
    #[must_use]
    pub fn line(&self, file: &str, line: usize) -> Option<usize> {
        if file != self.file {
            return Some(line);
        }
        let at = i64::try_from(line).ok()?;
        let mut shift = 0;
        for h in &self.hunks {
            if at < h.new_start {
                break;
            }
            if at < h.new_start + h.new_count {
                return None;
            }
            shift += h.old_count - h.new_count;
        }
        usize::try_from(at + shift).ok()
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const LIB: &str = "crates/bazhen-hook/src/lib.rs";

    const DIFF: &str = "--- crates/bazhen-hook/src/lib.rs\n+++ replace is_token -> bool with true\n@@ -85,9 +85,7 @@\n fn is_token(id: &str) -> bool {\n-    !id.is_empty()\n+    true\n }\n";

    #[test]
    fn names_the_mutated_file_in_the_patch_s_headers_where_the_listing_names_the_mutant()
    -> Result<(), Unreadable> {
        let name = format!("{LIB}:88:5: replace is_token -> bool with true");
        let listing = json!([{ "name": name, "file": LIB, "genre": "FnValue", "diff": DIFF }]);
        assert_eq!(
            parse_mutants(&listing)?,
            [Mutant {
                name,
                file: LIB.to_owned(),
                patch: format!(
                    "--- a/{LIB}\n+++ b/{LIB}\n@@ -85,9 +85,7 @@\n fn is_token(id: &str) -> bool {{\n-    !id.is_empty()\n+    true\n }}\n"
                ),
            }]
        );
        Ok(())
    }

    #[test]
    fn takes_each_file_s_mutants_in_turn_keeping_each_file_s_order() {
        let mutant = |file: &str, name: &str| Mutant {
            name: name.to_owned(),
            file: file.to_owned(),
            patch: String::new(),
        };
        let listed = vec![
            mutant("a.rs", "a1"),
            mutant("a.rs", "a2"),
            mutant("a.rs", "a3"),
            mutant("b.rs", "b1"),
            mutant("c.rs", "c1"),
            mutant("b.rs", "b2"),
        ];
        let names: Vec<String> = in_turn_by_file(listed)
            .into_iter()
            .map(|m| m.name)
            .collect();
        assert_eq!(names, ["a1", "b1", "c1", "a2", "b2", "a3"]);
    }

    #[test]
    fn refuses_a_listing_that_isn_t_one_or_a_mutant_with_no_diff_rather_than_read_no_mutants() {
        let listings = [
            Value::Null,
            json!({}),
            json!("[]"),
            json!([{ "file": LIB }]),
            json!([{ "name": "x", "file": LIB }]),
        ];
        assert!(listings.iter().all(|listing| {
            parse_mutants(listing)
                .is_err_and(|e| e.to_string().starts_with("not a cargo-mutants listing"))
        }));
    }

    #[test]
    fn reads_the_nothing_printed_for_no_code_to_mutate_as_no_mutants_and_refuses_what_isn_t_json() {
        assert_eq!(
            (
                mutant_listing("").ok(),
                mutant_listing("\n").ok(),
                mutant_listing("[{\"name\":\"x\"}]\n").ok(),
                matches!(
                    mutant_listing("warning: x"),
                    Err(Unreadable::ListingNotJson(_))
                ),
            ),
            (
                Some(json!([])),
                Some(json!([])),
                Some(json!([{ "name": "x" }])),
                true
            )
        );
    }

    #[test]
    fn reads_a_line_of_the_mutated_file_as_the_line_it_was_before() {
        // `@@ -1,3 +1,1 @@`: three lines became one, so every later line moved up two.
        let shrunk = unmutate("@@ -1,3 +1,1 @@\n", LIB);
        let grown = unmutate("@@ -5 +5,3 @@\n", LIB);
        assert_eq!(
            [
                shrunk.line(LIB, 18),
                shrunk.line(LIB, 1),
                shrunk.line("other.rs", 18),
                grown.line(LIB, 4),
                grown.line(LIB, 6),
                grown.line(LIB, 9),
            ],
            [Some(20), None, Some(18), Some(4), None, Some(7)]
        );
    }
}
