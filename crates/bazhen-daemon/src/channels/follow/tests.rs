use super::*;

#[test]
fn takes_the_bare_untracked_detail_and_the_one_naming_a_holder_and_no_other() {
    let held = format!(
        "{UNTRACKED}: thread t-1 is held by bob (agent_1), which is lost; closing it frees the \
         thread"
    );
    let shown = [
        Some(UNTRACKED),
        Some(held.as_str()),
        Some("thread switches are not being tracked!"),
        Some("thread switches are not being tracked:"),
        Some("thread switches are not being"),
        Some(MAIL_HELD),
        None,
    ]
    .map(shows_untracked);
    assert_eq!(shown, [true, true, false, false, false, false, false]);
}
