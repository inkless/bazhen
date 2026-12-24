//! Who is asked for an answer an agent waits on, and for how long: `answers.toml` in the config
//! directory lists names in order, each with the time it is asked for, and may end in "no". The
//! human is the only name there is. What the file holds that can't be carried out refuses it whole,
//! by its key, so nobody counts on a line that does nothing.

use std::sync::{Arc, Mutex as StdMutex, PoisonError};
use std::time::Duration;

use bazhen_protocol::ids::AttentionId;
use jiff::{SignedDuration, Timestamp};
use tokio::time::Instant;
use tokio_util::sync::{CancellationToken, DropGuard};
use toml::de::{DeTable, DeValue};

use crate::agents::Agents;
use crate::keys::{shown, toml_table};
use crate::routes::Shared;

/// The file's name in the config directory, which a problem with all of it is under.
pub const ANSWERS_FILE: &str = "answers.toml";

/// The longest the human can be asked before the "no": under the time a harness's hook is held.
const LONGEST: Duration = Duration::from_hours(21);

/// Whom a permission request is asked of: the human, and what then.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Asks {
    /// How long until the answer is no; none, and the human is asked until they answer.
    pub no_after: Option<Duration>,
}

impl Default for Asks {
    fn default() -> Self {
        Self {
            no_after: Some(Duration::from_mins(30)),
        }
    }
}

impl Asks {
    /// What the list means, as a person reads it before they confirm it.
    pub(crate) fn in_words(self) -> String {
        match self.no_after {
            Some(time) => format!("You are asked. After {} the answer is no.", in_words(time)),
            None => "You are asked until you answer.".to_owned(),
        }
    }
}

/// How long after a no that couldn't be given it is tried again.
const RETRY: Duration = Duration::from_secs(5);

/// An open request's time until its answer is no, kept with its item, whose end ends it. It is
/// counted on tokio's clock, which stops while the machine sleeps.
#[derive(Debug)]
pub(crate) struct Clock {
    due: Instant,
    /// When it was last said to run out.
    said: StdMutex<Option<Timestamp>>,
    _ends: DropGuard,
}

/// What a [`Clock`] runs, which gives the no.
#[derive(Debug)]
pub(crate) struct Running {
    time: Duration,
    due: Instant,
    ended: CancellationToken,
}

impl Clock {
    pub(crate) fn start(time: Duration) -> (Self, Running) {
        let ended = CancellationToken::new();
        let due = Instant::now() + time;
        let running = Running {
            time,
            due,
            ended: ended.clone(),
        };
        let clock = Self {
            due,
            said: StdMutex::default(),
            _ends: ended.drop_guard(),
        };
        (clock, running)
    }

    /// When it runs out, where it is `now`: later by as long as the machine slept. The time said
    /// before is said again while it is right to a second, so a view built again is the same.
    pub(crate) fn runs_out(&self, now: Timestamp) -> Option<Timestamp> {
        let left = self.due.checked_duration_since(Instant::now())?;
        if left.is_zero() {
            return None;
        }
        let at = now.checked_add(left).ok()?;
        let mut said = self.said.lock().unwrap_or_else(PoisonError::into_inner);
        match *said {
            Some(before) if at.duration_since(before).abs() < SignedDuration::from_secs(1) => {
                Some(before)
            }
            _ => Some(*said.insert(at)),
        }
    }
}

impl Running {
    /// Answers no for the item `id` once its time is up, unless it ends first. While the no can't
    /// reach what asked, or another answer is under way, it is tried again.
    pub(crate) async fn run(self, shared: Shared, agents: Arc<Agents>, id: AttentionId) {
        let stop = shared.stop.token().clone();
        let mut next = self.due;
        loop {
            tokio::select! {
                biased;
                () = self.ended.cancelled() => return,
                () = stop.cancelled() => return,
                () = tokio::time::sleep_until(next) => {}
            }
            if crate::attention::nobody_answered(&shared, &agents, &id, self.time).await {
                return;
            }
            next = Instant::now() + RETRY;
        }
    }
}

