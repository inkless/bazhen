//! Who is asked for an answer an agent waits on, and for how long: `answers.toml` in the config
//! directory lists names in order, each with the time it is asked for. A permission request is asked
//! of the human alone, and its list may end in "no". What agents ask in a layer's own table
//! ([`AskTable`]) may be asked of agents first, and of the human last. What the file holds that can't
//! be carried out refuses it whole, by its key, so nobody counts on a line that does nothing.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex as StdMutex, PoisonError};
use std::time::Duration;

use bazhen_protocol::ids::AttentionId;
use bazhen_protocol::names::AgentName;
use jiff::{SignedDuration, Timestamp};
use tokio::time::Instant;
use tokio_util::sync::{CancellationToken, DropGuard};
use toml::de::{DeArray, DeTable, DeValue};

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
            Some(time) => format!(
                "A permission request is asked of you. After {} the answer is no.",
                in_words(time)
            ),
            None => "A permission request is asked of you until you answer.".to_owned(),
        }
    }
}

/// The table of `answers.toml` a layer reads, for what agents ask through it. The table holds a
/// list, `ask`, and one of its own for each name something asked can have, as `[questions.plan]`.
#[derive(Debug, Clone, Copy)]
pub struct AskTable {
    /// The table's name, which is what agents ask, in the plural.
    pub name: &'static str,
    /// The layer's own word in a list, for an agent only the layer can tell: no new agent can be
    /// given it as a name.
    pub word: &'static str,
    /// Whom `word` means, as the human reads it.
    pub means: &'static str,
    /// How long `word` is asked, before the human is, where no list says who is.
    pub time: Duration,
    /// Whether what agents ask can be named this.
    pub names: fn(&str) -> bool,
}

/// The words with a meaning of their own in every list, which no new agent can be named.
const WORDS: [&str; 3] = ["me", "no", "approver"];

/// The word of the lists that `name` is, whatever its case, `table`'s own among them.
pub(crate) fn word_of(name: &str, table: Option<&AskTable>) -> Option<&'static str> {
    WORDS
        .into_iter()
        .chain(table.map(|table| table.word))
        .find(|word| word.eq_ignore_ascii_case(name))
}

/// Why no agent can be named `word`, one of [`word_of`]'s.
pub(crate) fn has_a_meaning(word: &str) -> String {
    format!(
        "no agent can be named {word}: it has a meaning of its own in {ANSWERS_FILE}; pick another name"
    )
}

/// An agent asked before the human is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Turn {
    /// Its name, or the table's own word.
    pub who: String,
    /// How long it is asked; none, and it is for as long as it can answer.
    pub time: Option<Duration>,
}

/// Whom the file has asked.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Answers {
    pub permissions: Asks,
    /// The lists of a layer's table, by the name of what is asked; the one for any other is under
    /// none. The human is asked after each.
    pub lists: BTreeMap<Option<String>, Vec<Turn>>,
}

impl Answers {
    /// The agents asked, in order, before the human is, of what is asked under `name`.
    pub(crate) fn turns(&self, table: &AskTable, name: Option<&str>) -> Vec<Turn> {
        self.lists
            .get(&name.map(str::to_owned))
            .or_else(|| self.lists.get(&None))
            .cloned()
            .unwrap_or_else(|| {
                vec![Turn {
                    who: table.word.to_owned(),
                    time: Some(table.time),
                }]
            })
    }

    /// What the file means, as a person reads it before they confirm it.
    pub(crate) fn in_words(&self, table: Option<&AskTable>) -> String {
        let mut said = vec![self.permissions.in_words()];
        if let Some(table) = table {
            let (first, rest) = table.name.split_at(table.name.len().min(1));
            let asked = first.to_ascii_uppercase() + rest;
            said.push(format!(
                "{asked} {}",
                said_of(table, &self.turns(table, None))
            ));
            said.extend(self.lists.iter().filter_map(|(name, turns)| {
                let name = name.as_ref()?;
                Some(format!("{asked} named {name} {}", said_of(table, turns)))
            }));
        }
        said.join(" ")
    }
}

