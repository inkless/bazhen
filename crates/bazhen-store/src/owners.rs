//! Who owns what in the store: the core everything its migrations make, and each layer what it
//! declares. The store refuses to open with layers whose names, migrations or declarations clash,
//! so the owner a gated statement runs as is one the store checked, and refuses each layer
//! migration that makes, drops or changes what its layer doesn't own, or leaves a foreign key
//! acting across owners: `SQLite` asks no authorizer before a key's action, so the gate would
//! never see that write.

use std::collections::{BTreeMap, BTreeSet};

use bazhen_protocol::events::{EVENT_KINDS, event_kind};
use bazhen_protocol::mail::AttentionKind;
use rusqlite::Connection;

use crate::attention::LAYER_ACTIONS;
use crate::{Migration, Segment};

/// What the store keeps that no migration makes: its ledger, the numbering runner's version, and
/// `SQLite`'s own tables.
fn kept_by_the_store(name: &str) -> bool {
    name == "migrations" || name == "schema_version" || name.starts_with("sqlite_")
}

/// Every name the core's migrations make, in lower case: its tables, views, triggers and indexes,
/// read from an empty database in memory that has run them.
pub(crate) fn core_names(core: &[Migration]) -> rusqlite::Result<BTreeSet<String>> {
    let mut db = Connection::open_in_memory()?;
    for m in core {
        let tx = db.transaction()?;
        tx.execute_batch(m.sql)?;
        if let Some(run) = m.run {
            run(&tx)?;
        }
        tx.commit()?;
    }
    db.prepare("SELECT lower(name) FROM sqlite_master")?
        .query_map((), |row| row.get(0))?
        .collect()
}

/// What `layers` claim that they mayn't, each said in a line: a name the core or another layer
/// has, or one with a `:`, which splits a layer's name from its keys, a migration another segment names too or that runs code, and a table, view or trigger the
/// store or the core keeps or another layer owns.
///
/// # Errors
///
/// `SQLite`'s, running the core's migrations in memory to learn what they make.
pub(crate) fn clashes(core: &[Migration], layers: &[Segment]) -> rusqlite::Result<Vec<String>> {
    let mut out = Vec::new();
    let mut layer_names = BTreeSet::new();
    for layer in layers {
        if layer.name.is_empty() || layer.name == "core" || !layer_names.insert(layer.name) {
            out.push(format!(
                "a layer is named {:?}, as the core or another layer is, or not at all",
                layer.name
            ));
        }
        if layer.name.contains(':') {
            out.push(format!(
                "a layer is named {:?}, with a ':', which splits a layer's name from its keys",
                layer.name
            ));
        }
    }
    let mut migrations: BTreeMap<&str, &str> = BTreeMap::new();
    let segments =
        std::iter::once(("core", core)).chain(layers.iter().map(|l| (l.name, l.migrations)));
    for (segment, list) in segments {
        for m in list {
            if let Some(first) = migrations.insert(m.name, segment) {
                out.push(format!("migration {} is {first}'s and {segment}'s", m.name));
            }
            if segment != "core" && m.run.is_some() {
                out.push(format!(
                    "{segment}'s migration {} runs code, which only the core's may",
                    m.name
                ));
            }
        }
    }
    let mut kinds: BTreeMap<&str, &str> = BTreeMap::new();
    for layer in layers {
        for kind in layer.events {
            if event_kind(kind.name).is_some() {
                out.push(format!(
                    "{} appends {}, a core event type",
                    layer.name, kind.name
                ));
            } else if EVENT_KINDS.iter().any(|core| core.entity == kind.entity) {
                out.push(format!(
                    "{} appends {} about a {}, a core entity",
                    layer.name, kind.name, kind.entity
                ));
            } else if let Some(first) = kinds.insert(kind.name, layer.name) {
                out.push(format!(
                    "{} appends {}, which {first} appends",
                    layer.name, kind.name
                ));
            }
        }
    }
    attention_clashes(layers, &mut out);
    if layers.iter().all(|l| l.owns.is_empty()) {
        return Ok(out);
    }
    let made = core_names(core)?;
    let mut owners: BTreeMap<String, &str> = BTreeMap::new();
    for layer in layers {
        for name in layer.owns {
            let lower = name.to_ascii_lowercase();
            if kept_by_the_store(&lower) {
                out.push(format!(
                    "{} owns {name}, which only the store keeps",
                    layer.name
                ));
            } else if made.contains(&lower) {
                out.push(format!(
                    "{} owns {name}, which a core migration makes",
                    layer.name
                ));
            } else if let Some(first) = owners.insert(lower, layer.name) {
                out.push(format!("{} owns {name}, which {first} owns", layer.name));
            }
        }
    }
    Ok(out)
}

