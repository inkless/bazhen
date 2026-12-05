use regex_automata::meta::Regex;
use regex_automata::util::syntax;

use crate::finding::Finding;

/// `source` built over bytes, ASCII only: `\s`, `\w` and `\b` as JavaScript reads them.
pub(crate) fn regex(source: &str) -> Result<Regex, String> {
    Regex::builder()
        .syntax(syntax::Config::new().unicode(false).utf8(false))
        .build(source)
        .map_err(|error| format!("{source} isn't a pattern: {error}"))
}

/// The finding for a family whose patterns didn't build: it judges nothing, so it fails.
pub(crate) fn unbuilt(module: &str, why: &str) -> Finding {
    Finding::new(
        "standards.pattern",
        format!("crates/bazhen-standards/src/{module}.rs"),
        why.to_owned(),
    )
}

/// Whether `re` matches anywhere in `text`.
pub(crate) fn found(re: &Regex, text: &str) -> bool {
    re.is_match(text.as_bytes())
}

/// The text of each match of `re` in `text`, left to right.
pub(crate) fn matches<'t>(re: &Regex, text: &'t str) -> Vec<&'t str> {
    re.find_iter(text.as_bytes())
        .filter_map(|m| text.get(m.range()))
        .collect()
}

/// `text` split at each match of `re`.
pub(crate) fn split<'t>(re: &Regex, text: &'t str) -> Vec<&'t str> {
    let mut parts = Vec::new();
    let mut from = 0;
    for m in re.find_iter(text.as_bytes()) {
        parts.push(text.get(from..m.start()).unwrap_or_default());
        from = m.end();
    }
    parts.push(text.get(from..).unwrap_or_default());
    parts
}

/// The text of group `group` of `re`'s first match in `text`, with the match, if it matched.
pub(crate) fn groups<'t>(re: &Regex, text: &'t str) -> Option<Vec<Option<&'t str>>> {
    let mut caps = re.create_captures();
    re.captures(text.as_bytes(), &mut caps);
    if !caps.is_match() {
        return None;
    }
    Some(
        (0..caps.group_len())
            .map(|i| caps.get_group(i).and_then(|span| text.get(span.range())))
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_classes_as_javascript_does_and_splits_and_captures() {
        let words = regex(r"\b\w+\b").unwrap();
        assert_eq!(matches(&words, "a é-b"), ["a", "b"]);
        assert_eq!(split(&regex(";").unwrap(), "a;b;"), ["a", "b", ""]);
        let pair = regex(r"(\d+)/(\d+)?").unwrap();
        assert_eq!(
            groups(&pair, "x 2/"),
            Some(vec![Some("2/"), Some("2"), None])
        );
        assert_eq!(groups(&pair, "x"), None);
        assert!(regex("(").is_err());
    }
}
