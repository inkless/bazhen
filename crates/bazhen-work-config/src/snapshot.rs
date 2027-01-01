//! The configuration in force at one read: the presets, the prompts, and what was wrong with the
//! files, and the text each prompt composes.

use bazhen_core::presets::PresetBook;
use bazhen_protocol::names::{AgentName, ComputerName, Preset};
use bazhen_protocol::presets::{FOLDER, NAME, PartOf, PresetProblem};
use bazhen_protocol::text::{literal, quote_note};
use bazhen_protocol::told::ToldOf;

use crate::template::Template;

pub struct Snapshot {
    pub(crate) book: PresetBook,
    pub(crate) problems: Vec<PresetProblem>,
    pub(crate) notices: Vec<PresetProblem>,
    pub(crate) bazhen: Template,
    pub(crate) preset: Template,
    pub(crate) minimal: Template,
    pub(crate) agent_mail: Template,
    /// The user's own words for every agent, trimmed, as they wrote them; empty where there are none.
    pub(crate) own: String,
}

/// Its prompts are what agents are told: it shows the presets and the files' problems, and only how
/// long each prompt is.
impl std::fmt::Debug for Snapshot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Snapshot")
            .field("book", &self.book)
            .field("problems", &self.problems)
            .field("notices", &self.notices)
            .field("bazhen", &self.bazhen)
            .field("preset", &self.preset)
            .field("minimal", &self.minimal)
            .field("agent_mail", &self.agent_mail)
            .field("own", &self.own.len())
            .finish()
    }
}

/// Whether `name` is `part` of a preset's `notesFolder` with an agent's name in it.
fn fits(part: &str, name: &str) -> bool {
    let named = part.matches(NAME).count();
    let Some(at) = part.find(NAME) else {
        return part == name;
    };
    let written = part.len() - named * NAME.len();
    name.len()
        .checked_sub(written)
        .and_then(|left| name.get(at..at + left / named))
        .is_some_and(|agent| AgentName::parse(agent).is_ok() && part.replace(NAME, agent) == name)
}

impl Snapshot {
    /// The presets in force.
    #[must_use]
    pub const fn book(&self) -> &PresetBook {
        &self.book
    }

    /// Each file whose text wasn't taken, and why.
    #[must_use]
    pub fn problems(&self) -> &[PresetProblem] {
        &self.problems
    }

    /// Each file taken as written that a human may not have meant to write so.
    #[must_use]
    pub fn notices(&self) -> &[PresetProblem] {
        &self.notices
    }

    /// Bazhen's text for every agent, which holds [`FOLDER`] where the agent's folder goes.
    #[must_use]
    pub fn shared(&self) -> String {
        self.bazhen.render(&[("folder", FOLDER)])
    }

    /// Bazhen's few words for a Minimal agent; empty where they say nothing.
    #[must_use]
    pub fn minimal(&self) -> String {
        self.minimal.render(&[])
    }

    /// The user's own words for every agent, told last and as they wrote them; empty for none.
    #[must_use]
    pub fn own(&self) -> &str {
        &self.own
    }

    /// The prompt an agent launched from `preset` starts with: Bazhen's text alone for none, or for a
    /// preset no file defines now and that wasn't renamed. It holds [`FOLDER`] where the agent's folder
    /// goes and [`NAME`] where its name does, which only its launch knows.
    #[must_use]
    pub fn launch_prompt(&self, preset: Option<&Preset>) -> String {
        let parts = self.launch_parts(preset);
        parts.into_iter().map(|(_, text)| text).collect()
    }

    /// The parts that make that prompt one after another, and whose words each is.
    ///
    /// The folder its preset has it keep notes in is said after the user's templates, so that no
    /// template of theirs leaves it out; a blank one still tells the agent nothing of its preset.
    /// The user's own words come last, and hold no placeholder: what looks like one is theirs.
    #[must_use]
    pub fn launch_parts(&self, preset: Option<&Preset>) -> Vec<(PartOf, String)> {
        let mut parts = self.parts_of_templates(preset);
        parts.retain(|(_, text)| self.own.is_empty() || !text.is_empty());
        if let Some(own) = self.own_after(parts.is_empty()) {
            parts.push((PartOf::Own, own));
        }
        parts
    }

    /// The parts of what a Minimal agent starts with: a few words on Bazhen, then the user's own for
    /// every agent; none where neither says anything.
    #[must_use]
    pub fn minimal_parts(&self) -> Vec<(ToldOf, String)> {
        let words = Some(self.minimal()).filter(|text| !text.is_empty());
        let own = self.own_after(words.is_none());
        let words = words.map(|text| (ToldOf::Minimal, text));
        words
            .into_iter()
            .chain(own.map(|text| (ToldOf::Own, text)))
            .collect()
    }

