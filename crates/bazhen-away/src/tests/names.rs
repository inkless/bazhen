//! The fixture of `testing`, under names that fail as a panic.

use std::time::Duration;

use crate::line::{Ended, Side};
use crate::testing::{
    BOB, ByHand, Computer, Pipe, Ssh, dialling, stands, try_begins, try_between, try_eventually,
    try_kept,
};
use bazhen_protocol::away::{AwayAgent, MailLine};
use bazhen_protocol::ids::{AgentId, HostId, MessageId};
use bazhen_protocol::mail::{AwayHeld, MessageSender};
use bazhen_protocol::mail_events::AwayState;
use bazhen_protocol::names::{AgentName, ComputerName};
use bazhen_store::MailChange;
use serde_json::Value;

pub(super) type Fixture = Computer;

/// A daemon of a computer whose host is `host`, with two agents, `<host>-to` and `<host>-peer`.
pub(super) fn daemon(host: &str) -> Fixture {
    Computer::try_named(host).unwrap()
}

/// How long a test waits for what it waits on before it fails.
pub(super) const DEADLINE: Duration = Duration::from_secs(8);

pub(super) fn name(text: &str) -> ComputerName {
    ComputerName::parse(text).unwrap()
}

pub(super) fn host(n: u8) -> HostId {
    HostId::parse(&format!("host_019000000000700080000000000000{n:02}")).unwrap()
}

pub(super) fn bob() -> AwayAgent {
    AwayAgent {
        id: AgentId::parse(BOB).unwrap(),
        name: AgentName::parse("bob").ok(),
    }
}

/// Has the human of `f` connect the computer `id` as `called`.
pub(super) fn connect(f: &Fixture, called: &str, id: &HostId) {
    f.try_connect(called, id, "my-host").unwrap();
}

/// Waits until `holds`.
pub(super) async fn eventually(holds: impl Fn() -> bool) {
    try_eventually(DEADLINE, holds).await.unwrap();
}

/// `body` from the fixture's `peer` to `to` on the computer `on`, under `key`, as its route answers.
pub(super) async fn send_on(
    f: &Fixture,
    key: &str,
    to: &str,
    on: &str,
    body: &str,
) -> (u16, Value) {
    send_as(f, Some(f.peer.clone()), key, to, on, body).await
}

pub(super) async fn send_as(
    f: &Fixture,
    caller: Option<AgentId>,
    key: &str,
    to: &str,
    on: &str,
    body: &str,
) -> (u16, Value) {
    f.try_send_on(caller, key, (to, on), body).await.unwrap()
}

pub(super) fn kept(answered: (u16, Value)) -> MessageId {
    try_kept(answered).unwrap()
}

pub(super) fn sent_state(f: &Fixture, id: &MessageId) -> AwayState {
    f.try_sent(id).unwrap().state
}

/// The computer the message `id` sent from `f` is kept for.
pub(super) fn goes_to(f: &Fixture, id: &MessageId) -> HostId {
    f.try_sent(id).unwrap().computer
}

/// The words of each message `agent` was sent, in the order they came.
pub(super) fn words(f: &Fixture, agent: &AgentId) -> Vec<String> {
    f.try_words(agent).unwrap()
}

/// The one message `agent` has: its id here, who sent it, and what the agent reads.
pub(super) fn only(f: &Fixture, agent: &AgentId) -> (MessageId, MessageSender, String) {
    f.try_only(agent).unwrap()
}

/// Moves the mail `id` as its agent's hooks do.
pub(super) async fn steps(f: &Fixture, id: &MessageId, changes: Vec<MailChange>) {
    f.try_steps(id, changes).await.unwrap();
}

pub(super) fn db(f: &Fixture) -> rusqlite::Connection {
    f.try_db().unwrap()
}

pub(super) fn host_of(f: &Fixture) -> HostId {
    f.try_host_id().unwrap()
}

/// Whether a line stands to `f` whose other end has said who is open there.
pub(super) fn greeted(f: &Fixture) -> bool {
    f.greeted()
}

/// The other end of a line, or a panic where the line ended.
pub(super) trait Far {
    fn say(&self, what: impl FnOnce(&mut MailLine));
    fn greet(&self, id: &HostId, called: Option<&str>);
    async fn hear(&mut self) -> MailLine;
    /// The next line that says what `picks` picks.
    async fn next<T>(&mut self, picks: impl Fn(MailLine) -> Option<T>) -> T;
}

impl Far for ByHand {
    fn say(&self, what: impl FnOnce(&mut MailLine)) {
        self.try_say(what).unwrap();
    }

    fn greet(&self, id: &HostId, called: Option<&str>) {
        self.try_greet(id, called).unwrap();
    }

    async fn hear(&mut self) -> MailLine {
        self.try_hear().await.unwrap()
    }

    async fn next<T>(&mut self, picks: impl Fn(MailLine) -> Option<T>) -> T {
        loop {
            if let Some(picked) = picks(self.hear().await) {
                return picked;
            }
        }
    }
}

/// `side` of a line at `f`, and the other end of it.
pub(super) fn by_hand(f: &Fixture, side: Side) -> (impl Future<Output = Ended> + '_, ByHand) {
    ByHand::of(f, side)
}

/// Runs a line at `f` whose other end does `script`, which drops its end last: how `f`'s ended.
pub(super) fn scripted<F: Future<Output = ()>>(
    f: &Fixture,
    side: Side,
    script: impl FnOnce(ByHand) -> F,
) -> Ended {
    let (serving, far) = by_hand(f, side);
    crate::testing::runtime()
        .block_on(async { tokio::join!(serving, script(far)) })
        .0
}

