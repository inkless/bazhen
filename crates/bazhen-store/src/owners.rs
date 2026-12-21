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

/// An empty database in memory that has run the core's migrations.
fn core_db(core: &[Migration]) -> rusqlite::Result<Connection> {
    let mut db = Connection::open_in_memory()?;
    for m in core {
        let tx = db.transaction()?;
        tx.execute_batch(m.sql)?;
        if let Some(run) = m.run {
            run(&tx)?;
        }
        tx.commit()?;
    }
    Ok(db)
}

/// Every name `db`'s schema has, in lower case: its tables, views, triggers and indexes, which
/// for the core's are what its migrations make.
fn names(db: &Connection) -> rusqlite::Result<BTreeSet<String>> {
    db.prepare("SELECT lower(name) FROM sqlite_master")?
        .query_map((), |row| row.get(0))?
        .collect()
}

/// The core's tables of `db` keyed to `table` that act on a change to its rows, each with what
/// it does and on what.
fn acting_on(db: &Connection, table: &str) -> rusqlite::Result<Vec<(String, String, String)>> {
    db.prepare(
        "SELECT m.name, f.on_update, f.on_delete
         FROM sqlite_master m, pragma_foreign_key_list(m.name) f
         WHERE m.type = 'table' AND f.\"table\" = ?1 COLLATE NOCASE ORDER BY m.name, f.id",
    )?
    .query_map([table], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
    .collect::<rusqlite::Result<Vec<(String, String, String)>>>()
    .map(|keys| {
        keys.into_iter()
            .flat_map(|(from, on_update, on_delete)| {
                [("update", on_update), ("delete", on_delete)]
                    .into_iter()
                    .filter(|(_, action)| action != "NO ACTION" && action != "RESTRICT")
                    .map(move |(on, action)| (from.clone(), action, on.to_owned()))
            })
            .collect()
    })
}

/// What `layers` claim that they mayn't, each said in a line: a name the core or another layer
/// has, or one with a `:`, which splits a layer's name from its keys, a migration another segment
/// names too or that runs code, a table, view or trigger the store or the core keeps, but a core
/// table it adopts, or another layer owns, and a table it adopts but doesn't own, that no core
/// migration makes, that proves or answers a caller, or that a core table acts on a change to.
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
    ownership_clashes(core, layers, &mut out)?;
    Ok(out)
}

/// What `layers` own that they mayn't, each said in a line into `out`: a name the store keeps, one
/// a core migration makes that they don't adopt, or one another layer owns, and a table adopted
/// against [`clashes`]' rules.
///
/// # Errors
///
/// `SQLite`'s, running the core's migrations in memory to learn what they make.
fn ownership_clashes(
    core: &[Migration],
    layers: &[Segment],
    out: &mut Vec<String>,
) -> rusqlite::Result<()> {
    if layers
        .iter()
        .all(|l| l.owns.is_empty() && l.adopts.is_empty())
    {
        return Ok(());
    }
    let db = core_db(core)?;
    let made = names(&db)?;
    let mut owners: BTreeMap<String, &str> = BTreeMap::new();
    for layer in layers {
        let adopts = |name: &str| layer.adopts.iter().any(|a| a.eq_ignore_ascii_case(name));
        for name in layer.owns {
            let lower = name.to_ascii_lowercase();
            if kept_by_the_store(&lower) {
                out.push(format!(
                    "{} owns {name}, which only the store keeps",
                    layer.name
                ));
            } else if made.contains(&lower) && !adopts(name) {
                out.push(format!(
                    "{} owns {name}, which a core migration makes",
                    layer.name
                ));
            } else if let Some(first) = owners.insert(lower, layer.name) {
                out.push(format!("{} owns {name}, which {first} owns", layer.name));
            }
        }
        for name in layer.adopts {
            if !layer.owns.iter().any(|o| o.eq_ignore_ascii_case(name)) {
                out.push(format!(
                    "{} adopts {name}, which it doesn't own",
                    layer.name
                ));
            } else if !made.contains(&name.to_ascii_lowercase()) {
                out.push(format!(
                    "{} adopts {name}, which no core migration makes",
                    layer.name
                ));
            } else if crate::gate::holds_secrets(name) {
                out.push(format!(
                    "{} adopts {name}, which proves or answers a caller",
                    layer.name
                ));
            }
            for (from, action, on) in acting_on(&db, name)? {
                out.push(format!(
                    "{} adopts {name}, which the core's {from} is keyed to, doing {action} on {on}",
                    layer.name
                ));
            }
        }
    }
    Ok(())
}

