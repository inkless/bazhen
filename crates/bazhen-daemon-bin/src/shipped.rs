//! The layers the binary runs, held to what shipped of them: `shipped.jsonl` records each
//! migration and event type a build has carried, one line each, and standards hold it
//! append-only. So a layer's shipped migration or event type, or the layer, can't change or go,
//! however its source builds it.

use bazhen_store::{Segment, unlike_shipped};

const GOLDEN: &str = include_str!("../shipped.jsonl");

#[test]
fn holds_the_shipped_layers_to_the_golden() {
    let segments: Vec<Segment> = crate::LAYERS
        .iter()
        .map(|layer| Segment {
            name: layer.name,
            owns: layer.owns,
            migrations: layer.migrations,
            events: layer.events,
            attention: &[],
        })
        .collect();
    assert_eq!(unlike_shipped(&segments, GOLDEN), Vec::<String>::new());
}
