//! The layers the binary runs, held to what shipped of them: `shipped.jsonl` records each
//! migration and event type a build has carried, one line each, and standards hold it
//! append-only, as `APPENDED` in standards/tests.toml lists it. So a layer's shipped migration or
//! event type can't change or go, nor a layer that shipped one, however its source builds it. A
//! layer that shipped neither, only attention or wait kinds, has no line, and may go.

use std::path::Path;

use bazhen_store::{Segment, unlike_shipped};

/// The golden: the one file of this crate that `APPENDED` holds append-only, so a golden this
/// test reads is one the standards check holds.
fn golden() -> String {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let lists: toml::Table = std::fs::read_to_string(root.join("standards/tests.toml"))
        .unwrap()
        .parse()
        .unwrap();
    let ours: Vec<&String> = lists["APPENDED"]
        .as_table()
        .unwrap()
        .keys()
        .filter(|path| path.starts_with("crates/bazhen-daemon-bin/"))
        .collect();
    assert_eq!(
        ours,
        ["crates/bazhen-daemon-bin/shipped.jsonl"],
        "APPENDED must hold this crate's golden, and only it"
    );
    std::fs::read_to_string(root.join(ours[0])).unwrap()
}

#[test]
fn holds_the_shipped_layers_to_the_golden() {
    let segments: Vec<Segment> = crate::LAYERS
        .iter()
        .map(|layer| Segment {
            name: layer.name,
            owns: layer.owns,
            adopts: layer.adopts,
            migrations: layer.migrations,
            events: layer.events,
            attention: &[],
        })
        .collect();
    assert_eq!(unlike_shipped(&segments, &golden()), Vec::<String>::new());
}
