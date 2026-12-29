//! What says how links stand: each plugin the human confirmed that has `[links]`, for the links it
//! wants, and for the others the program they confirmed as [`PROGRAM`]. Each is a script that is
//! given links on the tasks shown, one a line as JSON, and answers a line for each it knows
//! ([`answers`]). Bazhen reads nothing at an address itself. The last to say something about a link
//! wins, a script, an agent or the human, so a script's next answer replaces what a hand said unless
//! it answers with what it was given.

mod readings;

use std::collections::HashMap;
use std::io::{Read as _, Write as _};
use std::process::ExitCode;
use std::time::Duration;

use bazhen_daemon::layer::{HookError, LayerTx, OUTPUT_MAX, Printed, WorkCore};
use bazhen_protocol::edge::Refused;
use bazhen_protocol::ids::{LinkId, TaskId};
use bazhen_protocol::nullable::Nullable;
use bazhen_protocol::tasks::Link;
use bazhen_protocol::text::{literal, title_safe, trim};
use bazhen_protocol::views::Tone;
use futures_util::StreamExt as _;
use futures_util::stream::FuturesUnordered;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::time::MissedTickBehavior;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use crate::plugin_parts::{LINKS, Links};
use crate::store::task_reads::LINK;
use crate::store::task_verbs::link_task;
use crate::task_verbs::Granting;
use crate::task_verbs::link::{GivenLabel, as_said, said};
#[cfg(feature = "schema")]
use crate::task_verbs::link::{LINK_WORDS_MAX_CHARS, given_labels_schema};
use crate::views::finished_since;
pub(crate) use readings::LinksPlugin;
use readings::{Left, Reader, Readings, Turn};

/// The name the script is confirmed by.
const PROGRAM: &str = "links";

/// How often to look for links to be read: one added since is, by a run of its own.
const LOOK: Duration = Duration::from_mins(1);

/// How many intervals of what reads a link may pass after its last answer before that is no longer to
/// be trusted.
const STALE: u32 = 3;

/// The most links one run is given, so what it prints of them fits what a run may print, but for the
/// longest of names and labels.
const ASKED_MAX: usize = 100;

/// What answers for the links.
pub(crate) trait Script: Sync {
    /// What the human's script prints, given `words`; none where they confirmed none.
    fn run(&self, words: &str) -> impl Future<Output = Option<Printed>> + Send;

    /// The plugins confirmed that read links, by name, or why that isn't known.
    fn plugins(&self) -> impl Future<Output = Result<Vec<LinksPlugin>, HookError>> + Send {
        std::future::ready(Ok(Vec::new()))
    }

    /// What the plugin `name` prints, given `words`; none where it is no longer confirmed.
    fn run_plugin(
        &self,
        _name: &str,
        _words: &str,
    ) -> impl Future<Output = Option<Printed>> + Send {
        std::future::ready(None)
    }
}

impl Script for WorkCore {
    fn run(&self, words: &str) -> impl Future<Output = Option<Printed>> + Send {
        self.run_program(PROGRAM, words)
    }

    async fn plugins(&self) -> Result<Vec<LinksPlugin>, HookError> {
        let confirmed = self.confirmed_plugins(LINKS).await?.into_iter();
        let plugin = confirmed.filter_map(|part| {
            Some(LinksPlugin {
                // Checked as the plugin was read.
                links: Links::of(&part.table).ok()?,
                name: part.plugin,
                fingerprint: part.fingerprint,
            })
        });
        Ok(plugin.collect())
    }

    fn run_plugin(&self, name: &str, words: &str) -> impl Future<Output = Option<Printed>> + Send {
        self.run_plugin(name, LINKS, words, OUTPUT_MAX)
    }
}

/// A link the script is asked of, as it was when it was asked.
pub(crate) struct Asked {
    task: TaskId,
    link: Link,
    said_at: i64,
    read_ms: Option<i64>,
}

/// Asks the human's plugins and script beside the daemon, until `stop`.
pub(crate) fn start(core: WorkCore, stop: CancellationToken, tracker: &TaskTracker) {
    tracker.spawn(async move { keep_asking(&core, &core, &stop).await });
}