/// Who `turns` has asked, as the end of a sentence.
fn said_of(table: &AskTable, turns: &[Turn]) -> String {
    let agents = turns.iter().map(|turn| {
        let who = if turn.who == table.word {
            table.means
        } else {
            &turn.who
        };
        // The human confirms the list by this, so it says what no time costs them.
        match turn.time.map(in_words) {
            Some(time) => format!("go to {who} for {time}, then "),
            None => format!(
                "go to {who} with no time limit, and only once that agent stops or closes do they "
            ),
        }
    });
    agents.collect::<String>() + "come to you."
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

/// Whom the file's `bytes` have asked, with the table `asked` a layer reads; what it leaves out is
/// as with no file.
///
/// # Errors
///
/// [`Problem`], for the first thing in it that can't be carried out.
pub fn parse_answers(bytes: &[u8], asked: Option<&AskTable>) -> Result<Answers, Problem> {
    let table = toml_table(bytes).map_err(|why| problem(ANSWERS_FILE, why))?;
    let mut answers = Answers::default();
    let holds = asked.map_or_else(
        || format!("{ANSWERS_FILE} holds only [permissions]"),
        |asked| {
            format!(
                "{ANSWERS_FILE} holds only [permissions] and [{}]",
                asked.name
            )
        },
    );
    for (name, value) in &table {
        let name = name.get_ref().as_ref();
        let asked = asked.filter(|asked| asked.name == name);
        match (name, asked, value.get_ref()) {
            ("permissions", _, DeValue::Table(entries)) => {
                answers.permissions = permissions(entries)?;
            }
            (_, Some(asked), DeValue::Table(entries)) => answers.lists = lists(entries, asked)?,
            ("permissions", ..) | (_, Some(_), _) => {
                return Err(problem(name, format!("it is a table: write [{name}]")));
            }
            _ => return Err(problem(shown(None, name), holds)),
        }
    }
    Ok(answers)
}

/// The lists of the table `asked`, as [`Answers::lists`] keeps them.
fn lists(
    entries: &DeTable<'_>,
    asked: &AskTable,
) -> Result<BTreeMap<Option<String>, Vec<Turn>>, Problem> {
    let mut lists = BTreeMap::new();
    for (name, value) in entries {
        let name = name.get_ref().as_ref();
        let key = shown(Some(asked.name), name);
        match value.get_ref() {
            DeValue::Array(items) if name == "ask" => {
                lists.insert(None, turns(&key, items, asked)?);
            }
            DeValue::Table(_) if !(asked.names)(name) => {
                return Err(problem(key, "nothing agents ask can have that name"));
            }
            DeValue::Table(entries) => {
                for (within, value) in entries {
                    let within = within.get_ref().as_ref();
                    let key = shown(Some(&key), within);
                    match value.get_ref() {
                        DeValue::Array(items) if within == "ask" => {
                            lists.insert(Some(name.to_owned()), turns(&key, items, asked)?);
                        }
                        _ if within == "ask" => return Err(problem(key, not_a_list(asked))),
                        _ => return Err(problem(key, "a name's table holds only ask")),
                    }
                }
            }
            _ if name == "ask" => return Err(problem(key, not_a_list(asked))),
            _ => {
                let holds = format!("[{0}] holds only ask, and tables as [{0}.plan]", asked.name);
                return Err(problem(key, holds));
            }
        }
    }
    Ok(lists)
}

fn not_a_list(asked: &AskTable) -> String {
    format!("it is a list, such as [\"{} for 15m\", \"me\"]", asked.word)
}

/// The agents the list `items` under `key` has asked before the human.
fn turns(key: &str, items: &DeArray<'_>, asked: &AskTable) -> Result<Vec<Turn>, Problem> {
    let mut turns: Vec<Turn> = Vec::new();
    let mut human = false;
    for (at, item) in items.iter().enumerate() {
        let refused = |why: String| problem(format!("{key}[{at}]"), why);
        let (who, time) = turn(item.get_ref(), asked).map_err(refused)?;
        if who == "no" {
            return Err(refused(format!(
                "no answer can be given for you to {}, which aren't yes or no: end the list with \
                 \"me\", and dismiss what you won't answer",
                asked.name
            )));
        }
        if human {
            let why = "it is never reached: \"me\" is asked until you answer";
            return Err(refused(why.to_owned()));
        }
        if who == "me" {
            if time.is_some() {
                let why =
                    "write \"me\" with no time: it waits for you until you answer or dismiss it";
                return Err(refused(why.to_owned()));
            }
            human = true;
        } else if turns.iter().any(|turn| turn.who.eq_ignore_ascii_case(&who)) {
            return Err(refused(format!("\"{who}\" is in the list already")));
        } else {
            turns.push(Turn { who, time });
        }
    }
    match turns.last() {
        None if !human => Err(problem(key, "it asks nobody")),
        Some(Turn { time: Some(_), .. }) if !human => Err(problem(
            format!("{key}[{}]", turns.len() - 1),
            "say who is asked after that time: end the list with \"me\", or leave the time out",
        )),
        _ => Ok(turns),
    }
}

/// One entry of a layer's list: who, and for how long.
fn turn(value: &DeValue<'_>, asked: &AskTable) -> Result<(String, Option<Duration>), String> {
    let DeValue::String(text) = value else {
        return Err(format!(
            "each entry is a text, such as \"{} for 15m\"",
            asked.word
        ));
    };
    let (who, time) = match text.split_once(" for ") {
        Some((who, time)) => (who, Some(minutes(time)?)),
        None => (text.as_ref(), None),
    };
    match word_of(who, Some(asked)) {
        Some("approver") => Err("\"approver\" can't be listed yet".to_owned()),
        Some(word) if word == who => Ok((who.to_owned(), time)),
        Some(word) => Err(format!("write it \"{word}\"")),
        None if AgentName::parse(who).is_ok() => Ok((who.to_owned(), time)),
        None => Err(format!(
            "an entry is \"{}\", an agent's name or \"me\", each agent with a time, such as \
             \"{0} for 15m\"",
            asked.word
        )),
    }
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
    let unreadable = || "a time is in whole minutes or hours: \"for 30m\", \"for 2h\"".to_owned();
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
        _ => Err("it is over 21 hours, the longest one can be asked for".to_owned()),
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

/// A layer's table, for tests.
#[cfg(test)]
pub(crate) mod testing {
    use super::*;

    pub(crate) const QUESTIONS: AskTable = AskTable {
        name: "questions",
        word: "lead",
        means: "whoever gave the task",
        time: Duration::from_mins(15),
        names: |name| name != "Bad",
    };
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::testing::QUESTIONS;
    use super::*;

    fn minutes(minutes: u64) -> Asks {
        Asks {
            no_after: Some(Duration::from_mins(minutes)),
        }
    }

    fn asking(list: &str) -> Result<Asks, Problem> {
        parse_answers(format!("[permissions]\nask = {list}\n").as_bytes(), None)
            .map(|read| read.permissions)
    }

    /// The key `read` was refused by, and why.
    fn refused<T: std::fmt::Debug>(read: Result<T, Problem>) -> (String, String) {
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
                parse_answers(b"", None).map(|read| read.permissions),
                parse_answers(b"[permissions]\n", None).map(|read| read.permissions),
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
            let (at, why) = refused(parse_answers(text.as_bytes(), None));
            assert_eq!(at, key, "{text}");
            assert!(why.contains("yet"), "{text}: {why}");
        }
    }

    #[test]
    fn refuses_a_key_or_a_value_that_isnt_the_files_by_its_key() {
        for (text, key) in [
            ("permission = 1", "permission"),
            ("[questions]\nask = [\"me\"]", "questions"),
            ("permissions = 1", "permissions"),
            ("[permissions]\nasks = [\"me\"]", "permissions.asks"),
            ("[permissions]\nask = \"me\"", "permissions.ask"),
            (
                "[permissions]\nask = [\"me for 5m\", 1]",
                "permissions.ask[1]",
            ),
        ] {
            let (at, why) = refused(parse_answers(text.as_bytes(), None));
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
            assert!(why.contains("\"for 30m\""), "{time}: {why}");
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
        let not_toml = refused(parse_answers(b"[permissions]\nask = [\"s3cret\n", None));
        let not_text = refused(parse_answers(b"\xff", None));
        assert_eq!(
            [not_toml, not_text],
            [
                ("answers.toml", "it isn't valid TOML, at line 2"),
                ("answers.toml", "it isn't UTF-8"),
            ]
            .map(|(key, why)| (key.to_owned(), why.to_owned()))
        );
    }

    fn turn(who: &str, minutes: Option<u64>) -> Turn {
        Turn {
            who: who.to_owned(),
            time: minutes.map(Duration::from_mins),
        }
    }

    fn questions(text: &str) -> Result<Answers, Problem> {
        parse_answers(text.as_bytes(), Some(&QUESTIONS))
    }

    #[test]
    fn asks_by_the_list_of_the_name_then_the_general_one_then_the_layers_own() {
        let general = "[questions]\nask = [\"lead for 5m\", \"codex-lead for 2h\", \"me\"]\n";
        let named = "[questions.plan]\nask = [\"me\"]\n[questions.review]\nask = [\"lead\"]\n";
        let asked = |text: &str| {
            let read = questions(text).unwrap();
            [Some("plan"), Some("review"), Some("merge"), None]
                .map(|name| read.turns(&QUESTIONS, name))
        };
        let own = vec![turn("lead", Some(15))];
        let list = vec![turn("lead", Some(5)), turn("codex-lead", Some(120))];
        let review = vec![turn("lead", None)];
        assert_eq!(
            asked(&format!("{general}{named}")),
            [vec![], review.clone(), list.clone(), list]
        );
        assert_eq!(asked(named), [vec![], review, own.clone(), own.clone()]);
        assert_eq!(asked("[questions.plan]\n"), [(); 4].map(|()| own.clone()));
    }

    #[test]
    fn takes_entries_after_an_agent_with_no_time_which_may_stop() {
        let turns = |list: &str| {
            let read = questions(&format!("[questions]\nask = {list}\n")).unwrap();
            read.turns(&QUESTIONS, None)
        };
        assert_eq!(turns(r#"["lead", "me"]"#), [turn("lead", None)]);
        assert_eq!(
            turns(r#"["lead", "ann for 1h", "me"]"#),
            [turn("lead", None), turn("ann", Some(60))]
        );
        assert_eq!(
            turns(r#"["leda32m" ,"codex-leado"]"#),
            [turn("leda32m", None), turn("codex-leado", None)]
        );
    }

    #[test]
    fn refuses_a_layers_list_it_cant_carry_out_by_its_key() {
        for (list, key, says) in [
            ("[]", "", "it asks nobody"),
            (r#"["no"]"#, "[0]", "dismiss what you won't answer"),
            (r#"["lead for 5m", "no"]"#, "[1]", "aren't yes or no"),
            (r#"["me", "no"]"#, "[1]", "aren't yes or no"),
            (r#"["me for 5m"]"#, "[0]", "with no time"),
            (r#"["me", "lead"]"#, "[1]", "never reached"),
            (r#"["lead", "me", "ann"]"#, "[2]", "never reached"),
            (r#"["ann for 5m", "bob for 5m"]"#, "[1]", "say who is asked"),
            (r#"["ann for 5m", "Ann for 5m", "me"]"#, "[1]", "already"),
            (r#"["Lead"]"#, "[0]", "write it \"lead\""),
            (r#"["approver for 5m", "me"]"#, "[0]", "yet"),
            (r#"["ann for 5s", "me"]"#, "[0]", "whole minutes"),
            (r#"["ann for 22h", "me"]"#, "[0]", "over 21 hours"),
            (r#"["an agent", "me"]"#, "[0]", "an agent's name"),
            ("[1]", "[0]", "a text"),
        ] {
            for table in ["questions", "questions.review"] {
                let (at, why) = refused(questions(&format!("[{table}]\nask = {list}\n")));
                assert_eq!(at, format!("{table}.ask{key}"), "{list}");
                assert!(why.contains(says), "{list}: {why}");
            }
        }
    }

    #[test]
    fn refuses_what_isnt_a_list_or_a_name_in_a_layers_table_by_its_key() {
        for (text, key) in [
            ("questions = 1", "questions"),
            ("[questions]\nask = \"lead\"", "questions.ask"),
            ("[questions]\nlead = \"15m\"", "questions.lead"),
            ("[questions.Bad]\nask = [\"me\"]", "questions.Bad"),
            ("[questions.plan]\nask = 1", "questions.plan.ask"),
            ("[questions.plan]\nwho = [\"me\"]", "questions.plan.who"),
            ("[question]\nask = [\"me\"]", "question"),
        ] {
            assert_eq!(refused(questions(text)).0, key, "{text}");
        }
        assert_eq!(
            refused(questions("[question]")).1,
            "answers.toml holds only [permissions] and [questions]"
        );
    }

    #[test]
    fn says_who_is_asked_first_and_that_the_human_is_last_in_words() {
        let said = |text: &str| questions(text).unwrap().in_words(Some(&QUESTIONS));
        let permission = "A permission request is asked of you. After 30 minutes the answer is no.";
        assert_eq!(
            said(""),
            format!(
                "{permission} Questions go to whoever gave the task for 15 minutes, then come to \
                 you."
            )
        );
        assert_eq!(
            said(
                "[questions]\nask = [\"lead for 5m\", \"codex-lead for 1h\", \"me\"]\n\
                 [questions.plan]\nask = [\"me\"]\n[questions.review]\nask = [\"lead\"]\n"
            ),
            format!(
                "{permission} Questions go to whoever gave the task for 5 minutes, then go to \
                 codex-lead for 1 hour, then come to you. Questions named plan come to you. \
                 Questions named review go to whoever gave the task with no time limit, and only \
                 once that agent stops or closes do they come to you."
            )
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
