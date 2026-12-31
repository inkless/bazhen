//! The two ends of a line: both a computer's, over a pipe a test can cut anywhere, or one a
//! computer's and the other said by hand.

use std::convert::Infallible;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use bazhen_protocol::away::{MailGreeting, MailLine};
use bazhen_protocol::ids::{HostId, MessageId};
use bazhen_protocol::mail_events::{MailOffered, MailSeen};
use bazhen_store::MailChange;
use futures_util::{Sink, Stream};
use serde_json::Value;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use super::{Computer, Failed};
use crate::SILENT_FOR;
use crate::line::{Ended, Side, UNSENT_MAX, serve};

/// How often a test looks whether what it waits for came to hold.
const LOOKS_EVERY: Duration = Duration::from_millis(2);

/// The end that dials the computer `id`.
pub fn dialling(id: &HostId) -> Side {
    Side {
        link: Some(id.clone()),
        here_every: Some(Duration::from_secs(15)),
        silent_for: Some(SILENT_FOR),
        unsent_max: UNSENT_MAX,
    }
}

/// What the pipe does with a line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Do {
    /// It arrives.
    Pass,
    /// The pipe ends, and this line with it.
    CutBefore,
    /// The line arrives, and nothing after it.
    CutAfter,
}

/// Decides of each line, with whether the dialler said it.
type Rule = Box<dyn FnMut(bool, &MailLine) -> Do + Send>;

/// The pipe between two daemons: it holds one line each way, so an end that writes and doesn't read
/// stops the other. Every line that arrived is kept.
#[derive(Clone)]
pub struct Pipe {
    rule: Arc<Mutex<Rule>>,
    pub(crate) cut: CancellationToken,
    passed: Arc<Mutex<Vec<(bool, MailLine)>>>,
    /// Why a line one of them said can't be read, which no test means to happen.
    unread: Arc<Mutex<Option<String>>>,
}

impl std::fmt::Debug for Pipe {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pipe")
            .field("cut", &self.cut.is_cancelled())
            .field("passed", &self.passed().len())
            .finish_non_exhaustive()
    }
}

fn locked<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Pipe {
    /// One that does with each line as `rule` says.
    pub fn new(rule: impl FnMut(bool, &MailLine) -> Do + Send + 'static) -> Self {
        Self {
            rule: Arc::new(Mutex::new(Box::new(rule))),
            cut: CancellationToken::new(),
            passed: Arc::default(),
            unread: Arc::default(),
        }
    }

    /// One that is never cut.
    pub fn whole() -> Self {
        Self::new(|_, _| Do::Pass)
    }

    fn sink(&self, dialler: bool, to: mpsc::Sender<String>) -> impl Sink<String, Error = ()> {
        futures_util::sink::unfold(
            (self.clone(), to),
            move |(pipe, to), line: String| async move {
                let read = MailLine::read(line.as_bytes()).map_err(|why| {
                    *locked(&pipe.unread) = Some(format!("{why:?}"));
                })?;
                // Decided once there is room for the line, so one the rule saw pass has arrived.
                let room = to.reserve().await.map_err(drop)?;
                let does = (locked(&pipe.rule))(dialler, &read);
                if does == Do::CutBefore {
                    pipe.cut.cancel();
                }
                if pipe.cut.is_cancelled() {
                    return Err(());
                }
                room.send(line);
                locked(&pipe.passed).push((dialler, read));
                if does == Do::CutAfter {
                    pipe.cut.cancel();
                }
                Ok((pipe, to))
            },
        )
    }

    fn lines(
        &self,
        from: mpsc::Receiver<String>,
    ) -> impl Stream<Item = Result<String, Infallible>> {
        futures_util::stream::unfold((self.clone(), from), |(pipe, mut from)| async move {
            let line = tokio::select! {
                // What arrived before the cut is still read.
                biased;
                line = from.recv() => line,
                () = pipe.cut.cancelled() => None,
            }?;
            Some((Ok(line), (pipe, from)))
        })
    }

    /// Each line that arrived so far, with whether the dialler said it.
    pub fn passed(&self) -> Vec<(bool, MailLine)> {
        locked(&self.passed).clone()
    }
}

/// Both ends of a line over `pipe` that `from` dials to `to`, until each has ended: how the
/// dialler's did, and the other.
///
/// # Errors
///
/// A line one of them said that can't be read.
pub async fn try_between(
    from: &Computer,
    to: &Computer,
    pipe: &Pipe,
) -> Result<(Ended, Ended), Failed> {
    let (to_other, at_other) = mpsc::channel(1);
    let (to_dialler, at_dialler) = mpsc::channel(1);
    let (dials, dialled) = (dialling(&to.try_host_id()?), Side::dialled());
    let ended = tokio::join!(
        serve(
            &from.shared,
            &dials,
            pipe.sink(true, to_other),
            pipe.lines(at_dialler)
        ),
        serve(
            &to.shared,
            &dialled,
            pipe.sink(false, to_dialler),
            pipe.lines(at_other)
        ),
    );
    let unread = locked(&pipe.unread).take();
    unread.map_or(Ok(ended), |why| {
        Err(format!("a line can't be read: {why}").into())
    })
}