/// What `layers`' kinds of item claim that they mayn't, each said in a line into `out`: no name,
/// one a core kind or another layer's has, and an action but reply and dismiss.
fn attention_clashes(layers: &[Segment], out: &mut Vec<String>) {
    let mut kinds: BTreeMap<&str, &str> = BTreeMap::new();
    for layer in layers {
        for kind in layer.attention {
            if kind.name.is_empty()
                || AttentionKind::KNOWN
                    .iter()
                    .any(|core| core.as_str() == kind.name)
            {
                out.push(format!(
                    "{} raises {:?}, a core kind of item, or one with no name",
                    layer.name, kind.name
                ));
            } else if let Some(first) = kinds.insert(kind.name, layer.name) {
                out.push(format!(
                    "{} raises {}, which {first} raises",
                    layer.name, kind.name
                ));
            }
            for action in kind.actions {
                if !LAYER_ACTIONS.contains(action) {
                    out.push(format!(
                        "{}'s {} offers {action:?}, which a layer's item can't: only reply and \
                         dismiss",
                        layer.name, kind.name
                    ));
                }
            }
        }
    }
}

/// Who owns `name`: the layer of `layers` declaring it, or else the core.
fn owner_of<'s>(layers: &'s [Segment], name: &str) -> &'s str {
    layers
        .iter()
        .find(|l| l.owns.iter().any(|o| o.eq_ignore_ascii_case(name)))
        .map_or("core", |l| l.name)
}

/// Each object of a schema, by type and name, with the SQL that makes it: what the store reads
/// before and after a layer's migration, to see what that migration changed.
pub(crate) type Schema = BTreeMap<(String, String), Option<String>>;

/// The schema `db` holds now.
///
/// # Errors
///
/// `SQLite`'s, reading it.
pub(crate) fn schema(db: &Connection) -> rusqlite::Result<Schema> {
    db.prepare("SELECT type, name, sql FROM sqlite_master")?
        .query_map((), |row| Ok(((row.get(0)?, row.get(1)?), row.get(2)?)))?
        .collect()
}

