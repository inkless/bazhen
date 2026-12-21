//! What the layers shipped: each migration and event type a build of the daemon has carried, one
//! JSON line each in a golden its binary's tests hold the layers it runs to, and that standards
//! hold append-only. A database runs a migration it hasn't recorded by name, and the log keeps an
//! event by its type's name, so what a name meant when it shipped is what it means for good.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::Segment;

/// One line of the golden: a layer's migration with its SQL, or one of its event types with the
/// entity it is about.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Line {
    layer: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    migration: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sql: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    event: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    entity: Option<String>,
}

/// What a line names, the layer first, then "migration" or "event", then its name.
type Key = (String, &'static str, String);

impl Line {
    /// What it names, and what that has to stay: a migration's SQL or an event type's entity.
    fn entry(self) -> Option<(Key, String)> {
        match (self.migration, self.sql, self.event, self.entity) {
            (Some(name), Some(sql), None, None) => Some(((self.layer, "migration", name), sql)),
            (None, None, Some(name), Some(entity)) => Some(((self.layer, "event", name), entity)),
            _ => None,
        }
    }

    /// The line naming `key` as `value`, as the golden writes it.
    fn of((layer, what, name): &Key, value: &str) -> String {
        let line = if *what == "migration" {
            Self {
                layer: layer.clone(),
                migration: Some(name.clone()),
                sql: Some(value.to_owned()),
                ..Self::default()
            }
        } else {
            Self {
                layer: layer.clone(),
                event: Some(name.clone()),
                entity: Some(value.to_owned()),
                ..Self::default()
            }
        };
        serde_json::to_string(&line).unwrap_or_default()
    }
}

/// Each migration and event type of `layers`, in their order, with what it has to stay.
fn built(layers: &[Segment]) -> Vec<(Key, &'static str)> {
    let mut out = Vec::new();
    for layer in layers {
        for m in layer.migrations {
            out.push((
                (layer.name.to_owned(), "migration", m.name.to_owned()),
                m.sql,
            ));
        }
        for kind in layer.events {
            out.push((
                (layer.name.to_owned(), "event", kind.name.to_owned()),
                kind.entity,
            ));
        }
    }
    out
}

/// How `layers` differ from `golden`, the record of what shipped, each said in a line: a line
/// that isn't a layer's migration or event type, or names one again; a migration, event type or
/// layer it records that `layers` have no longer; one whose SQL or entity changed; and one of
/// `layers`' it doesn't record yet, with the line that appends it. Lines are matched by name, not
/// place, so one layer's line may follow a later layer's.
#[doc(hidden)]
#[must_use]
pub fn unlike_shipped(layers: &[Segment], golden: &str) -> Vec<String> {
    let built = built(layers);
    let now: BTreeMap<&Key, &str> = built.iter().map(|(key, value)| (key, *value)).collect();
    let mut out = Vec::new();
    let mut shipped: BTreeMap<Key, usize> = BTreeMap::new();
    for (i, text) in golden.lines().enumerate() {
        let n = i + 1;
        let Some((key, value)) = serde_json::from_str::<Line>(text)
            .ok()
            .and_then(Line::entry)
        else {
            out.push(format!(
                "line {n} of the golden isn't one layer's migration or event type, written out \
                 whole"
            ));
            continue;
        };
        let (layer, what, name) = &key;
        if let Some(first) = shipped.get(&key) {
            out.push(format!(
                "line {n} names {layer}'s {what} {name}, which line {first} names"
            ));
            continue;
        }
        match now.get(&key) {
            None => out.push(format!(
                "{layer}'s {what} {name} shipped, and the build has it no longer: what shipped \
                 stays, as databases and logs hold it"
            )),
            Some(built) if *built != value => out.push(format!(
                "{layer}'s {what} {name} changed after it shipped: what shipped never changes, so \
                 add a new one"
            )),
            Some(_) => {}
        }
        shipped.insert(key, n);
    }
    for (key, value) in &built {
        if !shipped.contains_key(key) {
            let (layer, what, name) = key;
            out.push(format!(
                "{layer}'s {what} {name} is on no line of the golden: append {}",
                Line::of(key, value)
            ));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use bazhen_protocol::events::EventKind;

    use super::*;
    use crate::Migration;

    const NOTES: Migration = Migration {
        name: "2026-12-13-notes",
        sql: "CREATE TABLE notes (id INTEGER PRIMARY KEY) STRICT;",
        run: None,
    };

    const PINS: Migration = Migration {
        name: "2026-12-14-pins",
        sql: "CREATE TABLE pins (id INTEGER PRIMARY KEY) STRICT;",
        run: None,
    };

    const KEPT: EventKind = EventKind {
        name: "note.kept",
        entity: "note",
        streamed: &["title"],
        human: bazhen_protocol::events::HumanActor::User,
    };

    const fn layer(
        name: &'static str,
        migrations: &'static [Migration],
        events: &'static [EventKind],
    ) -> Segment {
        Segment {
            name,
            owns: &[],
            adopts: &[],
            migrations,
            events,
            attention: &[],
        }
    }

    const LAYERS: [Segment; 2] = [
        layer("notes", &[NOTES, PINS], &[KEPT]),
        layer("pins", &[], &[]),
    ];

    const NOTES_LINE: &str = r#"{"layer":"notes","migration":"2026-12-13-notes","sql":"CREATE TABLE notes (id INTEGER PRIMARY KEY) STRICT;"}"#;
    const PINS_LINE: &str = r#"{"layer":"notes","migration":"2026-12-14-pins","sql":"CREATE TABLE pins (id INTEGER PRIMARY KEY) STRICT;"}"#;
    const KEPT_LINE: &str = r#"{"layer":"notes","event":"note.kept","entity":"note"}"#;

    fn golden(lines: &[&str]) -> String {
        lines.iter().flat_map(|line| [line, "\n"]).collect()
    }

    #[test]
    fn passes_a_golden_naming_each_shipped_entry_as_built_in_any_order() {
        assert_eq!(
            unlike_shipped(&LAYERS, &golden(&[KEPT_LINE, NOTES_LINE, PINS_LINE])),
            Vec::<String>::new()
        );
        assert_eq!(unlike_shipped(&[], ""), Vec::<String>::new());
    }

    #[test]
    fn names_a_shipped_migration_event_type_or_layer_the_build_has_no_longer() {
        let gone = [layer("notes", &[NOTES], &[]), layer("pins", &[], &[])];
        assert_eq!(
            unlike_shipped(&gone, &golden(&[NOTES_LINE, PINS_LINE, KEPT_LINE])),
            [
                "notes's migration 2026-12-14-pins shipped, and the build has it no longer: what \
                 shipped stays, as databases and logs hold it",
                "notes's event note.kept shipped, and the build has it no longer: what shipped \
                 stays, as databases and logs hold it",
            ]
        );
        assert_eq!(
            unlike_shipped(&[], &golden(&[NOTES_LINE])),
            [
                "notes's migration 2026-12-13-notes shipped, and the build has it no longer: what \
              shipped stays, as databases and logs hold it"
            ]
        );
    }

    #[test]
    fn names_a_shipped_migration_or_event_type_the_build_changed() {
        const EDITED: Migration = Migration {
            sql: "CREATE TABLE notes (id INTEGER PRIMARY KEY, body TEXT) STRICT;",
            ..NOTES
        };
        const MOVED: EventKind = EventKind {
            entity: "task",
            ..KEPT
        };
        let changed = [layer("notes", &[EDITED, PINS], &[MOVED])];
        assert_eq!(
            unlike_shipped(&changed, &golden(&[NOTES_LINE, PINS_LINE, KEPT_LINE])),
            [
                "notes's migration 2026-12-13-notes changed after it shipped: what shipped never \
                 changes, so add a new one",
                "notes's event note.kept changed after it shipped: what shipped never changes, so \
                 add a new one",
            ]
        );
    }

    #[test]
    fn names_each_built_entry_the_golden_lacks_with_the_line_that_appends_it() {
        let found = unlike_shipped(&LAYERS, &golden(&[NOTES_LINE]));
        assert_eq!(
            found,
            [
                format!(
                    "notes's migration 2026-12-14-pins is on no line of the golden: append \
                     {PINS_LINE}"
                ),
                format!("notes's event note.kept is on no line of the golden: append {KEPT_LINE}"),
            ]
        );
        let appended = golden(&[NOTES_LINE, PINS_LINE, KEPT_LINE]);
        assert_eq!(unlike_shipped(&LAYERS, &appended), Vec::<String>::new());
    }

    #[test]
    fn names_a_line_that_is_no_entry_or_names_one_already_named() {
        let bad = golden(&[
            NOTES_LINE,
            "",
            r#"{"layer":"notes","migration":"2026-12-14-pins"}"#,
            r#"{"layer":"notes","event":"note.kept","entity":"note","sql":"x"}"#,
            r#"{"layer":"notes","event":"note.kept","entity":"note","streamed":[]}"#,
            "{",
            PINS_LINE,
            KEPT_LINE,
            NOTES_LINE,
        ]);
        let no_entry = |n: usize| {
            format!(
                "line {n} of the golden isn't one layer's migration or event type, written out \
                 whole"
            )
        };
        assert_eq!(
            unlike_shipped(&LAYERS, &bad),
            [
                no_entry(2),
                no_entry(3),
                no_entry(4),
                no_entry(5),
                no_entry(6),
                "line 9 names notes's migration 2026-12-13-notes, which line 1 names".to_owned(),
            ]
        );
    }
}