/// Looks each [`LOOK`] for what is to be read, and has each plugin of `script` and the script itself
/// read its links beside the others, until `stop`, which ends the runs under way.
pub(crate) async fn keep_asking(core: &WorkCore, script: &impl Script, stop: &CancellationToken) {
    let asking = async {
        let mut readings = Readings::default();
        let mut runs = FuturesUnordered::new();
        let mut looks = tokio::time::interval(LOOK);
        looks.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                biased;
                Some((reader, every, began, left)) = runs.next() => {
                    readings.end(&reader, every, began, left);
                }
                // The look's own time, not when the links were read: a run each minute would else
                // often miss a look.
                now = looks.tick() => match there_is(core, script).await {
                    Ok((links, plugins)) => {
                        let (due, waiting) = readings.begin(links, &plugins, now);
                        for turn in due {
                            runs.push(async move {
                                let (reader, every) = (turn.reader.clone(), turn.every);
                                (reader, every, now, take(core, script, turn).await)
                            });
                        }
                        for turn in waiting {
                            record(core, turn.links, HashMap::new(), turn.every * STALE).await;
                        }
                    }
                    Err(err) => tracing::warn!("bazhen: the links weren't read: {err}"),
                },
            }
        }
    };
    tokio::select! {
        biased;
        () = stop.cancelled() => {}
        () = asking => {}
    }
}

/// The links there are, and the plugins that read links. Without the plugins no link is anyone's:
/// theirs aren't the script's.
async fn there_is(
    core: &WorkCore,
    script: &impl Script,
) -> Result<(Vec<Asked>, Vec<LinksPlugin>), HookError> {
    Ok((shown_links(core).await?, script.plugins().await?))
}

/// The links of the tasks the Tasks screen shows, the newest first.
pub(crate) async fn shown_links(core: &WorkCore) -> Result<Vec<Asked>, HookError> {
    let read = core.read(|gated| {
        gated.query_map(
            &format!(
                "SELECT task_id, {LINK}, updated_event_id, read_ms
                   FROM task_links
                  WHERE task_id IN
                    (SELECT id FROM tasks WHERE state = 'open' OR finished_at > ?)
                  ORDER BY created_event_id DESC"
            ),
            [finished_since()],
            |row| {
                let (task, link): (String, String) = (row.get(0)?, row.get(1)?);
                Ok(TaskId::parse(&task)
                    .zip(serde_json::from_str(&link).ok())
                    .map(|(task, link)| (task, link, row.get(2), row.get(3))))
            },
        )
    });
    let mut links = Vec::new();
    for (task, link, said_at, read_ms) in read.await??.into_iter().flatten() {
        links.push(Asked {
            task,
            link,
            said_at: said_at?,
            read_ms: read_ms?,
        });
    }
    Ok(links)
}

/// Asks the human's own script of `links`, as [`take`] does.
#[cfg(test)]
pub(crate) async fn ask(core: &WorkCore, script: &impl Script, links: Vec<Asked>) -> Left {
    let turn = Turn {
        reader: Reader::Script,
        every: crate::plugin_parts::EVERY,
        links,
    };
    take(core, script, turn).await
}

/// Has the reader of `turn` read its links, [`ASKED_MAX`] a run, and records what it answers, and of
/// which it has given no answer for [`STALE`] intervals. It runs no more once it isn't confirmed.
async fn take(core: &WorkCore, script: &impl Script, turn: Turn) -> Left {
    let Turn {
        reader,
        every,
        links,
    } = turn;
    let who = match &reader {
        Reader::Script => "the links script".to_owned(),
        Reader::Plugin { name, .. } => format!("the links script of the plugin {name}"),
    };
    let mut said = HashMap::new();
    let mut left = Left::default();
    let mut given = 0;
    for asked in links.chunks(ASKED_MAX) {
        let words = words(asked);
        let printed = match &reader {
            Reader::Script => script.run(&words).await,
            Reader::Plugin { name, .. } => script.run_plugin(name, &words).await,
        };
        let Some(printed) = printed else {
            break;
        };
        given += asked.len();
        let ids: Vec<&LinkId> = asked.iter().map(|asked| &asked.link.id).collect();
        let (answered, unused) = answers(&printed.stdout, &ids);
        if let Some(why) = printed.failure {
            tracing::warn!("bazhen: {who} failed: {why}");
            let unanswered = ids.into_iter().filter(|id| !answered.contains_key(id));
            left.failed.extend(unanswered.cloned());
        }
        if let Some(first) = unused.first() {
            let count = unused.len();
            tracing::warn!(
                "bazhen: {count} of the lines {who} printed couldn't be used, the first of them \
                 line {first}"
            );
        }
        said.extend(answered);
    }
    let not_given = links.iter().skip(given);
    left.not_given = not_given.map(|asked| asked.link.id.clone()).collect();
    record(core, links, said, every * STALE).await;
    left
}

