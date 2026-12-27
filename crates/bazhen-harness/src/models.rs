//! The models a harness offers, as it lists them itself.

use std::time::Duration;

use bazhen_protocol::names::{Effort, ModelName};

/// How long one question of a harness's list may wait for its answer: short of what the daemon
/// waits on the whole list, so the harness's own failure is the one told.
pub(crate) const ASKED_WITHIN: Duration = Duration::from_secs(9);

/// The most models a list gives.
pub const MODELS_MAX: usize = 200;
/// The longest name one has there, in characters.
pub const MODEL_NAME_MAX: usize = 100;
/// The longest description one has there, in characters.
pub const MODEL_DESCRIPTION_MAX: usize = 500;

/// The most efforts a model is listed with.
pub(crate) const EFFORTS_MAX: usize = 20;

/// One model a launch may name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Model {
    /// What a launch names it by.
    pub id: ModelName,
    pub name: String,
    /// What the harness says of it; none where it says nothing.
    pub description: Option<String>,
    /// The efforts a launch may name with it, in the harness's own order; none where it takes none.
    pub efforts: Vec<Effort>,
}

/// A model as a harness's own list has it, unchecked.
pub(crate) struct Offered<'a> {
    pub(crate) id: &'a str,
    pub(crate) name: Option<&'a str>,
    pub(crate) description: Option<&'a str>,
    pub(crate) efforts: Vec<&'a str>,
}

/// `offered` as a list gives it, in its order: each id once, and only one a launch takes, never
/// cut to fit, and so each of its efforts. A model with no name goes by its id.
pub(crate) fn listed<'a>(offered: impl IntoIterator<Item = Offered<'a>>) -> Vec<Model> {
    let mut models: Vec<Model> = Vec::new();
    for offer in offered {
        let Some(id) = ModelName::parse(offer.id) else {
            continue;
        };
        if models.len() == MODELS_MAX || models.iter().any(|m| m.id == id) {
            continue;
        }
        let name = offer.name.and_then(|name| line(name, MODEL_NAME_MAX));
        models.push(Model {
            name: name.unwrap_or_else(|| id.as_str().to_owned()),
            description: offer
                .description
                .and_then(|d| line(d, MODEL_DESCRIPTION_MAX)),
            efforts: efforts(&offer.efforts),
            id,
        });
    }
    models
}

fn efforts(offered: &[&str]) -> Vec<Effort> {
    let mut efforts: Vec<Effort> = Vec::new();
    for effort in offered.iter().filter_map(|word| Effort::parse(word)) {
        if efforts.len() < EFFORTS_MAX && !efforts.contains(&effort) {
            efforts.push(effort);
        }
    }
    efforts
}

/// `text` on one line, its control characters and runs of space each one space, at most `max`
/// characters; none when blank.
fn line(text: &str, max: usize) -> Option<String> {
    let words: Vec<&str> = text
        .split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|word| !word.is_empty())
        .collect();
    let line: String = words.join(" ").chars().take(max).collect();
    (!line.is_empty()).then_some(line)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn offer<'a>(id: &'a str, name: &'a str, description: &'a str) -> Offered<'a> {
        Offered {
            id,
            name: Some(name),
            description: Some(description),
            efforts: Vec::new(),
        }
    }

    #[test]
    fn lists_each_model_a_launch_takes_once_in_the_harness_order() {
        let long = "m".repeat(101);
        let ids: Vec<String> = listed([
            offer("opus[1m]", "a", ""),
            offer("--version", "an option", ""),
            offer("two words", "a space", ""),
            offer(&long, "longer than a launch takes", ""),
            offer("vendor/model:1", "b", ""),
            offer("opus[1m]", "again", ""),
        ])
        .into_iter()
        .map(|m| format!("{} {}", m.id.as_str(), m.name))
        .collect();
        assert_eq!(ids, ["opus[1m] a", "vendor/model:1 b"]);
    }

    #[test]
    fn lists_with_a_model_each_effort_a_launch_takes_once_in_the_harness_order() {
        let many: Vec<String> = (0..=EFFORTS_MAX).map(|n| format!("e{n}")).collect();
        let offered = |id, efforts| Offered {
            efforts,
            ..offer(id, "", "")
        };
        let models = listed([
            offered("a", vec!["low", "--max", "x high", "high", "low", ""]),
            offered("b", many.iter().map(String::as_str).collect()),
            offered("c", Vec::new()),
        ]);
        let efforts: Vec<Vec<&str>> = models
            .iter()
            .map(|m| m.efforts.iter().map(Effort::as_str).collect())
            .collect();
        let most: Vec<&str> = many.iter().take(EFFORTS_MAX).map(String::as_str).collect();
        assert_eq!(efforts, [vec!["low", "high"], most, Vec::new()]);
    }

    #[test]
    fn gives_a_name_and_description_on_one_bounded_line_and_an_id_for_a_blank_name() {
        let long = "d".repeat(MODEL_DESCRIPTION_MAX + 1);
        let models = listed([
            offer("a", " Opus\n\u{1b}[1m  5 ", &long),
            offer("b", " \n", "\t"),
        ]);
        assert_eq!(
            models
                .iter()
                .map(|m| (m.name.as_str(), m.description.as_ref().map(String::len)))
                .collect::<Vec<_>>(),
            [("Opus [1m 5", Some(MODEL_DESCRIPTION_MAX)), ("b", None)]
        );
    }
}
