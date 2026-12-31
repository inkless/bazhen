//! How much a session on a computer we don't control may ask of the daemon, and how long it is
//! waited for: every limit on lent tools is here.

use std::time::Duration;

/// How many calls of one agent run at once.
pub const AT_ONCE: usize = 2;
/// How many more of its calls wait for their turn; one beyond these is refused.
pub const WAITING: usize = 4;
/// How many calls of all the sessions on one socket are taken at once.
pub const ON_A_SOCKET: usize = 16;
/// How many questions a server is asked at once, over all its sockets and every cut. Each has a thread
/// of the daemon's until it is answered or its time is over.
pub const ASKED_AT_ONCE: usize = 4;
/// Of how many sessions of a server it is remembered which agent's session began them.
pub const ABOVE: usize = 1_000;
/// The largest message the server may send; a larger one ends the socket.
pub const MESSAGE: usize = 2 << 20;

/// How long the socket may take to open, the look at its server with it.
pub const OPEN: Duration = Duration::from_secs(30);
/// How long one message may take to write.
pub const WRITE: Duration = Duration::from_secs(10);
/// How long the server may take to have words among a session's instructions, or to take them out.
pub const WORDS: Duration = Duration::from_secs(10);
/// The wait before the socket is opened again: twice as long each time, from the first to the last.
pub const AGAIN: [Duration; 2] = [Duration::from_secs(1), Duration::from_secs(10)];
/// How long the calls under way have to end when the daemon stops.
pub const LAST: Duration = Duration::from_secs(5);

/// How long after they were listed the tools can be called: opencode says nothing when they can.
pub const SETTLED: Duration = Duration::from_millis(500);
/// How long an agent's first message waits for its tools.
pub const FIRST: Duration = Duration::from_secs(10);

/// The times a server can use up.
#[derive(Debug, Clone, Copy)]
pub struct Times {
    /// How long a call waits for its turn.
    pub turn: Duration,
    /// How long a call may take in all, from when it came.
    pub call: Duration,
    /// How often the server is asked for a sign of life.
    pub ping: Duration,
    /// How long the server may say nothing at all before the socket counts as gone.
    pub silence: Duration,
    /// How long after a server didn't take the words on the tools it is asked to again.
    pub words_again: Duration,
}

pub const TIMES: Times = Times {
    turn: Duration::from_secs(10),
    call: Duration::from_secs(20),
    ping: Duration::from_secs(15),
    silence: Duration::from_secs(30),
    words_again: Duration::from_secs(10),
};
