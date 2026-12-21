#![no_main]

use std::path::Component;

use bazhen_daemon::files::below;
use libfuzzer_sys::fuzz_target;

// Any text at all, as the path past GET /v1/files/ could be sent: reading it never panics, and a
// path it takes is relative, at least one name long, and every name in it a plain one, so none
// climbs, hides or carries a separator.
fuzz_target!(|raw: &str| {
    if let Some(path) = below(raw) {
        let names: Vec<_> = path.components().collect();
        assert!(!names.is_empty());
        for name in names {
            let Component::Normal(name) = name else {
                panic!("{raw:?} took a component that isn't a name: {name:?}");
            };
            let name = name.to_str().unwrap();
            assert!(!name.is_empty() && !name.starts_with('.'));
            assert!(!name.contains(['/', '\\', '\0']));
        }
    }
});