/// Records of `links` what was `said` of each, and of one nothing was said of that it wasn't read, if
/// its last answer is `stale`.
async fn record(
    core: &WorkCore,
    links: Vec<Asked>,
    mut said: HashMap<LinkId, Said>,
    stale: Duration,
) {
    let now = jiff::Timestamp::now().as_millisecond();
    for asked in links {
        let (link, read) = match said.remove(&asked.link.id) {
            Some(Said { name, labels }) => {
                let mut link = as_said(&asked.link, name, labels);
                link.not_read_since = None;
                (link, Some(now))
            }
            None => match unread(&asked, now, stale) {
                Some(link) => (link, None),
                None => continue,
            },
        };
        let task = asked.task.clone();
        let told = core.write(move |tx| settle(tx, &asked, link, read)).await;
        if let Err(err) = told.map_err(Granting::from).flatten() {
            let why = err.message();
            tracing::warn!("bazhen: how a link of {task} stands wasn't kept: {why}");
        }
    }
}

/// `links` as the script is given them: each as `tasks show --json` has it, on a line of its own.
fn words(links: &[Asked]) -> String {
    let written = links
        .iter()
        .filter_map(|asked| serde_json::to_string(&asked.link).ok());
    written.map(|line| line + "\n").collect()
}

/// `asked`'s link marked as not read since a script last answered for it, if that is as long ago as
/// `stale` by `now` and it isn't marked yet.
fn unread(asked: &Asked, now: i64, stale: Duration) -> Option<Link> {
    let read = asked.read_ms?;
    let ago = u128::try_from(now.saturating_sub(read)).unwrap_or_default();
    if asked.link.not_read_since.is_some() || ago < stale.as_millis() {
        return None;
    }
    let since = jiff::Timestamp::from_millisecond(read).ok()?;
    Some(Link {
        not_read_since: Some(format!("{since:.3}")),
        ..asked.link.clone()
    })
}

/// Records that `asked`'s link says what `link` does, and that the script said so at `read`, if it
/// did. Nothing where somebody said something about the link, or took it off, while the script ran;
/// no event where it says the same.
fn settle(tx: &LayerTx<'_>, asked: &Asked, link: Link, read: Option<i64>) -> Result<(), Granting> {
    let id = asked.link.id.as_str();
    let as_asked: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM task_links WHERE id = ? AND updated_event_id = ?)",
        (id, asked.said_at),
        |row| row.get(0),
    )?;
    if !as_asked {
        return Ok(());
    }
    if link != asked.link {
        link_task(tx, &asked.task, link)?;
    }
    if read.is_some() {
        tx.execute("UPDATE task_links SET read_ms = ? WHERE id = ?", (read, id))?;
    }
    Ok(())
}

/// A line of what the script prints, what it says of a link: what it doesn't give stays as it was.
/// Whatever else the line holds is left alone, so it may be the line it was given, changed.
/// Published for whoever writes the script; a line it is given is a [`Link`].
#[derive(Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct LinksScriptAnswer {
    #[cfg_attr(
        feature = "schema",
        schemars(schema_with = "crate::views::id_schema::<bazhen_protocol::ids::kind::Link>")
    )]
    pub id: LinkId,
    /// Null, as a link with no name has it, says nothing.
    #[serde(
        default,
        deserialize_with = "Nullable::present",
        skip_serializing_if = "Nullable::is_absent"
    )]
    #[cfg_attr(
        feature = "schema",
        schemars(with = "Option<String>", length(min = 1, max = LINK_WORDS_MAX_CHARS))
    )]
    pub name: Nullable<String>,
    /// All its labels from now on.
    #[serde(
        default,
        deserialize_with = "bazhen_protocol::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(schema_with = "given_labels_schema"))]
    pub labels: Option<Vec<GivenLabel>>,
}