/// Waits until `holds`, for at most `most`.
///
/// # Errors
///
/// It never came to hold.
pub async fn try_eventually(most: Duration, holds: impl Fn() -> bool) -> Result<(), Failed> {
    let by = std::time::Instant::now() + most;
    while !holds() {
        if std::time::Instant::now() >= by {
            return Err("it never came to hold".into());
        }
        tokio::time::sleep(LOOKS_EVERY).await;
    }
    Ok(())
}

/// The id of the message a send was answered with.
///
/// # Errors
///
/// It was answered with anything else.
pub fn try_kept((status, answer): (u16, Value)) -> Result<MessageId, Failed> {
    let id = answer.get("messageId").and_then(Value::as_str);
    let id = id.and_then(MessageId::parse);
    match (status, id) {
        (200, Some(id)) => Ok(id),
        _ => Err(format!("the send was answered {status}: {answer}").into()),
    }
}

/// Its agent read it in a turn that isn't over.
pub fn read() -> Vec<MailChange> {
    vec![
        MailChange::Offered(MailOffered { prompt_id: None }),
        MailChange::Emitted,
        MailChange::Seen(MailSeen {
            prompt_id: "p".to_owned(),
        }),
    ]
}

/// The other end of a line to one daemon, its lines said and heard by hand.
#[derive(Debug)]
pub struct ByHand {
    pub(crate) says: mpsc::UnboundedSender<String>,
    /// What the daemon said, as it came.
    pub hears: mpsc::UnboundedReceiver<String>,
}

impl ByHand {
    /// `side` of a line at `computer`, and the other end of it.
    pub fn of(computer: &Computer, side: Side) -> (impl Future<Output = Ended> + '_, Self) {
        let (to_us, hears) = mpsc::unbounded_channel();
        let (says, from_us) = mpsc::unbounded_channel::<String>();
        let sink = futures_util::sink::unfold(
            to_us,
            |to: mpsc::UnboundedSender<String>, line| async move { to.send(line).map(|()| to) },
        );
        let lines = futures_util::stream::unfold(from_us, |mut from| async move {
            let line = from.recv().await?;
            Some((Ok::<_, Infallible>(line), from))
        });
        let serving = async move { serve(&computer.shared, &side, sink, lines).await };
        (serving, Self { says, hears })
    }

    /// Says a line that has what `what` puts in it.
    ///
    /// # Errors
    ///
    /// The daemon's end is gone.
    pub fn try_say(&self, what: impl FnOnce(&mut MailLine)) -> Result<(), Failed> {
        let mut line = MailLine::new();
        what(&mut line);
        Ok(self.says.send(serde_json::to_string(&line)?)?)
    }

    /// Greets as the computer `id`, which says it is called `called`.
    ///
    /// # Errors
    ///
    /// The daemon's end is gone.
    pub fn try_greet(&self, id: &HostId, called: Option<&str>) -> Result<(), Failed> {
        self.try_say(|line| {
            line.greeting = Some(MailGreeting {
                daemon_id: id.clone(),
                name: called.map(str::to_owned),
                host: "far.local".to_owned(),
                version: "9".to_owned(),
            });
        })
    }

    /// The next line.
    ///
    /// # Errors
    ///
    /// The daemon's end is gone, or said what can't be read.
    pub async fn try_hear(&mut self) -> Result<MailLine, Failed> {
        let line = self.hears.recv().await.ok_or("the line ended")?;
        MailLine::read(line.as_bytes()).map_err(|why| format!("{why:?}").into())
    }
}

/// How a line to `computer` from the computer `id`, which says it is called `called`, begins: with
/// the agents there, or the code it is refused with.
///
/// # Errors
///
/// It ends before either.
pub async fn try_begins(
    computer: &Computer,
    side: Side,
    id: &HostId,
    called: &str,
) -> Result<Result<(), String>, Failed> {
    let (serving, mut far) = ByHand::of(computer, side);
    let script = async move {
        far.try_greet(id, Some(called))?;
        loop {
            let line = far.try_hear().await?;
            match (line.agents, line.refused) {
                (_, Some(why)) => return Ok(Err(why.code)),
                (Some(_), None) => return Ok(Ok(())),
                (None, None) => {}
            }
        }
    };
    tokio::join!(serving, script).1
}
