//! What holds over any preset files and any preset file's bytes.

use bazhen_protocol::presets::PresetSource;
use bazhen_protocol::text::trim;
use bazhen_work_config::preset_file::{FILE_MAX, PROMPT_MAX, PresetFile, parse_preset};
use proptest::prelude::*;

/// A preset file's text, which bytes at random almost never are: a title near the cap of 80, and a
/// prompt that is empty, blank, short, or near the cap of `PROMPT_MAX`.
fn preset_text() -> impl Strategy<Value = Vec<u8>> {
    let prompt = prop_oneof![
        "[ \t\n]{0,3}".prop_map(String::from),
        "[ \n]{0,2}[a-z]{1,8}".prop_map(String::from),
        (PROMPT_MAX - 3..PROMPT_MAX + 3).prop_map(|n| "x".repeat(n)),
    ];
    ("[A-Za-z0-9]([A-Za-z0-9 ]{0,90}[A-Za-z0-9])?", prompt)
        .prop_map(|(title, prompt)| format!("---\ntitle: {title}\n---\n{prompt}").into_bytes())
}

proptest! {
    #[test]
    fn reads_any_bytes_without_panicking_and_keeps_only_what_a_role_may_be(
        bytes in prop_oneof![prop::collection::vec(any::<u8>(), 0..2048), preset_text()],
    ) {
        if let Ok(PresetFile { preset, .. }) = parse_preset("tester", &bytes, PresetSource::User) {
            prop_assert!(preset.title.chars().count() <= 80);
            prop_assert!(preset.prompt.encode_utf16().count() <= PROMPT_MAX);
            prop_assert!(!preset.prompt.is_empty());
        }
    }

    #[test]
    fn reads_any_front_matter_without_panicking(
        front in "[-a-zA-Z0-9 :\\[\\]{}'\",#&*!|>~.\n\t]{0,200}",
        body in "[a-z \n]{0,20}",
    ) {
        let text = format!("---\n{front}\n---\n{body}");
        prop_assert!(text.len() < FILE_MAX);
        if let Ok(PresetFile { preset, .. }) = parse_preset("tester", text.as_bytes(), PresetSource::User) {
            prop_assert!(!trim(&preset.title).is_empty());
        }
    }

    #[test]
    fn keeps_a_role_whatever_its_priority_icon_and_color_say_and_tells_of_each_it_goes_without(
        [priority, icon, color] in prop::array::uniform3(prop_oneof![
            "[a-zA-Z0-9.~]{0,8}",
            "-?[0-9]{1,20}",
            "\\[[a-z0-9]{0,4}\\]",
            prop::sample::select(vec!["flag", "purple"]).prop_map(String::from),
        ]),
    ) {
        let text = format!(
            "---\ntitle: T\npriority: {priority}\nicon: {icon}\ncolor: {color}\n---\nWork."
        );
        let read = parse_preset("tester", text.as_bytes(), PresetSource::User);
        prop_assert!(read.is_ok(), "{read:?}");
        if let Ok(PresetFile { preset, notices }) = read {
            for (key, written, taken) in [("icon", icon, preset.icon), ("color", color, preset.color)] {
                let is_told = notices.iter().any(|notice| notice.contains(&format!(": {key} must be ")));
                let is_null = ["", "~", "null", "Null", "NULL"].contains(&written.as_str());
                prop_assert_eq!(taken.is_none(), is_told || is_null);
                prop_assert!(taken.is_none_or(|name| name == written));
            }
        }
    }
}