    /// The user's own words, if there are any, apart from what is before them unless they are
    /// `first`.
    fn own_after(&self, first: bool) -> Option<String> {
        let apart = if first { "" } else { "\n\n" };
        (!self.own.is_empty()).then(|| format!("{apart}{}", self.own))
    }

    /// The parts that come of the templates and the preset.
    fn parts_of_templates(&self, preset: Option<&Preset>) -> Vec<(PartOf, String)> {
        let bazhen = self.shared();
        let Some(definition) = preset.and_then(|preset| self.book.held(preset)) else {
            return vec![(PartOf::Shared, bazhen)];
        };
        let values = [
            ("bazhen", bazhen.as_str()),
            ("title", &definition.title),
            ("prompt", &definition.prompt),
        ];
        let mut parts: Vec<(PartOf, String)> = Vec::new();
        for (name, text) in self.preset.rendered(&values) {
            let of = match name {
                Some("bazhen") => PartOf::Shared,
                _ => PartOf::Preset,
            };
            match parts.last_mut() {
                _ if text.is_empty() => {}
                Some((last, said)) if *last == of => said.push_str(text),
                _ => parts.push((of, text.to_owned())),
            }
        }
        if let Some(below) = &definition.notes_folder
            && !parts.is_empty()
        {
            let told = format!("\n\nYour own folder: {FOLDER}/{below}");
            parts.push((PartOf::Folder, told));
        }
        parts
    }

    /// Where an agent launched from `preset` as `name` keeps notes of its own, below the folder of
    /// its project's agents, if its preset has it keep any.
    #[must_use]
    pub fn notes_folder(&self, preset: &Preset, name: &AgentName) -> Option<String> {
        let below = self.book.held(preset)?.notes_folder.as_ref()?;
        Some(below.replace(NAME, name.as_str()))
    }

    /// Whether an agent of some preset would keep notes of its own in a folder within `folders`, the
    /// names of the folders down from its project's, and not in that folder itself.
    #[must_use]
    pub fn leads_to_notes(&self, folders: &[&str]) -> bool {
        self.book.presets().iter().any(|preset| {
            preset.notes_folder.as_ref().is_some_and(|below| {
                let parts: Vec<&str> = below.split('/').collect();
                parts.len() > folders.len()
                    && parts
                        .iter()
                        .zip(folders)
                        .all(|(part, name)| fits(part, name))
            })
        })
    }

    /// What an agent is sent when another sends it `mail`. Each line of the sender's words is
    /// quoted, and its folder is one quoted value, before a template places them, so no template
    /// lets what an agent wrote pass for Bazhen's own words.
    #[must_use]
    pub fn agent_mail(&self, mail: &AgentMail<'_>) -> String {
        let AgentMail {
            from,
            name,
            place,
            body,
        } = *mail;
        // Where an answer goes, as the command that sends it takes it.
        let (place, to) = match place {
            MailPlace::Here { harness, cwd } => {
                (format!("{harness}, {}", literal(cwd)), from.to_owned())
            }
            MailPlace::Away { on } => {
                (format!("on the computer {on}"), format!("{from} --on {on}"))
            }
        };
        let sender = if name.is_empty() {
            format!("agent {from} ({place})")
        } else {
            format!("{name} ({from}, {place})")
        };
        self.agent_mail.render(&[
            ("sender", &sender),
            ("from", &to),
            ("message", &quote_note(body)),
        ])
    }
}

/// One agent's message to another: who sent it, and its words.
#[derive(Clone, Copy)]
pub struct AgentMail<'a> {
    /// The sender's id.
    pub from: &'a str,
    /// The sender's name; empty for an agent from before agents had names.
    pub name: &'a str,
    pub place: MailPlace<'a>,
    pub body: &'a str,
}

/// Where the sender of a message is.
#[derive(Clone, Copy)]
pub enum MailPlace<'a> {
    Here {
        harness: &'a str,
        /// The folder the sender was started in.
        cwd: &'a str,
    },
    /// On another computer, which goes by this name here.
    Away { on: &'a ComputerName },
}

/// By its harness or its computer: its folder may name what a person typed.
impl std::fmt::Debug for MailPlace<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Here { harness, .. } => harness,
            Self::Away { on } => on.as_str(),
        })
    }
}

/// Its words are the sender's, and its folder may name what a person typed: it shows the sender
/// and how long the words are.
impl std::fmt::Debug for AgentMail<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentMail")
            .field("from", &self.from)
            .field("place", &self.place)
            .field("body", &self.body.len())
            .finish_non_exhaustive()
    }
}
