#![no_main]

use bazhen_protocol::text::trim;
use bazhen_work_config::{Kind, Template};
use libfuzzer_sys::fuzz_target;

// Any bytes at all, as a user's prompt file could hold them, read as each kind's: parsing never
// panics, and a template it takes, rendered with each placeholder put back as written, is the
// file's text, trimmed, so no text is lost or added between them.
fuzz_target!(|bytes: &[u8]| {
    let text = String::from_utf8_lossy(bytes);
    for kind in Kind::ALL {
        if let Ok(template) = Template::parse(kind, bytes) {
            let written: Vec<String> = kind
                .names()
                .iter()
                .map(|n| format!("{{{{{n}}}}}"))
                .collect();
            let values: Vec<(&str, &str)> = kind
                .names()
                .iter()
                .zip(&written)
                .map(|(n, w)| (*n, w.as_str()))
                .collect();
            assert_eq!(template.render(&values), trim(&text));
        }
    }
});