/// What migration `migration` of the layer named `layer` did to the schema, from `before` to
/// what `db` holds now, that it mayn't, each said in a line: an object it made, dropped or whose
/// SQL it changed that `layer` doesn't own, the store's own aside, and a foreign key of a table it
/// made or changed, pointing at a table of another owner, that acts on a change to the rows it
/// points at. The authorizer sees a rename's old name alone, and a rename rewrites the SQL of what
/// names the table, so it reads the schema after, not the statements.
///
/// # Errors
///
/// `SQLite`'s, reading the schema.
pub(crate) fn left_behind(
    db: &Connection,
    layer: &str,
    migration: &str,
    before: &Schema,
    layers: &[Segment],
) -> rusqlite::Result<Vec<String>> {
    let after = schema(db)?;
    let mut out = Vec::new();
    let mut tables = Vec::new();
    let keys: BTreeSet<&(String, String)> = before.keys().chain(after.keys()).collect();
    for key in keys {
        let (kind, name) = key;
        let did = match (before.get(key), after.get(key)) {
            (None, Some(_)) => "makes",
            (Some(_), None) => "drops",
            (Some(was), Some(is)) if was != is => "changes",
            _ => continue,
        };
        if kind == "table" && after.contains_key(key) {
            tables.push(name);
        }
        if !kept_by_the_store(&name.to_ascii_lowercase()) && owner_of(layers, name) != layer {
            out.push(format!(
                "migration {migration} {did} {kind} {name}, which {layer} doesn't own"
            ));
        }
    }
    for from in tables {
        let keys: Vec<[String; 3]> = db
            .prepare(
                "SELECT \"table\", on_update, on_delete FROM pragma_foreign_key_list(?1) ORDER BY id",
            )?
            .query_map([from], |row| Ok([row.get(0)?, row.get(1)?, row.get(2)?]))?
            .collect::<rusqlite::Result<_>>()?;
        for [to, on_update, on_delete] in keys {
            if owner_of(layers, from) == owner_of(layers, &to) {
                continue;
            }
            for (on, action) in [("update", on_update), ("delete", on_delete)] {
                if action != "NO ACTION" && action != "RESTRICT" {
                    out.push(format!(
                        "migration {migration} leaves {from} keyed to {to}, which another owns, \
                         doing {action} on {on}"
                    ));
                }
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use bazhen_protocol::events::EventKind;

    use super::*;
    use crate::MIGRATIONS;

    const fn migration(name: &'static str, sql: &'static str) -> Migration {
        Migration {
            name,
            sql,
            run: None,
        }
    }

    const NOTES: Migration = migration(
        "2026-12-13-notes",
        "CREATE TABLE notes (id INTEGER PRIMARY KEY) STRICT;",
    );

    fn ran(db: &Connection) -> rusqlite::Result<()> {
        db.execute_batch("")
    }

    #[test]
    fn passes_layers_that_claim_names_of_their_own() {
        let layers = [
            Segment {
                name: "notes",
                owns: &["notes", "recent"],
                migrations: &[NOTES],
                events: &[],
                attention: &[],
            },
            Segment {
                name: "pins",
                owns: &["pins"],
                migrations: &[],
                events: &[],
                attention: &[],
            },
        ];
        assert_eq!(clashes(MIGRATIONS, &layers).unwrap(), Vec::<String>::new());
    }

    #[test]
    fn names_each_claim_a_layer_mayn_t_make_and_both_segments_of_a_migration_named_twice() {
        const CODE: Migration = Migration {
            run: Some(ran),
            ..migration("2026-12-13-code", "")
        };
        const CORE_NAMED: Migration = migration(MIGRATIONS[0].name, "");
        let layers = [
            Segment {
                name: "notes",
                owns: &[
                    "notes",
                    "Terminals",
                    "events",
                    "migrations",
                    "sqlite_sequence",
                ],
                migrations: &[NOTES, CODE],
                events: &[],
                attention: &[],
            },
            Segment {
                name: "notes",
                owns: &["NOTES", "schema_version"],
                migrations: &[NOTES, CORE_NAMED],
                events: &[],
                attention: &[],
            },
            Segment {
                name: "core",
                owns: &[],
                migrations: &[],
                events: &[],
                attention: &[],
            },
        ];
        assert_eq!(
            clashes(MIGRATIONS, &layers).unwrap(),
            [
                "a layer is named \"notes\", as the core or another layer is, or not at all",
                "a layer is named \"core\", as the core or another layer is, or not at all",
                "notes's migration 2026-12-13-code runs code, which only the core's may",
                "migration 2026-12-13-notes is notes's and notes's",
                &format!("migration {} is core's and notes's", MIGRATIONS[0].name),
                "notes owns Terminals, which a core migration makes",
                "notes owns events, which a core migration makes",
                "notes owns migrations, which only the store keeps",
                "notes owns sqlite_sequence, which only the store keeps",
                "notes owns NOTES, which notes owns",
                "notes owns schema_version, which only the store keeps",
            ]
        );
    }

    #[test]
    fn refuses_a_layer_whose_name_holds_the_colon_its_keys_are_split_from_it_by() {
        let named = |name: &'static str| Segment {
            name,
            owns: &[],
            migrations: &[],
            events: &[],
            attention: &[],
        };
        assert_eq!(
            clashes(MIGRATIONS, &[named("work:x"), named("work"), named("a:")]).unwrap(),
            [
                "a layer is named \"work:x\", with a ':', which splits a layer's name from its keys",
                "a layer is named \"a:\", with a ':', which splits a layer's name from its keys",
            ]
        );
    }

    #[test]
    fn refuses_a_layer_raising_a_core_kind_another_layer_s_or_one_offering_more_than_reply_or_dismiss()
     {
        use bazhen_protocol::mail::AttentionAction;

        use crate::AttentionKindSpec;

        const fn kind(
            name: &'static str,
            actions: &'static [AttentionAction],
        ) -> AttentionKindSpec {
            AttentionKindSpec {
                name,
                summary: "s",
                actions,
                held: false,
            }
        }
        const NOTES: &[AttentionKindSpec] = &[
            kind(
                "note.stale",
                &[AttentionAction::Reply, AttentionAction::Dismiss],
            ),
            kind("escalation", &[AttentionAction::Dismiss]),
            kind("", &[]),
            kind(
                "note.lost",
                &[AttentionAction::Allow, AttentionAction::Resend],
            ),
        ];
        const OTHER: &[AttentionKindSpec] = &[kind("note.stale", &[])];
        let layer = |name: &'static str, attention: &'static [AttentionKindSpec]| Segment {
            name,
            owns: &[],
            migrations: &[],
            events: &[],
            attention,
        };
        assert_eq!(
            clashes(MIGRATIONS, &[layer("notes", NOTES), layer("other", OTHER)]).unwrap(),
            [
                "notes raises \"escalation\", a core kind of item, or one with no name",
                "notes raises \"\", a core kind of item, or one with no name",
                "notes's note.lost offers Allow, which a layer's item can't: only reply and dismiss",
                "notes's note.lost offers Resend, which a layer's item can't: only reply and dismiss",
                "other raises note.stale, which notes raises",
            ]
        );
    }

    #[test]
    fn refuses_a_layer_appending_a_core_event_type_one_about_a_core_entity_or_another_layer_s() {
        const KEPT: EventKind = EventKind {
            name: "note.kept",
            entity: "note",
            streamed: &[],
        };
        const CREATED: EventKind = EventKind {
            name: "task.created",
            entity: "task",
            streamed: &[],
        };
        const RENAMED: EventKind = EventKind {
            name: "note.renamed_terminal",
            entity: "terminal",
            streamed: &[],
        };
        let layers = [
            Segment {
                name: "notes",
                owns: &[],
                migrations: &[],
                events: &[KEPT, CREATED, RENAMED],
                attention: &[],
            },
            Segment {
                name: "pins",
                owns: &[],
                migrations: &[],
                events: &[KEPT],
                attention: &[],
            },
        ];
        assert_eq!(
            clashes(MIGRATIONS, &layers).unwrap(),
            [
                "notes appends task.created, a core event type",
                "notes appends note.renamed_terminal about a terminal, a core entity",
                "pins appends note.kept, which notes appends",
            ]
        );
    }
}