/// The name is a script's text: this shows only how long it is.
impl std::fmt::Debug for LinksScriptAnswer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LinksScriptAnswer")
            .field("id", &self.id)
            .field("name", &self.name.value().map(String::len))
            .field("labels", &self.labels)
            .finish()
    }
}

/// What the script says of a link, as a link holds it.
pub(crate) struct Said {
    pub(crate) name: Option<String>,
    pub(crate) labels: Option<Vec<GivenLabel>>,
}

/// What the script `printed` says of the links it was `asked` of, and the numbers of the lines
/// that can't be used. The last line for a link wins.
pub(crate) fn answers(printed: &str, asked: &[&LinkId]) -> (HashMap<LinkId, Said>, Vec<usize>) {
    let mut by_link = HashMap::new();
    let mut unused = Vec::new();
    for (number, answer) in read(printed) {
        match answer {
            Ok((id, said)) if asked.contains(&&id) => {
                by_link.insert(id, said);
            }
            _ => unused.push(number),
        }
    }
    (by_link, unused)
}

/// Each line of what the script `printed` that isn't blank, by its number: what it says, or why it
/// can't be used.
fn read(printed: &str) -> impl Iterator<Item = (usize, Result<(LinkId, Said), String>)> {
    let lines = (1..).zip(printed.lines());
    lines
        .filter(|(_, line)| !trim(line).is_empty())
        .map(|(number, line)| (number, answer(line)))
}

/// What `line` says, or why it can't be used: it names no link, or says something a link can't hold.
fn answer(line: &str) -> Result<(LinkId, Said), String> {
    let LinksScriptAnswer { id, name, labels } =
        serde_json::from_str(line).map_err(|err| unread_as(line, &err))?;
    let (name, labels) = said(name.value().cloned(), labels).map_err(|Refused(why)| why)?;
    Ok((id, Said { name, labels }))
}

/// Why `line` wasn't read, as `err` has it, but for a tone that is none of the app's, which is said
/// in the words of docs/programs.md.
fn unread_as(line: &str, err: &serde_json::Error) -> String {
    let Ok(value) = serde_json::from_str::<Value>(line) else {
        return format!("it isn't JSON: {}", in_line(err));
    };
    let labels = value.get("labels").and_then(Value::as_array);
    let mut tones = labels.into_iter().flatten().filter_map(|l| l.get("tone"));
    let unknown = tones.find(|tone| tone.is_string() && Tone::deserialize(*tone).is_err());
    match unknown.and_then(Value::as_str) {
        Some(tone) => format!("\"tone\" is {}; use {}", literal(tone), tone_names()),
        None => in_line(err),
    }
}

/// The app's tones as a sentence lists them.
fn tone_names() -> String {
    let name = |tone| serde_json::to_value(tone).ok()?.as_str().map(str::to_owned);
    let mut names: Vec<String> = Tone::ALL.into_iter().filter_map(name).collect();
    let last = names.pop().unwrap_or_default();
    format!("{} or {last}", names.join(", "))
}

/// What `err` says of a line read by itself, where every place is in line 1.
fn in_line(err: &serde_json::Error) -> String {
    err.to_string().replace(" at line 1 column ", " at column ")
}