/// What `layers`' kinds of item claim that they mayn't, each said in a line into `out`: no name,
/// one a core kind or another layer's has, no label, and an action but reply and dismiss.
fn attention_clashes(layers: &[Segment], out: &mut Vec<String>) {
    let mut kinds: BTreeMap<&str, &str> = BTreeMap::new();
    for layer in layers {
        for kind in layer.attention {
            if kind.name.is_empty()
                || AttentionKind::CORE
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
            if kind.label.trim().is_empty() {
                out.push(format!(
                    "{}'s {} has no label for a screen to draw",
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
                adopts: &[],
                migrations: &[NOTES],
                events: &[],
                attention: &[],
            },
            Segment {
                name: "pins",
                owns: &["pins"],
                adopts: &[],
                migrations: &[],
                events: &[],
                attention: &[],
            },
        ];
        assert_eq!(clashes(MIGRATIONS, &layers).unwrap(), Vec::<String>::new());
    }

    const BOARDS: &[Migration] = &[migration(
        "2026-12-14-boards",
        "CREATE TABLE boards (id INTEGER PRIMARY KEY) STRICT;
         CREATE TABLE pins (id INTEGER PRIMARY KEY,
           board INTEGER REFERENCES boards (id) ON DELETE CASCADE) STRICT;
         CREATE TABLE lists (id INTEGER PRIMARY KEY) STRICT;
         CREATE TABLE devices (id INTEGER PRIMARY KEY) STRICT;",
    )];

    const fn adopting(
        name: &'static str,
        owns: &'static [&'static str],
        adopts: &'static [&'static str],
    ) -> Segment {
        Segment {
            name,
            owns,
            adopts,
            migrations: &[],
            events: &[],
            attention: &[],
        }
    }

    #[test]
    fn passes_a_layer_adopting_a_core_table_it_owns_that_no_core_table_acts_on() {
        let layers = [adopting("lists", &["lists", "cards"], &["lists"])];
        assert_eq!(clashes(BOARDS, &layers).unwrap(), Vec::<String>::new());
    }

    #[test]
    fn names_each_core_table_a_layer_mayn_t_adopt_and_one_it_owns_unadopted() {
        let layers = [
            adopting("a", &["lists"], &[]),
            adopting("b", &[], &["lists"]),
            adopting("c", &["cards"], &["cards"]),
            adopting("d", &["devices"], &["devices"]),
            adopting("e", &["boards"], &["boards"]),
        ];
        assert_eq!(
            clashes(BOARDS, &layers).unwrap(),
            [
                "a owns lists, which a core migration makes",
                "b adopts lists, which it doesn't own",
                "c adopts cards, which no core migration makes",
                "d adopts devices, which proves or answers a caller",
                "e adopts boards, which the core's pins is keyed to, doing CASCADE on delete",
            ]
        );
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
                adopts: &[],
                migrations: &[NOTES, CODE],
                events: &[],
                attention: &[],
            },
            Segment {
                name: "notes",
                owns: &["NOTES", "schema_version"],
                adopts: &[],
                migrations: &[NOTES, CORE_NAMED],
                events: &[],
                attention: &[],
            },
            Segment {
                name: "core",
                owns: &[],
                adopts: &[],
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
            adopts: &[],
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
                label: "l",
                tone: bazhen_protocol::views::Tone::Neutral,
                actions,
                held: false,
            }
        }
        const NOTES: &[AttentionKindSpec] = &[
            kind(
                "note.stale",
                &[AttentionAction::Reply, AttentionAction::Dismiss],
            ),
            kind("approval", &[AttentionAction::Dismiss]),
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
            adopts: &[],
            migrations: &[],
            events: &[],
            attention,
        };
        assert_eq!(
            clashes(MIGRATIONS, &[layer("notes", NOTES), layer("other", OTHER)]).unwrap(),
            [
                "notes raises \"approval\", a core kind of item, or one with no name",
                "notes raises \"\", a core kind of item, or one with no name",
                "notes's note.lost offers Allow, which a layer's item can't: only reply and dismiss",
                "notes's note.lost offers Resend, which a layer's item can't: only reply and dismiss",
                "other raises note.stale, which notes raises",
            ]
        );
    }

    #[test]
    fn refuses_a_layer_kind_a_screen_would_draw_with_no_label() {
        use bazhen_protocol::mail::AttentionAction;
        use bazhen_protocol::views::Tone;

        use crate::AttentionKindSpec;

        const fn kind(name: &'static str, label: &'static str) -> AttentionKindSpec {
            AttentionKindSpec {
                name,
                label,
                tone: Tone::Neutral,
                actions: &[AttentionAction::Dismiss],
                held: false,
            }
        }
        const NOTES: &[AttentionKindSpec] = &[
            kind("note.stale", "Stale note"),
            kind("note.blank", ""),
            kind("note.spaced", " \t"),
        ];
        let notes = Segment {
            name: "notes",
            owns: &[],
            adopts: &[],
            migrations: &[],
            events: &[],
            attention: NOTES,
        };
        assert_eq!(
            clashes(MIGRATIONS, &[notes]).unwrap(),
            [
                "notes's note.blank has no label for a screen to draw",
                "notes's note.spaced has no label for a screen to draw",
            ]
        );
    }

    #[test]
    fn refuses_a_layer_appending_a_core_event_type_one_about_a_core_entity_or_another_layer_s() {
        const KEPT: EventKind = EventKind {
            name: "note.kept",
            entity: "note",
            streamed: &[],
            human: bazhen_protocol::events::HumanActor::User,
        };
        const CREATED: EventKind = EventKind {
            name: "agent.closed",
            entity: "agent",
            streamed: &[],
            human: bazhen_protocol::events::HumanActor::User,
        };
        const RENAMED: EventKind = EventKind {
            name: "note.renamed_terminal",
            entity: "terminal",
            streamed: &[],
            human: bazhen_protocol::events::HumanActor::User,
        };
        let layers = [
            Segment {
                name: "notes",
                owns: &[],
                adopts: &[],
                migrations: &[],
                events: &[KEPT, CREATED, RENAMED],
                attention: &[],
            },
            Segment {
                name: "pins",
                owns: &[],
                adopts: &[],
                migrations: &[],
                events: &[KEPT],
                attention: &[],
            },
        ];
        assert_eq!(
            clashes(MIGRATIONS, &layers).unwrap(),
            [
                "notes appends agent.closed, a core event type",
                "notes appends note.renamed_terminal about a terminal, a core entity",
                "pins appends note.kept, which notes appends",
            ]
        );
    }
}