/// What an agent is told as nobody answers its request within `time`.
pub(crate) fn nobody_answered_in(time: Duration) -> String {
    format!(
        "Nobody answered this in {}, so it is refused for now. Don't look for another way to do \
         it. Go on with work that doesn't need it, and ask again only when that is done.",
        in_words(time)
    )
}

/// `time` as whole hours where it is some, and minutes otherwise.
fn in_words(time: Duration) -> String {
    let minutes = time.as_secs() / 60;
    let (count, unit) = if minutes > 0 && minutes.is_multiple_of(60) {
        (minutes / 60, "hour")
    } else {
        (minutes, "minute")
    };
    let s = if count == 1 { "" } else { "s" };
    format!("{count} {unit}{s}")
}

/// Why the file can't be used, by the first key that can't.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{key}: {why}")]
pub struct Problem {
    pub key: String,
    pub why: String,
}

/// Whom the file's `bytes` have asked; what it leaves out is as with no file.
///
/// # Errors
///
/// [`Problem`], for the first thing in it that can't be carried out.
pub fn parse_answers(bytes: &[u8]) -> Result<Asks, Problem> {
    let table = toml_table(bytes).map_err(|why| problem(ANSWERS_FILE, why))?;
    let mut asks = Asks::default();
    for (name, value) in &table {
        match (name.get_ref().as_ref(), value.get_ref()) {
            ("permissions", DeValue::Table(entries)) => asks = permissions(entries)?,
            ("permissions", _) => {
                return Err(problem("permissions", "it is a table: write [permissions]"));
            }
            ("questions", _) => {
                return Err(problem("questions", "only [permissions] can be set yet"));
            }
            (name, _) => {
                return Err(problem(
                    shown(None, name),
                    "answers.toml holds only [permissions]",
                ));
            }
        }
    }
    Ok(asks)
}

fn problem(key: impl Into<String>, why: impl Into<String>) -> Problem {
    Problem {
        key: key.into(),
        why: why.into(),
    }
}

