//! The letters a project's prefix takes from its name.

use super::prefix_for;

fn free(name: &str) -> Option<String> {
    prefix_for(name, |_| false)
}

/// The prefix `name` is given where `taken` are.
fn beside(name: &str, taken: &[&str]) -> Option<String> {
    prefix_for(name, |prefix| taken.contains(&prefix))
}

#[test]
fn takes_a_project_s_prefix_from_the_letters_of_its_name() {
    let given = [
        "Bazhen",
        "hl",
        "lark",
        "trio",
        "paper-trail",
        "my web app",
        "one two three four five",
        "app2",
        "Aeon",
        "x",
        "2048",
        "地图",
        "Über",
    ]
    .map(|name| free(name).unwrap());
    assert_eq!(
        given,
        [
            "BZ", "HL", "LR", "TR", "PT", "MWA", "OTTF", "AP", "AN", "XX", "PX", "PX", "BR"
        ]
    );
}

#[test]
fn gives_a_project_whose_letters_are_taken_the_next_ones_its_name_or_the_alphabet_has() {
    let two: Vec<String> = ('A'..='Z').map(|c| format!("L{c}")).collect();
    let two: Vec<&str> = two.iter().map(String::as_str).collect();
    assert_eq!(
        [
            beside("lark", &["LR"]),
            beside("lark", &["LR", "LA"]),
            beside("lark", &["LR", "LA", "LK"]),
            beside("lark", &two),
            beside("lark", &[two.as_slice(), &["LAA"]].concat()),
            prefix_for("lark", |prefix| prefix.len() < 4),
            prefix_for("lark", |_| true),
        ],
        [
            Some("LA".to_owned()),
            Some("LK".to_owned()),
            Some("LB".to_owned()),
            Some("LAA".to_owned()),
            Some("LAB".to_owned()),
            Some("LAAA".to_owned()),
            None,
        ]
    );
}
