use bazhen_harness::HarnessId;
use bazhen_protocol::names::LauncherName;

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

#[test]
fn nudges_the_views_as_a_booting_agents_mail_is_held_and_as_it_is_let_go_once() {
    let nudge = crate::nudge::Nudge::default();
    let follows = Follows::default().nudging(nudge.clone());
    let agent = AgentId::parse("agent_0190a1b2c3d47abc8def0123456789ab").unwrap();
    let mut seen = vec![nudge.was_nudged()];
    follows.boot(&agent);
    seen.push(nudge.was_nudged());
    follows.left(&agent);
    seen.push(nudge.was_nudged());
    follows.left(&agent);
    seen.push(nudge.was_nudged());
    assert_eq!(seen, [false, true, true, false]);
}

#[test]
fn nudges_the_views_as_a_move_holds_the_mail_lets_it_go_or_the_agent_is_forgotten() {
    let nudge = crate::nudge::Nudge::default();
    let follows = Follows::default().nudging(nudge.clone());
    let agent = AgentId::parse("agent_0190a1b2c3d47abc8def0123456789ab").unwrap();
    let terminal = TerminalId::parse("term_0190a1b2c3d47abc8def0123456789ab").unwrap();
    follows.changed(&ServerId::own(HarnessId::Codex), &agent, terminal, 0);
    let mut seen = vec![nudge.was_nudged()];
    follows.hold(&agent, "s-1");
    seen.push(nudge.was_nudged());
    follows.let_go(&agent);
    seen.push(nudge.was_nudged());
    follows.let_go(&agent);
    seen.push(nudge.was_nudged());
    follows.hold_unread(&agent);
    seen.push(nudge.was_nudged());
    follows.forget(&agent);
    seen.push(nudge.was_nudged());
    assert_eq!(seen, [false, true, true, false, true, true]);
}

#[test]
fn hands_a_servers_clock_its_own_agents_and_what_it_announced_and_leaves_the_others() {
    let follows = Follows::default();
    let own = ServerId::own(HarnessId::Codex);
    let gateway = ServerId::of(HarnessId::Codex, LauncherName::parse("gateway"));
    let terminal = TerminalId::parse("term_0190a1b2c3d47abc8def0123456789ab").unwrap();
    let agents = ["a", "b"]
        .map(|end| AgentId::parse(&format!("agent_0190a1b2c3d47abc8def01234567890{end}")).unwrap());
    let servers = [own, gateway];
    for ((server, agent), session) in servers.iter().zip(&agents).zip(["s-1", "s-2"]) {
        follows.changed(server, agent, terminal.clone(), 0);
        follows.announced(server, SessionKey(session.to_owned()));
    }
    let due = crate::agents_testing::runtime().block_on(async {
        let mut due = Vec::new();
        for server in servers.iter().rev() {
            let next = follows.next(server).await;
            due.push((next.agents, next.announced));
        }
        due
    });
    let [first, second] = agents;
    assert_eq!(
        due,
        [
            (vec![second], vec![SessionKey("s-2".to_owned())]),
            (vec![first], vec![SessionKey("s-1".to_owned())]),
        ]
    );
}
