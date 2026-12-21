#![no_main]

use std::collections::BTreeMap;

use bazhen_store::{EVENT_KINDS, EventKind, Kinds, Segment, StoredEvent};
use libfuzzer_sys::fuzz_target;
use serde::{Deserialize, de::IgnoredAny};

#[derive(Deserialize)]
struct Frame {
    event: Event,
}

#[derive(Deserialize)]
struct Event {
    // The store preserves raw JSON values. Only the top-level keys determine what is streamed.
    payload: BTreeMap<String, IgnoredAny>,
}

/// A layer's type, framed beside the core's.
const KEPT: EventKind = EventKind {
    name: "note.kept",
    entity: "note",
    streamed: &["title"],
    human: bazhen_protocol::events::HumanActor::User,
};

const NOTES: Segment = Segment {
    name: "notes",
    owns: &[],
    adopts: &[],
    migrations: &[],
    events: &[KEPT],
    attention: &[],
};

/// A type no build here registers, as a later build's would be.
const LATER: EventKind = EventKind {
    name: "note.later",
    entity: "note",
    streamed: &[],
    human: bazhen_protocol::events::HumanActor::User,
};

// A stored row of any type, the core's, a layer's or one this build doesn't know, holding any
// payload text, as a database another daemon or a fault left could: framing it never panics, and
// a frame sends only the keys its type streams, none for a type it doesn't know.
fuzz_target!(|bytes: &[u8]| {
    let Some((&pick, payload)) = bytes.split_first() else {
        return;
    };
    let mut kinds = EVENT_KINDS.iter().chain([&KEPT, &LATER]);
    let Some(kind) = kinds.nth(usize::from(pick) % (EVENT_KINDS.len() + 2)) else {
        return;
    };
    let event = StoredEvent {
        id: 1,
        ts: "2026-11-01T00:00:00.000Z".to_owned(),
        kind: kind.name.to_owned(),
        entity_type: kind.entity.to_owned(),
        entity_id: "e".to_owned(),
        actor: "human".to_owned(),
        causation_id: None,
        correlation_id: None,
        payload: String::from_utf8_lossy(payload).into_owned(),
    };
    if let Ok(frame) = event.frame(&Kinds::new(&[NOTES])) {
        let decoded: Frame = serde_json::from_str(&frame).expect("a frame has a payload object");
        assert!(
            decoded
                .event
                .payload
                .keys()
                .all(|k| kind.streamed.contains(&k.as_str())),
            "{frame}"
        );
    }
});