/// How a line to `f` from the computer `id`, which says it is called `called`, begins: with the
/// agents there, or the code it is refused with.
pub(super) fn begins(f: &Fixture, side: Side, id: &HostId, called: &str) -> Result<(), String> {
    crate::testing::runtime()
        .block_on(try_begins(f, side, id, called))
        .unwrap()
}

/// The daemon that dials, `pc`, whose human connected `mac`; and the one it dials.
pub(super) struct Pair {
    pub(super) pc: Fixture,
    pub(super) mac: Fixture,
    pub(super) runtime: crate::testing::Runtime,
}

/// The two, with no line between them yet.
pub(super) fn strangers() -> Pair {
    let pair = Pair {
        pc: daemon("pc"),
        mac: daemon("mac"),
        runtime: crate::testing::runtime(),
    };
    connect(&pair.pc, "mac", &host_of(&pair.mac));
    pair
}

/// The two, which have greeted each other once, so either can write to the other.
pub(super) fn pair() -> Pair {
    let pair = strangers();
    pair.until(
        &Pipe::whole(),
        eventually(|| greeted(&pair.pc) && greeted(&pair.mac)),
    );
    pair
}

impl Pair {
    /// Both ends of a line over `pipe`, until each has ended: how the dialler's did, and the other.
    pub(super) async fn over(&self, pipe: &Pipe) -> (Ended, Ended) {
        try_between(&self.pc, &self.mac, pipe).await.unwrap()
    }

    /// Runs a line over `pipe` until `done`, then drops both ends as a daemon that ends does.
    pub(super) fn until(&self, pipe: &Pipe, done: impl Future<Output = ()>) {
        self.runtime.block_on(async {
            tokio::select! {
                ended = self.over(pipe) => panic!("the line ended: {ended:?}"),
                () = done => {}
            }
        });
    }

    /// Runs a line until the one message from `pc` stands at `state` there.
    pub(super) fn until_state(&self, id: &MessageId, state: AwayState) {
        self.until(
            &Pipe::whole(),
            eventually(|| sent_state(&self.pc, id) == state),
        );
    }

    pub(super) fn sent(&self, to: &str, text: &str) -> MessageId {
        kept(
            self.runtime
                .block_on(send_on(&self.pc, text, to, "mac", text)),
        )
    }
}

/// A daemon that dials `mac`, which has greeted it once.
pub(super) fn dialler() -> Fixture {
    let f = daemon("pc");
    connect(&f, "mac", &host(1));
    scripted(&f, dialling(&host(1)), |mut far| async move {
        far.greet(&host(1), None);
        far.next(|line| line.agents).await;
    });
    f
}

/// A line of `dialler`'s that stands, on which `bob` is open, while `script` runs.
pub(super) fn with_bob<F: Future<Output = ByHand>>(f: &Fixture, script: impl FnOnce(ByHand) -> F) {
    scripted(f, dialling(&host(1)), |far| async move {
        far.greet(&host(1), None);
        far.say(|line| line.agents = Some(vec![bob()]));
        eventually(|| greeted(f)).await;
        drop(script(far).await);
    });
}

/// A daemon that dials `mac`, by a program in the place of `ssh`.
pub(super) struct Dialler {
    pub(super) f: Fixture,
    ssh: Ssh,
}

impl std::ops::Deref for Dialler {
    type Target = Ssh;

    fn deref(&self) -> &Ssh {
        &self.ssh
    }
}

impl Dialler {
    /// One whose `ssh` does `does`, with `mac`, the computer 1, connected at `my-host`.
    pub(super) fn new(does: &str) -> Self {
        let dialler = Self {
            f: daemon("pc"),
            ssh: Ssh::try_new(does).unwrap(),
        };
        connect(&dialler.f, "mac", &host(1));
        dialler
    }

    pub(super) fn does(&self, does: &str) {
        self.try_does(does).unwrap();
    }

    /// Dials while `script` runs.
    pub(super) fn while_it_dials(&self, script: impl Future<Output = ()>) {
        self.runtime
            .block_on(self.try_while_dialling(&self.f, script))
            .unwrap();
    }

    pub(super) fn held(&self) -> Option<AwayHeld> {
        let shown = self.f.shared.lines.shown(&host(1));
        shown.map(|shown| shown.held)
    }

    pub(super) async fn is_held(&self, held: AwayHeld) {
        eventually(|| self.held() == Some(held)).await;
    }

    pub(super) async fn is_up(&self) {
        eventually(|| self.f.shared.lines.connected().has(&host(1))).await;
    }

    pub(super) async fn writes(&self, text: &str) -> MessageId {
        kept(send_on(&self.f, text, "bob", "mac", text).await)
    }

    /// The words Bazhen wrote the sender.
    pub(super) fn told(&self) -> Vec<String> {
        words(&self.f, &self.f.peer)
    }

    /// As though everything written so far was written an hour ago.
    pub(super) fn an_hour_later(&self) {
        let ago = jiff::Timestamp::now() - jiff::SignedDuration::from_hours(1);
        db(&self.f)
            .execute("UPDATE events SET ts = ?", [format!("{ago:.3}")])
            .unwrap();
    }
}

/// Has `mac` answered once, so that agents can write to it.
pub(super) fn known(does: &str) -> Dialler {
    let dialler = Dialler::new(&stands(&host(1)));
    dialler.while_it_dials(dialler.is_up());
    std::fs::remove_file(dialler.dir.path().join("ran")).unwrap();
    dialler.does(does);
    dialler
}