/// Says on stdout why each line on stdin can't be used as what a links script prints, by the
/// daemon's own reading of one, and fails if there is such a line. That a link has the id a line
/// gives isn't looked at.
pub fn check_links() -> ExitCode {
    let mut printed = Vec::new();
    if let Err(err) = std::io::stdin().read_to_end(&mut printed) {
        let _ = writeln!(std::io::stderr(), "stdin can't be read: {err}");
        return ExitCode::FAILURE;
    }
    let (said, usable) = checked(&String::from_utf8_lossy(&printed));
    // Output that can't be written has no one to tell.
    let _ = write!(std::io::stdout(), "{said}");
    if usable {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// What [`check_links`] says of `printed`, and whether every line can be used.
pub(crate) fn checked(printed: &str) -> (String, bool) {
    let mut unused = Vec::new();
    let mut used = 0;
    for (number, answer) in read(printed) {
        match answer {
            Ok(_) => used += 1,
            Err(why) => unused.push(format!("line {number}: {}.\n", shown(&why))),
        }
    }
    if unused.is_empty() {
        return (format!("lines that can be used: {used}\n"), true);
    }
    (unused.concat(), false)
}

/// `why` as a terminal may show it: it can quote what the line holds.
fn shown(why: &str) -> String {
    let safe = |c: char| title_safe(c.encode_utf8(&mut [0; 4]));
    why.chars().map(|c| if safe(c) { c } else { '?' }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What `printed` says of links 1 and 2, by their number, and the lines it can't use.
    fn read_of(printed: &str) -> (Vec<(usize, Said)>, Vec<usize>) {
        let ids = [1, 2].map(|n| LinkId::mint(1, [n; 16]));
        let (mut by_link, unused) = answers(printed, &ids.each_ref());
        let numbered = (1..).zip(&ids);
        let said = numbered.filter_map(|(n, id)| Some((n, by_link.remove(id)?)));
        (said.collect(), unused)
    }

    fn line(n: u8, rest: &str) -> String {
        format!("{{\"id\": \"{}\"{rest}}}\n", LinkId::mint(1, [n; 16]))
    }

    fn label(text: &str, tone: Option<Tone>) -> GivenLabel {
        let text = text.to_owned();
        GivenLabel { text, tone }
    }

    #[test]
    fn reads_a_line_a_link_with_what_it_says_and_leaves_alone_what_else_it_holds() {
        let printed = [
            line(1, r#", "labels": [{"text": "old"}]"#),
            "\n".to_owned(),
            line(
                1,
                r#", "name": " #431 ", "labels": [{"text": "CI failing", "tone": "danger"}, {"text": "p1"}]"#,
            ),
            line(
                2,
                r#", "address": "https://code.example/2", "name": null, "labels": []"#,
            ),
        ];
        let (said, unused) = read_of(&printed.concat());
        let said: Vec<_> = said
            .into_iter()
            .map(|(n, s)| (n, s.name, s.labels))
            .collect();
        assert_eq!(
            (said, unused),
            (
                vec![
                    (
                        1,
                        Some("#431".to_owned()),
                        Some(vec![
                            label("CI failing", Some(Tone::Danger)),
                            label("p1", None)
                        ])
                    ),
                    (2, None, Some(Vec::new())),
                ],
                Vec::new()
            )
        );
    }

    #[test]
    fn leaves_out_each_line_it_cant_use_by_its_number_and_reads_the_others() {
        let long = "x".repeat(41);
        let six = [r#"{"text": "a"}"#; 6].join(", ");
        let printed = [
            "CI failing\n".to_owned(),
            line(3, ""),
            line(1, &format!(r#", "name": "{long}""#)),
            line(1, r#", "labels": [{"text": "a", "tone": "red"}]"#),
            line(1, &format!(r#", "labels": [{six}]"#)),
            line(2, r#", "labels": [{"text": "merged"}]"#),
            line(1, r#", "labels": [{"text": "cut sho"#).replace("}\n", ""),
        ];
        let (said, unused) = read_of(&printed.concat());
        assert_eq!(said.iter().map(|(n, _)| *n).collect::<Vec<_>>(), [2]);
        assert_eq!(unused, [1, 2, 3, 4, 5, 7]);
    }

    #[test]
    fn says_why_each_line_that_cant_be_used_cant_be_and_counts_them_where_all_can() {
        let printed = [
            line(1, r#", "labels": [{"text": "ready"}]"#),
            line(1, r#", "labels": [{"text": "a", "tone": "red"}]"#),
            "\n".to_owned(),
            "CI failing\n".to_owned(),
            "{\"name\": \"431\"}\n".to_owned(),
            "{\"id\": \"link_1\u{202e}\"}\n".to_owned(),
            line(1, r#", "name": """#),
        ];
        assert_eq!(
            checked(&printed.concat()),
            (
                "line 2: \"tone\" is \"red\"; use neutral, accent, positive, caution, attention or \
                 danger.\n\
                 line 4: it isn't JSON: expected value at column 1.\n\
                 line 5: missing field `id` at column 15.\n\
                 line 6: not a link id: link_1? at column 19.\n\
                 line 7: name is 1 to 40 characters once trimmed, with no control characters, line \
                 breaks or invisible characters.\n"
                    .to_owned(),
                false
            )
        );
        assert_eq!(
            checked(&line(3, "").repeat(2)),
            ("lines that can be used: 2\n".to_owned(), true)
        );
    }
}
