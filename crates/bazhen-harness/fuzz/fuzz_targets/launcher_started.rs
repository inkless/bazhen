#![no_main]

use bazhen_harness::{HarnessDeps, HarnessId, LauncherName, Session, through};
use libfuzzer_sys::fuzz_target;

/// Codex's session through a launcher whose server hasn't been started yet.
fn launched() -> Box<dyn Session> {
    let deps = HarnessDeps {
        new_session_id: Box::new(|| "s".to_owned()),
        hook_command: "bazhen-hook".to_owned(),
        daemon_env: Box::new(|_| None),
        user_env: Box::new(|_| None),
        home: "/home/u".to_owned(),
        read_file: Box::new(|_| None),
        scan_transcript: Box::new(|_, _| false),
        scan_transcript_back: Box::new(|_, _| false),
        list_dir: Box::new(|_| Vec::new()),
        now_ms: Box::new(|| 0),
        daemon_socket: String::new(),
        real_path: std::sync::Arc::new(|_| None),
        agent_cli: None,
    };
    let name = LauncherName::parse("wrapped").expect("a launcher's name");
    let command = vec!["wrapper".to_owned()];
    through(&deps, HarnessId::Codex, name, command)
        .and_then(|codex| codex.session())
        .expect("Codex runs a server")
}

// What a person's own command prints when it starts Codex's server, and an address read back from
// the daemon's state: neither may panic the session, a server is found only at an absolute path on
// one line, a start that names none is refused in words of Bazhen's own, and an address found once
// is found again from what was kept of it.
fuzz_target!(|text: &str| {
    let mut session = launched();
    let started = session.started(text);
    let address = session.endpoint().address;
    assert_eq!(started.is_ok(), address.is_some());
    if let Err(why) = started {
        let of_nothing = launched().started("").err();
        assert_eq!(Some(why), of_nothing, "the refusal quotes the output");
    }

    let kept = |address: &str| {
        let mut session = launched();
        session.kept(address);
        session.endpoint().address
    };
    for found in address.iter().chain(kept(text).iter()) {
        assert!(found.starts_with('/'), "{found:?}");
        assert!(!found.contains(char::is_control), "{found:?}");
        assert_eq!(kept(found).as_ref(), Some(found));
    }
});
