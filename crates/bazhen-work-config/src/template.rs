//! A prompt template: text with `{{name}}` placeholders, each from a set its kind fixes. It has no
//! conditions, loops or includes, so a template can only say something, never run anything. Nor
//! has it an escape: every `{{` opens a placeholder, so a template can't hold a literal `{{`.

use bazhen_protocol::text::{is_js_space, trim};

/// The prompts Bazhen composes from a template, by the name of the template's file, each with the
/// names it fills in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// What every agent is told of Bazhen, but a Minimal one.
    Bazhen,
    /// What an agent launched from a preset is told: Bazhen's text, then its preset.
    Preset,
    /// What a Minimal agent is told of Bazhen in place of that, the same words for each.
    Minimal,
    /// What an agent is sent when another sends it a message: the sender, then its words.
    AgentMail,
}

impl Kind {
    pub const ALL: [Self; 4] = [Self::Bazhen, Self::Preset, Self::Minimal, Self::AgentMail];

    /// Its file's name in the config folder's `prompts/`, less `.md`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Bazhen => "bazhen",
            Self::Preset => "preset",
            Self::Minimal => "minimal",
            Self::AgentMail => "agent-mail",
        }
    }

    /// The placeholders it fills in.
    #[must_use]
    pub const fn names(self) -> &'static [&'static str] {
        match self {
            Self::Bazhen => &["folder"],
            Self::Preset => &["bazhen", "title", "prompt"],
            Self::Minimal => &[],
            Self::AgentMail => &["sender", "from", "message"],
        }
    }

    /// The placeholders a template of its kind must place: without them what it composes would
    /// say nothing of what it is for.
    #[must_use]
    pub const fn required(self) -> &'static [&'static str] {
        match self {
            Self::Bazhen | Self::Preset | Self::Minimal => &[],
            Self::AgentMail => &["sender", "message"],
        }
    }

    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.name() == name)
    }
}

/// The longest placeholder name read as one; longer is taken for text that isn't a placeholder.
const NAME_MAX: usize = 32;

#[derive(Clone, PartialEq, Eq)]
enum Part {
    Text(String),
    Name(&'static str),
}

/// A template, checked against its kind's names and split at its placeholders.
#[derive(Clone, PartialEq, Eq)]
pub struct Template {
    kind: Kind,
    parts: Vec<Part>,
}

/// A template is text an agent is told: it shows only its kind and how long it is.
impl std::fmt::Debug for Template {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Template")
            .field("kind", &self.kind)
            .field("parts", &self.parts.len())
            .finish()
    }
}

/// Why a template's text isn't one, by the line of the `{{` it stops at. It never names a
/// placeholder it doesn't take, nor quotes the text around it: what a person typed in the file is
/// theirs, and a problem reaches agents.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// A `{{` with no name of lowercase letters or `-` and `}}` after it.
    Unclosed { line: usize },
    /// A placeholder its kind doesn't fill in.
    Unknown { line: usize },
    /// No placeholder `name`, which its kind must place.
    Lacks { name: &'static str },
}

impl Refused {
    #[must_use]
    pub fn problem(self, kind: Kind) -> String {
        match self {
            Self::Unclosed { line } => format!(
                "line {line}: a {{{{ that starts no placeholder: a placeholder is a name of \
                 lowercase letters or -, then }}}}"
            ),
            Self::Unknown { line } => format!(
                "line {line}: a placeholder this template doesn't take; it takes {}",
                taken(kind)
            ),
            Self::Lacks { name } => {
                format!("it leaves out {{{{{name}}}}}, which this prompt must place")
            }
        }
    }
}

fn taken(kind: Kind) -> String {
    let names: Vec<String> = kind
        .names()
        .iter()
        .map(|n| format!("{{{{{n}}}}}"))
        .collect();
    match names.as_slice() {
        [] => "none".to_owned(),
        [one] => one.clone(),
        [most @ .., last] => format!("{} and {last}", most.join(", ")),
    }
}

