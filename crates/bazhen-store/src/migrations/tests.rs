use super::*;

#[test]
fn a_base_is_the_project_cleaned_trimmed_and_cut_to_32_or_agent() {
    let cases = [
        ("my project!", "my-project"),
        ("--__--", "agent"),
        ("", "agent"),
        ("ünïcödé", "n-c-d"),
        ("a\u{1f600}\u{1f600}b", "a-b"),
        ("_x_", "x"),
        (
            "abcdefghijklmnopqrstuvwxyz01234-_x",
            "abcdefghijklmnopqrstuvwxyz01234",
        ),
        (&"q".repeat(40), &"q".repeat(32)),
    ];
    for (project, base) in cases {
        assert_eq!(base_at_24(project), base, "{project:?}");
    }
}
