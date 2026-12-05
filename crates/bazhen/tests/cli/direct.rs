//! `bazhen terminals attach` straight to a terminal's holder: only by a terminal id, only from a
//! terminal, and never around a daemon that may be running.

use crate::support::{FakeHolder, Heard, Res, Scene};

const TERM: &str = "term_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d";
const NOT_A_TERMINAL: &str =
    "bazhen terminals attach takes over a terminal: run it in one, not from a pipe or a script";
const NOT_RUNNING: &str = "bazhen is not running; start it with `bazhen start`";

/// A pipe never holds its input: wanting a terminal comes before a word to the holder, whether
/// `--direct` asks for the holder or a daemon that isn't there leaves only it.
#[test]
fn goes_to_the_holder_of_a_terminal_id_with_no_daemon_and_wants_a_terminal_before_a_word() -> Res<()>
{
    let mut s = Scene::new()?;
    s.daemon.stop();
    let mut holder = FakeHolder::of(&s.home, TERM)?;
    let direct = s.bazhen(&["terminals", "attach", TERM, "--direct"])?;
    let around = s.bazhen(&["terminals", "attach", TERM])?;
    assert_eq!((direct.code, direct.stderr.trim()), (1, NOT_A_TERMINAL));
    assert_eq!(
        (around.code, around.stderr.trim()),
        (
            1,
            format!("bazhen is not running: attaching straight to the terminal's holder\n{NOT_A_TERMINAL}").as_str()
        )
    );
    assert_eq!(
        holder.heard(),
        Heard::default(),
        "the CLI reached the holder"
    );
    Ok(())
}

#[test]
fn wont_go_around_a_daemon_that_listens_but_doesnt_answer_saying_direct_can_view() -> Res<()> {
    let s = Scene::new()?;
    s.daemon.hang("GET /v1/health");
    let mut holder = FakeHolder::of(&s.home, TERM)?;
    let ran = s.bazhen(&["terminals", "attach", TERM])?;
    assert_eq!(
        (ran.code, ran.stderr.trim()),
        (
            3,
            format!(
                "the daemon doesn't answer, but may be running (something listens on its socket), so \
                 attach won't go around it: `bazhen terminals attach --direct {TERM}` can view the terminal"
            )
            .as_str()
        )
    );
    assert_eq!(
        holder.heard(),
        Heard::default(),
        "the CLI reached the holder"
    );
    Ok(())
}

#[test]
fn takes_a_name_only_through_the_daemon_which_alone_resolves_it() -> Res<()> {
    let mut s = Scene::new()?;
    let direct = s.bazhen(&["terminals", "attach", "worker", "--direct"])?;
    s.daemon.stop();
    let without = s.bazhen(&["terminals", "attach", "worker"])?;
    assert_eq!(
        (direct.code, direct.stderr.trim()),
        (
            2,
            "bazhen terminals attach --direct takes a terminal id: names are the daemon's to resolve"
        )
    );
    assert_eq!((without.code, without.stderr.trim()), (3, NOT_RUNNING));
    Ok(())
}