fn permissions(entries: &DeTable<'_>) -> Result<Asks, Problem> {
    let mut asks = Asks::default();
    for (name, value) in entries {
        let name = name.get_ref().as_ref();
        let key = shown(Some("permissions"), name);
        asks = match (name, value.get_ref()) {
            ("ask", DeValue::Array(items)) => {
                let list = items
                    .iter()
                    .enumerate()
                    .map(|(at, item)| {
                        entry(item.get_ref()).map_err(|why| problem(format!("{key}[{at}]"), why))
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                in_order(&list).map_err(|(at, why)| match at {
                    Some(at) => problem(format!("{key}[{at}]"), why),
                    None => problem(key, why),
                })?
            }
            ("ask", _) => {
                return Err(problem(
                    key,
                    "it is a list, such as [\"me for 30m\", \"no\"]",
                ));
            }
            ("always_me", _) => return Err(problem(key, "it can't be set yet")),
            _ => return Err(problem(key, "[permissions] holds only ask")),
        };
    }
    Ok(asks)
}

/// One entry of a list.
#[derive(Debug, Clone, Copy)]
enum Entry {
    /// The human, until they answer or for a time.
    Me(Option<Duration>),
    No,
}

fn entry(value: &DeValue<'_>) -> Result<Entry, String> {
    let DeValue::String(text) = value else {
        return Err("each entry is a text, such as \"me for 30m\"".to_owned());
    };
    match text.as_ref() {
        "no" => Ok(Entry::No),
        "me" => Ok(Entry::Me(None)),
        text => match text.strip_prefix("me for ") {
            Some(time) => minutes(time).map(|time| Entry::Me(Some(time))),
            None => Err("only \"me\", \"me for 30m\" and \"no\" can be listed yet".to_owned()),
        },
    }
}

/// The time `text` gives, in whole minutes or hours.
fn minutes(text: &str) -> Result<Duration, String> {
    let unreadable =
        || "its time is in whole minutes or hours: \"me for 30m\", \"me for 2h\"".to_owned();
    let (count, unit) = match (text.strip_suffix('m'), text.strip_suffix('h')) {
        (Some(count), _) => (count, 1),
        (None, Some(count)) => (count, 60),
        (None, None) => return Err(unreadable()),
    };
    if count.is_empty() || !count.bytes().all(|b| b.is_ascii_digit()) {
        return Err(unreadable());
    }
    // All digits, so what doesn't parse is only too large.
    let time = count
        .parse::<u32>()
        .ok()
        .map(|count| Duration::from_mins(u64::from(count) * unit));
    match time {
        Some(Duration::ZERO) => Err(unreadable()),
        Some(time) if time <= LONGEST => Ok(time),
        _ => Err("it is over 21 hours, the longest a request can be asked for".to_owned()),
    }
}

/// What `list` asks for, or why it can't be carried out and at which entry.
fn in_order(list: &[Entry]) -> Result<Asks, (Option<usize>, &'static str)> {
    use Entry::{Me, No};
    match list {
        [] => Err((None, "it asks nobody")),
        [Me(None)] => Ok(Asks { no_after: None }),
        [Me(Some(time)), No] => Ok(Asks {
            no_after: Some(*time),
        }),
        [No, ..] => Err((
            Some(0),
            "nobody would be asked before the no: put \"me for 1m\" or longer first",
        )),
        [Me(None), _, ..] => Err((
            Some(1),
            "it is never reached: \"me\" with no time is asked until you answer",
        )),
        [Me(Some(_))] => Err((
            Some(0),
            "say what happens after that time: end the list with \"no\", or leave the time out",
        )),
        [Me(Some(_)), Me(_), ..] => Err((Some(1), "\"me\" is in the list already")),
        [Me(Some(_)), No, _, ..] => Err((Some(2), "it is never reached: \"no\" ends the list")),
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn minutes(minutes: u64) -> Asks {
        Asks {
            no_after: Some(Duration::from_mins(minutes)),
        }
    }

    fn asking(list: &str) -> Result<Asks, Problem> {
        parse_answers(format!("[permissions]\nask = {list}\n").as_bytes())
    }

    /// The key `read` was refused by, and why.
    fn refused(read: Result<Asks, Problem>) -> (String, String) {
        let Problem { key, why } = read.unwrap_err();
        (key, why)
    }

    #[test]
    fn asks_the_human_for_the_time_the_file_gives_and_30_minutes_where_it_gives_none() {
        let forever = Asks { no_after: None };
        assert_eq!(
            [
                asking(r#"["me for 45m", "no"]"#),
                asking(r#"["me for 2h", "no"]"#),
                asking(r#"["me"]"#),
                parse_answers(b""),
                parse_answers(b"[permissions]\n"),
            ],
            [
                Ok(minutes(45)),
                Ok(minutes(120)),
                Ok(forever),
                Ok(minutes(30)),
                Ok(minutes(30)),
            ]
        );
    }

    #[test]
    fn a_clock_runs_out_later_by_as_long_as_the_machine_slept_and_says_one_time_till_then() {
        crate::testing::paused().block_on(async {
            let (clock, _running) = Clock::start(Duration::from_mins(30));
            let opened = Timestamp::UNIX_EPOCH;
            let after = |ms| opened + SignedDuration::from_millis(ms);
            let hour = 3_600_000;
            let said = [0, 400, 8 * hour].map(|ms| clock.runs_out(after(ms)));
            assert_eq!(
                said,
                [
                    Some(after(hour / 2)),
                    Some(after(hour / 2)),
                    Some(after(8 * hour + hour / 2))
                ]
            );
            tokio::time::advance(Duration::from_mins(30)).await;
            assert_eq!(clock.runs_out(after(9 * hour)), None);
        });
    }

    #[test]
    fn says_a_time_in_hours_only_where_it_is_whole_ones() {
        let said = [1, 30, 60, 90, 120].map(|minutes| in_words(Duration::from_mins(minutes)));
        assert_eq!(
            said,
            ["1 minute", "30 minutes", "1 hour", "90 minutes", "2 hours"]
        );
    }

    #[test]
    fn refuses_what_it_cant_do_yet_by_its_key() {
        for (text, key) in [
            ("[questions]\nask = [\"me\"]", "questions"),
            ("[questions.review]\nask = [\"me\"]", "questions"),
            (
                "[permissions]\nalways_me = [\"rm\"]",
                "permissions.always_me",
            ),
            (
                "[permissions]\nask = [\"approver\", \"me\"]",
                "permissions.ask[0]",
            ),
            (
                "[permissions]\nask = [\"me for 5m\", \"ann\"]",
                "permissions.ask[1]",
            ),
        ] {
            let (at, why) = refused(parse_answers(text.as_bytes()));
            assert_eq!(at, key, "{text}");
            assert!(why.contains("yet"), "{text}: {why}");
        }
    }

    #[test]
    fn refuses_a_key_or_a_value_that_isnt_the_files_by_its_key() {
        for (text, key) in [
            ("permission = 1", "permission"),
            ("permissions = 1", "permissions"),
            ("[permissions]\nasks = [\"me\"]", "permissions.asks"),
            ("[permissions]\nask = \"me\"", "permissions.ask"),
            (
                "[permissions]\nask = [\"me for 5m\", 1]",
                "permissions.ask[1]",
            ),
        ] {
            let (at, why) = refused(parse_answers(text.as_bytes()));
            assert_eq!(at, key, "{text}");
            assert!(!why.contains("yet"), "{text}: {why}");
        }
    }

    #[test]
    fn refuses_a_list_that_asks_nobody_stops_at_a_time_or_goes_on_past_its_end() {
        for (list, key, says) in [
            ("[]", "ask", "nobody"),
            (r#"["no"]"#, "ask[0]", "nobody would be asked"),
            (r#"["me for 30m"]"#, "ask[0]", "after that time"),
            (r#"["me", "no"]"#, "ask[1]", "never reached"),
            (r#"["me", "me"]"#, "ask[1]", "never reached"),
            (r#"["me for 5m", "me", "no"]"#, "ask[1]", "already"),
            (r#"["me for 5m", "no", "me"]"#, "ask[2]", "never reached"),
        ] {
            let (at, why) = refused(asking(list));
            assert_eq!(at, format!("permissions.{key}"), "{list}");
            assert!(why.contains(says), "{list}: {why}");
        }
    }

    #[test]
    fn refuses_a_time_it_cant_read_and_one_past_21_hours() {
        for time in [
            "", "0m", "0h", "30", "m", "30s", "30 m", "+5m", "-5m", "1.5h", "5M", "1h30m", "５m",
        ] {
            let (at, why) = refused(asking(&format!(r#"["me for {time}", "no"]"#)));
            assert_eq!(at, "permissions.ask[0]", "{time}");
            assert!(why.contains("\"me for 30m\""), "{time}: {why}");
        }
        for time in ["1261m", "22h", "99999999999999999999999m"] {
            let (at, why) = refused(asking(&format!(r#"["me for {time}", "no"]"#)));
            assert_eq!(at, "permissions.ask[0]", "{time}");
            assert!(why.contains("21 hours"), "{time}: {why}");
        }
        assert_eq!(asking(r#"["me for 21h", "no"]"#), Ok(minutes(21 * 60)));
    }

    #[test]
    fn refuses_a_file_that_isnt_toml_by_its_line_and_quotes_none_of_it() {
        let not_toml = refused(parse_answers(b"[permissions]\nask = [\"s3cret\n"));
        let not_text = refused(parse_answers(b"\xff"));
        assert_eq!(
            [not_toml, not_text],
            [
                ("answers.toml", "it isn't valid TOML, at line 2"),
                ("answers.toml", "it isn't UTF-8"),
            ]
            .map(|(key, why)| (key.to_owned(), why.to_owned()))
        );
    }

    proptest! {
        #[test]
        fn takes_every_whole_minute_up_to_21_hours_and_none_past_it(time in 0u64..3000) {
            let read = asking(&format!(r#"["me for {time}m", "no"]"#));
            prop_assert_eq!(read.ok(), (1..=1260).contains(&time).then(|| minutes(time)));
        }
    }
}