impl Template {
    /// The template `bytes` hold, trimmed, as `kind`'s. Bytes that aren't UTF-8 read as U+FFFD, as
    /// a preset file's do.
    ///
    /// # Errors
    ///
    /// The first `{{` that starts no placeholder, or the first placeholder `kind` doesn't fill in,
    /// or else the first placeholder `kind` must place that it leaves out.
    pub fn parse(kind: Kind, bytes: &[u8]) -> Result<Self, Refused> {
        let text = String::from_utf8_lossy(bytes);
        let mut rest = trim(&text);
        let mut line = 1 + text.matches('\n').count()
            - text.trim_start_matches(is_js_space).matches('\n').count();
        let mut parts = Vec::new();
        while let Some((before, after)) = rest.split_once("{{") {
            line += before.matches('\n').count();
            if !before.is_empty() {
                parts.push(Part::Text(before.to_owned()));
            }
            let (name, then) = after
                .split_once("}}")
                .filter(|(name, _)| {
                    (1..=NAME_MAX).contains(&name.len())
                        && name.bytes().all(|b| b.is_ascii_lowercase() || b == b'-')
                })
                .ok_or(Refused::Unclosed { line })?;
            let known = kind
                .names()
                .iter()
                .find(|n| **n == name)
                .ok_or(Refused::Unknown { line })?;
            parts.push(Part::Name(known));
            rest = then;
        }
        if !rest.is_empty() {
            parts.push(Part::Text(rest.to_owned()));
        }
        let template = Self { kind, parts };
        match kind
            .required()
            .iter()
            .find(|name| !template.parts.contains(&Part::Name(name)))
        {
            Some(name) => Err(Refused::Lacks { name }),
            None => Ok(template),
        }
    }

    /// A template of `kind` that says nothing.
    #[must_use]
    pub const fn empty(kind: Kind) -> Self {
        Self {
            kind,
            parts: Vec::new(),
        }
    }

    #[must_use]
    pub const fn kind(&self) -> Kind {
        self.kind
    }

    /// The names of its kind it leaves out.
    #[must_use]
    pub fn omits(&self) -> Vec<&'static str> {
        self.kind
            .names()
            .iter()
            .copied()
            .filter(|name| !self.parts.contains(&Part::Name(name)))
            .collect()
    }

    /// Its text, each placeholder replaced by its value in `values`, a name it has none for by
    /// nothing.
    #[must_use]
    pub fn render(&self, values: &[(&str, &str)]) -> String {
        self.rendered(values).map(|(_, text)| text).collect()
    }

    /// The same text in its parts, each with the placeholder whose value it is, or none for the
    /// template's own words.
    pub fn rendered<'a>(
        &'a self,
        values: &'a [(&str, &str)],
    ) -> impl Iterator<Item = (Option<&'static str>, &'a str)> {
        self.parts.iter().map(|part| match part {
            Part::Text(text) => (None, text.as_str()),
            Part::Name(name) => {
                let value = values.iter().find(|(n, _)| n == name);
                (Some(*name), value.map_or("", |(_, value)| *value))
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fills_each_placeholder_once_per_use_and_keeps_the_text_between_as_written() {
        let template =
            Template::parse(Kind::Preset, b"  {{title}}: {{prompt}} / {{title}}\n").unwrap();
        assert_eq!(
            template.render(&[("title", "Lead"), ("prompt", "{{bazhen}} stays")]),
            "Lead: {{bazhen}} stays / Lead"
        );
    }

    #[test]
    fn refuses_a_placeholder_its_kind_doesn_t_take_by_its_line_naming_those_it_does() {
        let refused =
            Template::parse(Kind::Preset, b"\n\n## {{title}}\n\nthen {{task}}").unwrap_err();
        assert_eq!(
            refused.problem(Kind::Preset),
            "line 5: a placeholder this template doesn't take; it takes {{bazhen}}, {{title}} and \
             {{prompt}}"
        );
        assert_eq!(
            Template::parse(Kind::Bazhen, b"{{title}}")
                .unwrap_err()
                .problem(Kind::Bazhen),
            "line 1: a placeholder this template doesn't take; it takes {{folder}}"
        );
    }

    #[test]
    fn refuses_a_brace_pair_that_starts_no_placeholder_by_its_line() {
        for text in [
            "a {{ b",
            "{{Title}}",
            "{{ title }}",
            "{{}}",
            "{{secret text here}}",
        ] {
            assert_eq!(
                Template::parse(Kind::Preset, text.as_bytes()),
                Err(Refused::Unclosed { line: 1 }),
                "{text}"
            );
        }
        let long = format!("x\n{{{{{}}}}}", "a".repeat(NAME_MAX + 1));
        assert_eq!(
            Template::parse(Kind::Preset, long.as_bytes()),
            Err(Refused::Unclosed { line: 2 })
        );
    }

    #[test]
    fn says_which_names_a_template_leaves_out() {
        let template = Template::parse(Kind::Preset, b"## {{title}}").unwrap();
        assert_eq!(template.omits(), ["bazhen", "prompt"]);
    }
}
