//! Prints this version's holder fixtures, as `{ "<version>/<file>": "<text>" }`, for
//! `cargo xtask schema` to write into `packages/protocol/fixtures/holder/`: frames and spawn specs
//! as a peer could send them, each with what this crate makes of it, the negotiations, and every
//! limit and code a peer must share. Another speaker that agrees with every fixture agrees with
//! this crate. Each input is written here byte for byte, with the class of outcome it is meant to
//! have, and the example fails when the crate gives it another. Only this version's files are
//! printed: an older version's are what its peers really sent, and xtask holds them to their pins.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::process::ExitCode;

use bazhen_holder_proto::body::{
    DEFAULT_HISTORY_LINES, ErrorCode, MAX_COLS, MAX_HISTORY_LINES, MAX_ROWS, MAX_SAFE_INTEGER,
    RESERVED_ENV_NAMES, RESERVED_TAG_NAMES, SpawnSpec, TAG_NAME_MAX_BYTES, TAG_VALUE_MAX_BYTES,
    Theme, VERSION_MAX_BYTES,
};
use bazhen_holder_proto::{
    MAX_REPLY_BYTES, MAX_REQUEST_BYTES, Malformed, PROTOCOL_VERSION, Reply, Request,
    SpawnSpecError, decode_spawn_spec, negotiate, reply_code as rep, reply_decoder,
    request_code as req, request_decoder, request_name,
};
use serde::{Serialize, Serializer};
use serde_json::value::RawValue;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
enum Direction {
    Request,
    Reply,
}

/// The class of outcome a frame's bytes are meant to have.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Intent {
    Valid,
    Unknown,
    Malformed,
}

use Intent::{Malformed as Refused, Unknown, Valid};

/// Fields to set in a body, or with `None` to leave out, as a JavaScript spread sets them.
type Edits = &'static [(&'static str, Option<&'static str>)];

/// How a fixture's bytes are made.
#[derive(Debug, Clone, Copy)]
enum Wire {
    /// A frame with an id: its type, its id and its body's text, which may be anything.
    Id(u8, u32, &'static str),
    /// A frame with no id: its type and its body's text.
    Event(u8, &'static str),
    /// A type and the payload after it, raw.
    Raw(u8, &'static [u8]),
    /// A header that claims a length, with nothing after it.
    Header(usize, u8),
    /// A respawn of `process_spec` edited, with its id.
    Respawn(u32, Edits),
    /// A hello reply of `hello_reply` edited, with its id.
    Hello(u32, Edits),
    /// A paste: its id, generation, text and brackets.
    Paste(u32, u64, &'static str, bool),
    /// A screen reply: its id, text and history.
    Screen(u32, &'static str, u64),
    /// Bytes made from the crate's limits.
    Made(fn() -> Vec<u8>),
}

/// Fixtures by name, each with its class and its bytes.
type Fixtures = Vec<(String, Intent, Vec<u8>)>;

#[derive(Debug, Clone, Copy)]
enum Entry {
    One(&'static str, Intent, Wire),
    /// A fixture for each of a list the crate keeps.
    Each(fn() -> Fixtures),
}

use Entry::{Each, One};
use Wire::{Event, Header, Hello, Id, Made, Paste, Raw, Respawn, Screen};

const REQUESTS: &[Entry] = &[
    One("hello", Valid, Id(req::HELLO, 0, r#"{"protocol":["1.0"]}"#)),
    One(
        "hello as writer, two majors",
        Valid,
        Id(req::HELLO, 1, r#"{"protocol":["1.0","2.3"],"writer":true}"#),
    ),
    One(
        "hello, sixteen versions at the byte limit",
        Valid,
        Made(sixteen_versions),
    ),
    One(
        "snapshot, the largest id",
        Valid,
        Id(req::SNAPSHOT, u32::MAX, ""),
    ),
    One("stats", Valid, Id(req::STATS, 3, "")),
    One("foreground", Valid, Id(req::FOREGROUND, 4, "")),
    One("close", Valid, Id(req::CLOSE, 5, "")),
    One("subscribe from now", Valid, Id(req::SUBSCRIBE, 6, "{}")),
    One(
        "subscribe from the largest safe offset",
        Valid,
        Made(subscribe_from_the_largest_offset),
    ),
    One(
        "input of any bytes",
        Valid,
        Raw(req::INPUT, &[0, 0, 0, 8, 3, 0, 0xff, 0x1b]),
    ),
    One("input of nothing", Valid, Id(req::INPUT, 9, "")),
    One("resize at the bound", Valid, Made(resize_at_the_bound)),
    One(
        "resize to zero",
        Valid,
        Id(req::RESIZE, 11, r#"{"cols":0,"rows":0}"#),
    ),
    One(
        "signal SIGINT",
        Valid,
        Id(req::SIGNAL, 12, r#"{"signal":"SIGINT"}"#),
    ),
    One(
        "signal SIGTERM",
        Valid,
        Id(req::SIGNAL, 13, r#"{"signal":"SIGTERM"}"#),
    ),
    One(
        "signal SIGHUP",
        Valid,
        Id(req::SIGNAL, 14, r#"{"signal":"SIGHUP"}"#),
    ),
    One(
        "signal SIGKILL",
        Valid,
        Id(req::SIGNAL, 15, r#"{"signal":"SIGKILL"}"#),
    ),
    One(
        "signal for a generation",
        Valid,
        Id(req::SIGNAL, 89, r#"{"signal":"SIGKILL","generation":3}"#),
    ),
    One(
        "respawn",
        Valid,
        Respawn(16, &[("theme", Some(r#""light""#))]),
    ),
    One("respawn with no theme", Valid, Respawn(17, &[])),
    One(
        "set-tags at the byte limits",
        Valid,
        Made(set_tags_at_the_byte_limits),
    ),
    One(
        "set-tags to none",
        Valid,
        Id(req::SET_TAGS, 19, r#"{"tags":{}}"#),
    ),
    One(
        "set-theme dark",
        Valid,
        Id(req::SET_THEME, 20, r#"{"theme":"dark"}"#),
    ),
    One(
        "set-theme none",
        Valid,
        Id(req::SET_THEME, 21, r#"{"theme":null}"#),
    ),
    One(
        "set-theme with its palette",
        Valid,
        Id(req::SET_THEME, 91, SET_THEME_WITH_PALETTE),
    ),
    One(
        "respawn with its palette",
        Valid,
        Respawn(
            92,
            &[("theme", Some(r#""dark""#)), ("palette", Some(PALETTE))],
        ),
    ),
    One(
        "paste, marked, beyond ASCII",
        Valid,
        Paste(74, 3, "echo 你好 'a  b' Å", true),
    ),
    One(
        "paste, unmarked unless asked, printable ASCII",
        Valid,
        Paste(75, 0, r##" !"#$%&'()*+,-./09:;<=>?@AZ[\]^_`az{|}~"##, false),
    ),
    One("paste of nothing", Valid, Paste(76, 0, "", false)),
    One(
        "screen alone",
        Valid,
        Id(req::SCREEN, 85, r#"{"history":0}"#),
    ),
    One(
        "screen with the largest safe history",
        Valid,
        Made(screen_with_the_largest_history),
    ),
    One(
        "unknown request with a reply of its own",
        Unknown,
        Id(0x05, 22, "{}"),
    ),
    One("unknown request without one", Unknown, Id(0x7f, 23, "")),
    One(
        "hello with fields from a later minor",
        Valid,
        Id(
            req::HELLO,
            24,
            r#"{"protocol":["1.0"],"later":{"x":1},"writer":false}"#,
        ),
    ),
    One(
        "subscribe with a nested field from a later minor",
        Valid,
        Id(
            req::SUBSCRIBE,
            25,
            r#"{"from":{"generation":0,"offset":5,"later":true}}"#,
        ),
    ),
    One(
        "snapshot with arguments from a later minor",
        Valid,
        Id(req::SNAPSHOT, 26, "xy"),
    ),
    One(
        "hello sharing no major, the rest unread",
        Valid,
        Id(
            req::HELLO,
            27,
            r#"{"protocol":["2.0"],"writer":"in a schema this build lacks"}"#,
        ),
    ),
    One(
        "hello whose only 1.x minor is past 2^53, so shares no major",
        Valid,
        Id(
            req::HELLO,
            28,
            r#"{"protocol":["1.9007199254740992"],"writer":"unread"}"#,
        ),
    ),
    One(
        "hello listing a version this build can't parse",
        Valid,
        Id(req::HELLO, 29, r#"{"protocol":["x","1.0"],"writer":true}"#),
    ),
    One("a frame of length 0", Refused, Header(0, req::HELLO)),
    One(
        "a frame over the cap",
        Refused,
        Header(MAX_REQUEST_BYTES + 1, req::INPUT),
    ),
    One("type 0x00", Refused, Id(0x00, 30, "{}")),
    One("type 0x80, a reply's range", Refused, Id(0x80, 31, "{}")),
    One("type 0xc0, an event's", Refused, Id(0xc0, 32, "{}")),
    One(
        "a request with no id",
        Refused,
        Raw(req::SNAPSHOT, &[0, 0, 1]),
    ),
    One(
        "hello not UTF-8",
        Refused,
        Raw(req::HELLO, &[0, 0, 0, 33, 0xff]),
    ),
    One("hello not JSON", Refused, Id(req::HELLO, 34, "{protocol")),
    One("hello with no protocol", Refused, Id(req::HELLO, 35, "{}")),
    One(
        "hello with no versions",
        Refused,
        Id(req::HELLO, 36, r#"{"protocol":[]}"#),
    ),
    One(
        "hello with seventeen versions",
        Refused,
        Made(seventeen_versions),
    ),
    One(
        "hello with a version over the byte limit",
        Refused,
        Made(a_version_over_the_byte_limit),
    ),
    One(
        "hello writer null, as optional is never null",
        Refused,
        Id(req::HELLO, 39, r#"{"protocol":["1.0"],"writer":null}"#),
    ),
    One(
        "hello writer not a boolean",
        Refused,
        Id(req::HELLO, 40, r#"{"protocol":["1.0"],"writer":1}"#),
    ),
    One(
        "subscribe from past 2^53 - 1",
        Refused,
        Id(
            req::SUBSCRIBE,
            41,
            r#"{"from":{"generation":0,"offset":9007199254740992}}"#,
        ),
    ),
    One(
        "subscribe from a negative offset",
        Refused,
        Id(
            req::SUBSCRIBE,
            42,
            r#"{"from":{"generation":0,"offset":-1}}"#,
        ),
    ),
    One(
        "subscribe from a fractional offset",
        Refused,
        Id(
            req::SUBSCRIBE,
            43,
            r#"{"from":{"generation":0,"offset":1.5}}"#,
        ),
    ),
    One(
        "subscribe from null",
        Refused,
        Id(req::SUBSCRIBE, 44, r#"{"from":null}"#),
    ),
    One(
        "subscribe from no generation",
        Refused,
        Id(req::SUBSCRIBE, 45, r#"{"from":{"offset":0}}"#),
    ),
    One(
        "resize past the bound",
        Refused,
        Made(resize_past_the_bound),
    ),
    One(
        "resize negative",
        Refused,
        Id(req::RESIZE, 47, r#"{"cols":1,"rows":-1}"#),
    ),
    One(
        "resize with no cols",
        Refused,
        Id(req::RESIZE, 48, r#"{"rows":1}"#),
    ),
    One(
        "resize body an array",
        Refused,
        Id(req::RESIZE, 49, "[80,24]"),
    ),
    One(
        "signal not in holder/1",
        Refused,
        Id(req::SIGNAL, 50, r#"{"signal":"SIGUSR1"}"#),
    ),
    One(
        "signal generation null, as optional is never null",
        Refused,
        Id(req::SIGNAL, 90, r#"{"signal":"SIGKILL","generation":null}"#),
    ),
    One(
        "signal generation negative",
        Refused,
        Id(req::SIGNAL, 91, r#"{"signal":"SIGKILL","generation":-1}"#),
    ),
    One(
        "respawn with no argv",
        Refused,
        Respawn(51, &[("argv", Some("[]"))]),
    ),
    One(
        "respawn with an empty cwd",
        Refused,
        Respawn(52, &[("cwd", Some(r#""""#))]),
    ),
    One(
        "respawn with an env value not a string",
        Refused,
        Respawn(53, &[("env", Some(r#"{"A":1}"#))]),
    ),
    One(
        "respawn with an environment variable named __proto__",
        Refused,
        Id(
            req::RESPAWN,
            69,
            r#"{"argv":["sh"],"cwd":"/","env":{"__proto__":"x"},"generation":0}"#,
        ),
    ),
    One(
        "respawn with an environment variable named constructor",
        Valid,
        Id(
            req::RESPAWN,
            70,
            r#"{"argv":["sh"],"cwd":"/","env":{"constructor":"x"},"generation":0}"#,
        ),
    ),
    One(
        "respawn with a negative generation",
        Refused,
        Respawn(54, &[("generation", Some("-1"))]),
    ),
    One(
        "respawn theme null, as optional is never null",
        Refused,
        Respawn(55, &[("theme", Some("null"))]),
    ),
    One(
        "respawn with a lone surrogate in argv",
        Refused,
        Respawn(56, &[("argv", Some(r#"["a\ud800"]"#))]),
    ),
    One(
        "set-tags with an empty name",
        Refused,
        Id(req::SET_TAGS, 57, r#"{"tags":{"":"x"}}"#),
    ),
    One(
        "set-tags with a name over the byte limit",
        Refused,
        Made(a_tag_name_over_the_byte_limit),
    ),
    One(
        "set-tags with a value over the byte limit",
        Refused,
        Made(a_tag_value_over_the_byte_limit),
    ),
    Each(reserved_tag_names),
    One(
        "set-tags with a value not a string",
        Refused,
        Id(req::SET_TAGS, 63, r#"{"tags":{"a":1}}"#),
    ),
    One(
        "set-tags with a lone surrogate",
        Refused,
        Id(req::SET_TAGS, 64, r#"{"tags":{"a":"\udc00"}}"#),
    ),
    One(
        "hello with a lone surrogate in a field from a later minor",
        Refused,
        Id(req::HELLO, 66, r#"{"protocol":["1.0"],"later":"\ud800"}"#),
    ),
    One(
        "hello with a lone surrogate in a key from a later minor",
        Refused,
        Id(
            req::HELLO,
            67,
            r#"{"protocol":["1.0"],"later":{"\udbff":1}}"#,
        ),
    ),
    One(
        "hello sharing no major, a lone surrogate in what goes unread",
        Refused,
        Id(
            req::HELLO,
            68,
            r#"{"protocol":["2.0"],"writer":["\ud800"]}"#,
        ),
    ),
    One(
        "signal as a one-key object, which zod refuses and serde would read",
        Refused,
        Id(req::SIGNAL, 71, r#"{"signal":{"SIGINT":null}}"#),
    ),
    One(
        "set-theme as a one-key object",
        Refused,
        Id(req::SET_THEME, 72, r#"{"theme":{"dark":null}}"#),
    ),
    One(
        "respawn with its theme as a one-key object",
        Refused,
        Respawn(73, &[("theme", Some(r#"{"light":null}"#))]),
    ),
    One(
        "set-theme with a palette of one colour",
        Refused,
        Id(
            req::SET_THEME,
            93,
            r#"{"theme":"dark","palette":{"text":[1,2,3],"background":[4,5,6],"ansi":[[7,8,9]]}}"#,
        ),
    ),
    One(
        "set-theme with a palette past a byte",
        Refused,
        Id(
            req::SET_THEME,
            94,
            r#"{"theme":"dark","palette":{"text":[256,2,3],"background":[4,5,6],"ansi":[]}}"#,
        ),
    ),
    One(
        "set-theme with its palette null, as optional is never null",
        Refused,
        Id(req::SET_THEME, 95, r#"{"theme":"dark","palette":null}"#),
    ),
    One(
        "set-theme with no theme, as nullable is never missing",
        Refused,
        Id(req::SET_THEME, 65, "{}"),
    ),
    One("paste of Enter", Refused, Paste(77, 0, "make\r", true)),
    One(
        "paste of an ESC",
        Refused,
        Paste(78, 0, "a\u{1b}[201~b", true),
    ),
    One("paste of DEL", Refused, Paste(79, 0, "a\u{7f}", true)),
    One(
        "paste of a C1 control",
        Refused,
        Paste(80, 0, "\u{9b}2J", true),
    ),
    One(
        "paste unmarked beyond ASCII",
        Refused,
        Paste(81, 0, "echo Å", false),
    ),
    One(
        "paste without brackets",
        Refused,
        Id(req::PASTE, 82, r#"{"generation":0,"text":"make"}"#),
    ),
    One(
        "paste with brackets null, as a boolean is never null",
        Refused,
        Id(
            req::PASTE,
            83,
            r#"{"generation":0,"text":"make","brackets":null}"#,
        ),
    ),
    One(
        "paste with fields from a later minor",
        Valid,
        Id(
            req::PASTE,
            84,
            r#"{"generation":0,"text":"make","brackets":true,"later":1}"#,
        ),
    ),
    One("screen without history", Refused, Id(req::SCREEN, 87, "{}")),
    One(
        "screen with negative history",
        Refused,
        Id(req::SCREEN, 88, r#"{"history":-1}"#),
    ),
];

const REPLIES: &[Entry] = &[
    One("hello", Valid, Hello(0, &[])),
    One(
        "hello of an exited child",
        Valid,
        Hello(
            1,
            &[
                ("exit", Some(r#"{"type":"exited","code":-1}"#)),
                ("writer", Some("true")),
            ],
        ),
    ),
    One(
        "hello of a holder whose engine has failed",
        Valid,
        Hello(1, &[("engine", Some("false"))]),
    ),
    One(
        "hello of a terminal no writer has sized",
        Valid,
        Hello(1, &[("sized", Some("false"))]),
    ),
    One(
        "hello of a terminal a writer has sized",
        Valid,
        Hello(1, &[("sized", Some("true"))]),
    ),
    One(
        "snapshot at the largest offset",
        Valid,
        Made(snapshot_at_the_largest_offset),
    ),
    One(
        "data",
        Valid,
        Raw(rep::DATA, &[0, 0, 0, 0, 0, 0, 0, 7, 0, 0xff, 0x0a]),
    ),
    One("data of nothing", Valid, Raw(rep::DATA, &[0; 8])),
    One("gap", Valid, Made(gap_to_the_largest_offset)),
    One(
        "resized",
        Valid,
        Event(rep::RESIZED, r#"{"offset":9,"cols":120,"rows":40}"#),
    ),
    One(
        "title",
        Valid,
        Event(rep::TITLE, r#"{"offset":10,"text":"日本語 \u0007"}"#),
    ),
    One(
        "alternate",
        Valid,
        Event(rep::ALTERNATE, r#"{"offset":11,"on":false}"#),
    ),
    One(
        "exited with a code",
        Valid,
        Event(
            rep::EXITED,
            r#"{"generation":0,"status":{"type":"exited","code":0}}"#,
        ),
    ),
    One(
        "exited by a signal",
        Valid,
        Event(
            rep::EXITED,
            r#"{"generation":1,"status":{"type":"signalled","signal":"SIGSEGV"}}"#,
        ),
    ),
    One(
        "exited in a way not known",
        Valid,
        Event(
            rep::EXITED,
            r#"{"generation":2,"status":{"type":"unknown"}}"#,
        ),
    ),
    One(
        "respawned",
        Valid,
        Event(
            rep::RESPAWNED,
            r#"{"generation":3,"childPid":50,"childStart":1763000002}"#,
        ),
    ),
    One(
        "respawned with the rows it scrolled into history",
        Valid,
        Event(
            rep::RESPAWNED,
            r#"{"generation":3,"childPid":50,"childStart":1763000002,"scrolled":40}"#,
        ),
    ),
    One(
        "respawned scrolling the most rows",
        Valid,
        Event(
            rep::RESPAWNED,
            r#"{"generation":3,"childPid":50,"childStart":1763000002,"scrolled":1000}"#,
        ),
    ),
    One(
        "respawned with a field from a later minor",
        Valid,
        Event(
            rep::RESPAWNED,
            r#"{"generation":3,"childPid":50,"childStart":1763000002,"later":{"x":1}}"#,
        ),
    ),
    One(
        "respawned scrolling null, as optional is never null",
        Refused,
        Event(
            rep::RESPAWNED,
            r#"{"generation":3,"childPid":50,"childStart":1763000002,"scrolled":null}"#,
        ),
    ),
    One(
        "respawned scrolling past the most rows",
        Refused,
        Event(
            rep::RESPAWNED,
            r#"{"generation":3,"childPid":50,"childStart":1763000002,"scrolled":1001}"#,
        ),
    ),
    One(
        "stats",
        Valid,
        Id(
            rep::STATS,
            3,
            r#"{"engineBytes":1,"rss":2,"ringBytes":3,"historyLines":4}"#,
        ),
    ),
    One(
        "stats with engine resets",
        Valid,
        Id(
            rep::STATS,
            3,
            r#"{"engineBytes":1,"rss":2,"ringBytes":3,"historyLines":4,"engineResets":3}"#,
        ),
    ),
    One(
        "stats with no rss",
        Valid,
        Id(
            rep::STATS,
            4,
            r#"{"engineBytes":0,"rss":null,"ringBytes":0,"historyLines":0}"#,
        ),
    ),
    One(
        "foreground",
        Valid,
        Id(
            rep::FOREGROUND,
            5,
            r#"{"childPid":42,"childStart":1,"pgid":43,"pgidStart":2}"#,
        ),
    ),
    One(
        "screen, wide and marked chars after a row of history",
        Valid,
        Screen(34, "$ ls\n你好 e\u{301}\n\n$\n", 1),
    ),
    One("screen of nothing", Valid, Screen(35, "", 0)),
    One("ok", Valid, Id(rep::OK, 6, r#"{"request":"resize"}"#)),
    Each(error_codes),
    One(
        "error no-shared-version with the holder's versions",
        Valid,
        Id(
            rep::ERROR,
            u32::MAX,
            r#"{"request":"hello","code":"no-shared-version","message":"","protocol":["2.0"]}"#,
        ),
    ),
    One(
        "error of a code from a later minor",
        Valid,
        Id(
            rep::ERROR,
            20,
            r#"{"request":"input","code":"later","message":"m"}"#,
        ),
    ),
    One("unknown reply to a request", Unknown, Id(0x85, 21, "{}")),
    One("unknown event", Unknown, Event(0xc7, "{}")),
    One("unknown event with no payload", Unknown, Raw(0xef, &[])),
    One("unknown answer to any request", Unknown, Id(0xf2, 22, "")),
    One(
        "hello with a field from a later minor",
        Valid,
        Hello(23, &[("later", Some("[1]"))]),
    ),
    One("a frame of length 0", Refused, Header(0, rep::DATA)),
    One(
        "a frame over the cap",
        Refused,
        Header(MAX_REPLY_BYTES + 1, rep::DATA),
    ),
    One("type 0x00", Refused, Event(0x00, "{}")),
    One("type 0x80, below the replies", Refused, Id(0x80, 24, "{}")),
    One("unknown reply with no id", Refused, Raw(0x85, &[0, 1])),
    One("unknown answer to any with no id", Refused, Raw(0xf2, &[])),
    One("ok with no id", Refused, Raw(rep::OK, &[0])),
    One(
        "data too short for its offset",
        Refused,
        Raw(rep::DATA, &[0; 7]),
    ),
    One(
        "data past 2^53 - 1",
        Refused,
        Made(data_past_the_largest_offset),
    ),
    One(
        "snapshot too short for its dropped lines",
        Refused,
        Raw(
            rep::SNAPSHOT,
            &[0, 0, 0, 25, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        ),
    ),
    One(
        "hello agreeing on a major this build doesn't speak",
        Refused,
        Hello(26, &[("version", Some(r#""2.0""#))]),
    ),
    One(
        "hello agreeing on no version",
        Refused,
        Hello(27, &[("version", Some(r#""1""#))]),
    ),
    One(
        "hello with no child pid",
        Refused,
        Hello(28, &[("childPid", None)]),
    ),
    One(
        "hello with pid 0",
        Refused,
        Hello(29, &[("holderPid", Some("0"))]),
    ),
    One(
        "hello with no exit, as nullable is never missing",
        Refused,
        Hello(30, &[("exit", None)]),
    ),
    One(
        "hello with engine null, as optional is never null",
        Refused,
        Hello(30, &[("engine", Some("null"))]),
    ),
    One(
        "hello with sized null, as optional is never null",
        Refused,
        Hello(30, &[("sized", Some("null"))]),
    ),
    One(
        "hello with a terminal id that isn't a file name",
        Refused,
        Hello(31, &[("terminalId", Some(r#""../x""#))]),
    ),
    One(
        "stats missing rss, as nullable is never missing",
        Refused,
        Id(
            rep::STATS,
            32,
            r#"{"engineBytes":0,"ringBytes":0,"historyLines":0}"#,
        ),
    ),
    One(
        "exited of a status not in holder/1",
        Refused,
        Event(
            rep::EXITED,
            r#"{"generation":0,"status":{"type":"crashed"}}"#,
        ),
    ),
    One(
        "gap from a negative offset",
        Refused,
        Event(rep::GAP, r#"{"from":-1,"to":0}"#),
    ),
    One(
        "error with a code not a string",
        Refused,
        Id(
            rep::ERROR,
            33,
            r#"{"request":"input","code":1,"message":"m"}"#,
        ),
    ),
    One(
        "an unknown event, its payload unread though it has a lone surrogate",
        Unknown,
        Event(0xc7, r#"["\udc00"]"#),
    ),
    One(
        "exited with a lone surrogate in a field from a later minor",
        Refused,
        Event(
            rep::EXITED,
            r#"{"generation":0,"status":{"type":"unknown","later":"\ud800"}}"#,
        ),
    ),
    One(
        "title with a lone surrogate",
        Refused,
        Event(rep::TITLE, r#"{"offset":0,"text":"\ud800"}"#),
    ),
    One(
        "screen with an ESC",
        Refused,
        Screen(36, "a\u{1b}[2Jb\n", 0),
    ),
    One(
        "screen with a C1 control",
        Refused,
        Screen(37, "\u{9b}2J\n", 0),
    ),
    One(
        "screen with a carriage return",
        Refused,
        Screen(38, "a\r\n", 0),
    ),
    One("screen with a tab", Refused, Screen(39, "a\tb\n", 0)),
    One(
        "screen without history",
        Refused,
        Id(rep::SCREEN, 40, r#"{"text":""}"#),
    ),
];

/// A frame whose header claims `length`, whatever follows. A length past a header's `u32` claims
/// `u32::MAX`, which no decoder takes either.
fn header(length: usize, code: u8, payload: &[u8]) -> Vec<u8> {
    let length = u32::try_from(length).unwrap_or(u32::MAX);
    [length.to_be_bytes().as_slice(), &[code], payload].concat()
}

/// A frame as a peer could send it, valid or not: the header for `payload`, then `payload`.
fn raw(code: u8, payload: &[u8]) -> Vec<u8> {
    header(payload.len() + 1, code, payload)
}

/// A frame with an id, `body` its JSON text, which may be anything.
fn with_id(code: u8, id: u32, body: &str) -> Vec<u8> {
    raw(
        code,
        &[id.to_be_bytes().as_slice(), body.as_bytes()].concat(),
    )
}

/// `text` as a JSON string, escaped as `JSON.stringify` escapes it.
fn q(text: &str) -> String {
    serde_json::Value::from(text).to_string()
}

/// A JSON object's text from its fields, in order, each value already JSON text.
fn object(fields: &[(&str, String)]) -> String {
    let fields: Vec<String> = fields
        .iter()
        .map(|(key, value)| format!("{}:{value}", q(key)))
        .collect();
    format!("{{{}}}", fields.join(","))
}

/// `fields` with each edit made: a field set where it is, or added last, or left out.
fn edited(mut fields: Vec<(&'static str, String)>, edits: Edits) -> String {
    for &(key, value) in edits {
        match (fields.iter_mut().find(|(k, _)| *k == key), value) {
            (Some(field), Some(value)) => value.clone_into(&mut field.1),
            (None, Some(value)) => fields.push((key, value.to_owned())),
            (_, None) => fields.retain(|(k, _)| *k != key),
        }
    }
    object(&fields)
}

fn owned(pairs: &[(&'static str, &str)]) -> Vec<(&'static str, String)> {
    pairs.iter().map(|&(k, v)| (k, v.to_owned())).collect()
}

const TERMINAL: &str = "term_0190a1b2c3d47abc8def0123456789ab";

/// A process spec. `env`'s integer-like key is first, where JavaScript writes it.
fn process_spec() -> Vec<(&'static str, String)> {
    owned(&[
        ("argv", r#"["claude","--resume","日本語"]"#),
        ("cwd", r#""/home/u/src""#),
        (
            "env",
            r#"{"1":"integer-like keys sort first in JavaScript","TERM":"xterm-256color"}"#,
        ),
        ("generation", "4"),
    ])
}

fn hello_reply() -> Vec<(&'static str, String)> {
    let mut reply = owned(&[("version", r#""1.0""#), ("protocol", r#"["1.0"]"#)]);
    reply.push(("terminalId", q(TERMINAL)));
    reply.extend(owned(&[
        ("tags", r#"{"0":"zero","kind":"agent"}"#),
        ("generation", "2"),
        ("holderPid", "41"),
        ("holderStart", "1763000000"),
        ("childPid", "42"),
        ("childStart", "1763000001"),
        ("exit", "null"),
        ("size", r#"{"cols":80,"rows":24}"#),
        ("offset", "1234"),
        ("title", r#""✳ claude""#),
        ("alternate", "true"),
        ("historyLines", "10000"),
        ("writer", "false"),
    ]));
    reply
}

/// A version at the byte limit.
fn long_version() -> String {
    format!("1.{}", "0".repeat(VERSION_MAX_BYTES - 2))
}

/// At the byte limit in two-byte characters, so a peer counting characters reads half the bytes.
fn tag_name() -> String {
    "é".repeat(TAG_NAME_MAX_BYTES / 2)
}

fn tag_value() -> String {
    "é".repeat(TAG_VALUE_MAX_BYTES / 2)
}

fn hello_of(id: u32, versions: &[String]) -> Vec<u8> {
    with_id(
        req::HELLO,
        id,
        &format!(r#"{{"protocol":[{}]}}"#, versions.join(",")),
    )
}

fn sixteen_versions() -> Vec<u8> {
    let mut versions = vec![q("1.0")];
    versions.extend((1..16).map(|_| q(&long_version())));
    hello_of(2, &versions)
}

fn seventeen_versions() -> Vec<u8> {
    hello_of(37, &vec![q("1.0"); 17])
}

fn a_version_over_the_byte_limit() -> Vec<u8> {
    hello_of(38, &[q(&format!("{}0", long_version()))])
}

fn subscribe_from_the_largest_offset() -> Vec<u8> {
    let body = format!(r#"{{"from":{{"generation":1,"offset":{MAX_SAFE_INTEGER}}}}}"#);
    with_id(req::SUBSCRIBE, 7, &body)
}

fn resize_at_the_bound() -> Vec<u8> {
    let body = format!(r#"{{"cols":{MAX_COLS},"rows":{MAX_ROWS}}}"#);
    with_id(req::RESIZE, 10, &body)
}

fn resize_past_the_bound() -> Vec<u8> {
    let body = format!(r#"{{"cols":{},"rows":1}}"#, MAX_COLS + 1);
    with_id(req::RESIZE, 46, &body)
}

fn screen_with_the_largest_history() -> Vec<u8> {
    with_id(
        req::SCREEN,
        86,
        &format!(r#"{{"history":{MAX_SAFE_INTEGER}}}"#),
    )
}

fn set_tags_at_the_byte_limits() -> Vec<u8> {
    let tags = format!(
        r#"{{"tags":{{"7":"x",{}:{},"b":""}}}}"#,
        q(&tag_name()),
        q(&tag_value())
    );
    with_id(req::SET_TAGS, 18, &tags)
}

fn a_tag_name_over_the_byte_limit() -> Vec<u8> {
    let tags = format!(r#"{{"tags":{{{}:""}}}}"#, q(&format!("{}a", tag_name())));
    with_id(req::SET_TAGS, 58, &tags)
}

fn a_tag_value_over_the_byte_limit() -> Vec<u8> {
    let tags = format!(r#"{{"tags":{{"a":{}}}}}"#, q(&format!("{}a", tag_value())));
    with_id(req::SET_TAGS, 59, &tags)
}

fn reserved_tag_names() -> Fixtures {
    RESERVED_TAG_NAMES
        .iter()
        .zip(60..)
        .map(|(name, id)| {
            let body = format!(r#"{{"tags":{{{}:"x"}}}}"#, q(name));
            (
                format!("set-tags naming {name}"),
                Refused,
                with_id(req::SET_TAGS, id, &body),
            )
        })
        .collect()
}

fn snapshot_at_the_largest_offset() -> Vec<u8> {
    let payload = [
        2_u32.to_be_bytes().as_slice(),
        &MAX_SAFE_INTEGER.to_be_bytes(),
        &u32::MAX.to_be_bytes(),
        b"\x1b[H\x1b[2Jhi",
    ]
    .concat();
    raw(rep::SNAPSHOT, &payload)
}

fn gap_to_the_largest_offset() -> Vec<u8> {
    let body = format!(r#"{{"from":0,"to":{MAX_SAFE_INTEGER}}}"#);
    raw(rep::GAP, body.as_bytes())
}

fn data_past_the_largest_offset() -> Vec<u8> {
    raw(rep::DATA, &(MAX_SAFE_INTEGER + 1).to_be_bytes())
}

fn error_codes() -> Fixtures {
    ErrorCode::ALL
        .iter()
        .zip(7..)
        .map(|(code, id)| {
            let code = code.as_str();
            let body = object(&[
                ("request", q("subscribe")),
                ("code", q(code)),
                ("message", q(&format!("refused: {code}"))),
            ]);
            (
                format!("error {code}"),
                Valid,
                with_id(rep::ERROR, id, &body),
            )
        })
        .collect()
}

fn bytes(wire: Wire) -> Vec<u8> {
    match wire {
        Id(code, id, body) => with_id(code, id, body),
        Event(code, body) => raw(code, body.as_bytes()),
        Raw(code, payload) => raw(code, payload),
        Header(length, code) => header(length, code, &[]),
        Respawn(id, edits) => with_id(req::RESPAWN, id, &edited(process_spec(), edits)),
        Hello(id, edits) => with_id(rep::HELLO, id, &edited(hello_reply(), edits)),
        Paste(id, generation, text, brackets) => {
            let body = object(&[
                ("generation", generation.to_string()),
                ("text", q(text)),
                ("brackets", brackets.to_string()),
            ]);
            with_id(req::PASTE, id, &body)
        }
        Screen(id, text, history) => {
            let body = object(&[("text", q(text)), ("history", history.to_string())]);
            with_id(rep::SCREEN, id, &body)
        }
        Made(make) => make(),
    }
}

/// A frame as a peer re-encodes it after decoding: the type byte and the binary fields before the
/// body (id, offset) exactly, in hex, then the body as JSON, as this crate's encoder wrote it, or
/// as raw bytes in hex. A JSON body is compared as a value, so key order is no part of the
/// contract.
#[derive(Debug, Serialize)]
struct Canonical {
    head: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    json: Option<Box<RawValue>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    bytes: Option<String>,
}

#[derive(Debug, Serialize)]
struct Skipped {
    code: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<u32>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
enum FrameOutcome {
    Canonical(Canonical),
    Unknown(Skipped),
    Malformed(String),
}

#[derive(Debug, Serialize)]
struct FrameFixture {
    name: String,
    direction: Direction,
    hex: String,
    outcome: FrameOutcome,
}

fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .flat_map(|b| [b >> 4, b & 0xf])
        .filter_map(|digit| char::from_digit(u32::from(digit), 16))
        .collect()
}

/// How a frame's body is written after its head.
#[derive(Debug, Clone, Copy)]
enum Body {
    Json,
    Bytes,
}

/// Where a request's body starts after its type byte, and whether it is JSON.
fn request_body(frame: &Request) -> (usize, Body) {
    match frame {
        Request::Hello { .. }
        | Request::Subscribe { .. }
        | Request::Resize { .. }
        | Request::Signal { .. }
        | Request::Respawn { .. }
        | Request::SetTags { .. }
        | Request::SetTheme { .. }
        | Request::Paste { .. }
        | Request::Screen { .. } => (4, Body::Json),
        Request::Snapshot { .. }
        | Request::Stats { .. }
        | Request::Foreground { .. }
        | Request::Close { .. }
        | Request::Input { .. }
        | Request::Unknown { .. } => (4, Body::Bytes),
    }
}

/// Where a reply's body starts after its type byte, and whether it is JSON. A snapshot's dropped
/// lines lead its bytes.
fn reply_body(frame: &Reply) -> (usize, Body) {
    match frame {
        Reply::Hello { .. }
        | Reply::Stats { .. }
        | Reply::Foreground { .. }
        | Reply::Screen { .. }
        | Reply::Ok { .. }
        | Reply::Error { .. } => (4, Body::Json),
        Reply::Snapshot { .. } => (12, Body::Bytes),
        Reply::Data { .. } => (8, Body::Bytes),
        Reply::Gap(_)
        | Reply::Resized(_)
        | Reply::Title(_)
        | Reply::Alternate(_)
        | Reply::Exited(_)
        | Reply::Respawned(_)
        | Reply::Unknown { .. } => (0, Body::Json),
    }
}

/// A frame's encoding past its length, split as `Canonical` describes.
fn canonical(encoded: &[u8], (at, body): (usize, Body)) -> Result<Canonical, String> {
    let (head, tail) = encoded
        .get(4..)
        .and_then(|rest| rest.split_at_checked(1 + at))
        .ok_or("an encoding shorter than its head")?;
    let head = hex(head);
    Ok(match body {
        Body::Json => {
            let text = String::from_utf8(tail.to_vec()).map_err(|e| e.to_string())?;
            let json = RawValue::from_string(text).map_err(|e| e.to_string())?;
            Canonical {
                head,
                json: Some(json),
                bytes: None,
            }
        }
        Body::Bytes => Canonical {
            head,
            json: None,
            bytes: Some(hex(tail)),
        },
    })
}

fn refused(malformed: &Malformed) -> (FrameOutcome, Intent) {
    let reason = malformed.reason().to_owned();
    (FrameOutcome::Malformed(reason), Refused)
}

fn skipped(code: u8, id: Option<u32>) -> (FrameOutcome, Intent) {
    (FrameOutcome::Unknown(Skipped { code, id }), Unknown)
}

/// What this crate makes of one frame's bytes, read by the decoder for `direction`, and its class.
fn frame_outcome(direction: Direction, bytes: &[u8]) -> Result<(FrameOutcome, Intent), String> {
    let valid = |canonical| (FrameOutcome::Canonical(canonical), Valid);
    let one = "isn't one whole frame";
    match direction {
        Direction::Request => {
            let mut decoder = request_decoder();
            decoder.push(bytes);
            let frame = match decoder.next_frame() {
                Err(malformed) => return Ok(refused(&malformed)),
                Ok(frame) => frame.filter(|_| matches!(decoder.next_frame(), Ok(None))),
            };
            match frame.ok_or(one)? {
                Request::Unknown { code, id } => Ok(skipped(code, Some(id.0))),
                frame => {
                    let encoded = frame.encode().map_err(|e| e.to_string())?;
                    canonical(&encoded, request_body(&frame)).map(valid)
                }
            }
        }
        Direction::Reply => {
            let mut decoder = reply_decoder();
            decoder.push(bytes);
            let frame = match decoder.next_frame() {
                Err(malformed) => return Ok(refused(&malformed)),
                Ok(frame) => frame.filter(|_| matches!(decoder.next_frame(), Ok(None))),
            };
            match frame.ok_or(one)? {
                Reply::Unknown { code, id } => Ok(skipped(code, id.map(|id| id.0))),
                frame => {
                    let encoded = frame.encode().map_err(|e| e.to_string())?;
                    canonical(&encoded, reply_body(&frame)).map(valid)
                }
            }
        }
    }
}

fn frame_fixtures() -> Result<Vec<FrameFixture>, String> {
    let tables = [(Direction::Request, REQUESTS), (Direction::Reply, REPLIES)];
    let mut names = BTreeSet::new();
    let mut fixtures = Vec::new();
    for (direction, table) in tables {
        let sources = table.iter().flat_map(|entry| match *entry {
            One(name, intent, wire) => vec![(name.to_owned(), intent, bytes(wire))],
            Each(each) => each(),
        });
        for (name, intent, bytes) in sources {
            let label = format!("{direction:?} {name:?}");
            if !names.insert((direction, name.clone())) {
                return Err(format!("two fixtures are named {label}"));
            }
            let (outcome, read) =
                frame_outcome(direction, &bytes).map_err(|e| format!("{label} {e}"))?;
            if read != intent {
                return Err(format!("{label} is {read:?}, not {intent:?}"));
            }
            fixtures.push(FrameFixture {
                name,
                direction,
                hex: hex(&bytes),
                outcome,
            });
        }
    }
    Ok(fixtures)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SpecIntent {
    Canonical,
    NoSharedVersion,
    Invalid,
}

/// How a spawn spec's JSON is made.
#[derive(Debug, Clone, Copy)]
enum Spec {
    /// `spawn_spec` edited.
    Edited(Edits),
    /// `spawn_spec` edited by what a function gives, from the crate's limits.
    Made(fn() -> Vec<(&'static str, Option<String>)>),
    /// Any text.
    Text(&'static str),
    /// `spawn_spec` in a list.
    Listed,
}

/// A palette, no two of its colours the same.
const PALETTE: &str = r#"{"text":[235,219,178],"background":[29,32,33],"ansi":[[0,0,255],[1,2,254],[2,4,253],[3,6,252],[4,8,251],[5,10,250],[6,12,249],[7,14,248],[8,16,247],[9,18,246],[10,20,245],[11,22,244],[12,24,243],[13,26,242],[14,28,241],[15,30,240]]}"#;
const SET_THEME_WITH_PALETTE: &str = r#"{"theme":"dark","palette":{"text":[235,219,178],"background":[29,32,33],"ansi":[[0,0,255],[1,2,254],[2,4,253],[3,6,252],[4,8,251],[5,10,250],[6,12,249],[7,14,248],[8,16,247],[9,18,246],[10,20,245],[11,22,244],[12,24,243],[13,26,242],[14,28,241],[15,30,240]]}}"#;

const SPAWN_SPECS: &[(&str, Spec, SpecIntent)] = &[
    ("every field", Spec::Edited(&[]), SpecIntent::Canonical),
    (
        "no theme, palette, history or containment, which defaults",
        Spec::Edited(&[
            ("theme", None),
            ("palette", None),
            ("historyLines", None),
            ("containment", None),
        ]),
        SpecIntent::Canonical,
    ),
    (
        "containment with no caps",
        Spec::Edited(&[("containment", Some("{}"))]),
        SpecIntent::Canonical,
    ),
    (
        "history at the bound, two majors",
        Spec::Made(history_at_the_bound),
        SpecIntent::Canonical,
    ),
    (
        "a field from a later minor",
        Spec::Edited(&[("later", Some("1"))]),
        SpecIntent::Canonical,
    ),
    (
        "sharing no major, the rest unread",
        Spec::Edited(&[("protocol", Some(r#"["2.0"]"#)), ("argv", Some("[]"))]),
        SpecIntent::NoSharedVersion,
    ),
    (
        "no protocol",
        Spec::Edited(&[("protocol", None)]),
        SpecIntent::Invalid,
    ),
    ("not an object", Spec::Listed, SpecIntent::Invalid),
    ("not JSON", Spec::Text("{"), SpecIntent::Invalid),
    (
        "history past the bound",
        Spec::Made(history_past_the_bound),
        SpecIntent::Invalid,
    ),
    (
        "a terminal id with a slash",
        Spec::Edited(&[("terminalId", Some(r#""a/b""#))]),
        SpecIntent::Invalid,
    ),
    (
        "a terminal id of 65 characters",
        Spec::Made(a_terminal_id_of_65),
        SpecIntent::Invalid,
    ),
    (
        "an empty socket",
        Spec::Edited(&[("socket", Some(r#""""#))]),
        SpecIntent::Invalid,
    ),
    (
        "a size past the bound",
        Spec::Made(a_size_past_the_bound),
        SpecIntent::Invalid,
    ),
    (
        "a reserved tag",
        Spec::Edited(&[("tags", Some(r#"{"prototype":""}"#))]),
        SpecIntent::Invalid,
    ),
    (
        "containment null",
        Spec::Edited(&[("containment", Some("null"))]),
        SpecIntent::Invalid,
    ),
    (
        "containment as a list",
        Spec::Edited(&[("containment", Some("[]"))]),
        SpecIntent::Invalid,
    ),
    (
        "a negative memory cap",
        Spec::Edited(&[("containment", Some(r#"{"memoryMax":-1}"#))]),
        SpecIntent::Invalid,
    ),
    (
        "a swap cap past the largest safe integer",
        Spec::Made(a_swap_cap_past_the_bound),
        SpecIntent::Invalid,
    ),
    (
        "palette as a list",
        Spec::Edited(&[("palette", Some("[]"))]),
        SpecIntent::Invalid,
    ),
    (
        "theme null",
        Spec::Edited(&[("theme", Some("null"))]),
        SpecIntent::Invalid,
    ),
    (
        "theme as a one-key object",
        Spec::Edited(&[("theme", Some(r#"{"dark":null}"#))]),
        SpecIntent::Invalid,
    ),
    (
        "a lone surrogate in env",
        Spec::Edited(&[("env", Some(r#"{"A":"\udfff"}"#))]),
        SpecIntent::Invalid,
    ),
    (
        "a lone surrogate in a field from a later minor",
        Spec::Edited(&[("later", Some(r#""\ud800""#))]),
        SpecIntent::Invalid,
    ),
    (
        "a lone surrogate in a key from a later minor",
        Spec::Edited(&[("later", Some(r#"{"\udbff":1}"#))]),
        SpecIntent::Invalid,
    ),
    (
        "sharing no major, a lone surrogate in what goes unread",
        Spec::Edited(&[
            ("protocol", Some(r#"["2.0"]"#)),
            ("later", Some(r#""\ud800""#)),
        ]),
        SpecIntent::Invalid,
    ),
];

fn spawn_spec() -> Vec<(&'static str, String)> {
    let mut spec = vec![
        ("protocol", format!("[{}]", q(PROTOCOL_VERSION))),
        ("terminalId", q(TERMINAL)),
    ];
    spec.extend(owned(&[
        ("socket", r#""/run/user/1000/bazhen/holders/t.sock""#),
        ("tags", r#"{"kind":"agent"}"#),
        ("size", r#"{"cols":80,"rows":24}"#),
    ]));
    spec.extend(process_spec());
    spec.extend(owned(&[
        ("theme", r#""dark""#),
        ("palette", PALETTE),
        ("historyLines", "5000"),
        ("containment", r#"{"memoryMax":134217728,"swapMax":0}"#),
    ]));
    spec
}

fn history_at_the_bound() -> Vec<(&'static str, Option<String>)> {
    vec![
        ("protocol", Some(r#"["0.3","1.0"]"#.to_owned())),
        ("historyLines", Some(MAX_HISTORY_LINES.to_string())),
    ]
}

fn history_past_the_bound() -> Vec<(&'static str, Option<String>)> {
    vec![("historyLines", Some((MAX_HISTORY_LINES + 1).to_string()))]
}

fn a_swap_cap_past_the_bound() -> Vec<(&'static str, Option<String>)> {
    let containment = format!(r#"{{"swapMax":{}}}"#, MAX_SAFE_INTEGER + 1);
    vec![("containment", Some(containment))]
}

fn a_terminal_id_of_65() -> Vec<(&'static str, Option<String>)> {
    vec![("terminalId", Some(q(&"a".repeat(65))))]
}

fn a_size_past_the_bound() -> Vec<(&'static str, Option<String>)> {
    let size = format!(r#"{{"cols":80,"rows":{}}}"#, MAX_ROWS + 1);
    vec![("size", Some(size))]
}

fn spec_json(spec: Spec) -> String {
    match spec {
        Spec::Edited(edits) => edited(spawn_spec(), edits),
        Spec::Made(make) => {
            let mut fields = spawn_spec();
            for (key, value) in make() {
                match (fields.iter_mut().find(|(k, _)| *k == key), value) {
                    (Some(field), Some(value)) => field.1 = value,
                    (None, Some(value)) => fields.push((key, value)),
                    (_, None) => fields.retain(|(k, _)| *k != key),
                }
            }
            object(&fields)
        }
        Spec::Text(text) => text.to_owned(),
        Spec::Listed => format!("[{}]", edited(spawn_spec(), &[])),
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
enum SpawnSpecOutcome {
    Canonical(Box<SpawnSpec>),
    NoSharedVersion(bool),
    Invalid(String),
}

#[derive(Debug, Serialize)]
struct SpawnSpecFixture {
    name: &'static str,
    json: String,
    outcome: SpawnSpecOutcome,
}

fn spawn_spec_fixtures() -> Result<Vec<SpawnSpecFixture>, String> {
    SPAWN_SPECS
        .iter()
        .map(|&(name, spec, intent)| {
            let json = spec_json(spec);
            let (outcome, read) = match decode_spawn_spec(json.as_bytes()) {
                Ok(spec) => (
                    SpawnSpecOutcome::Canonical(Box::new(spec)),
                    SpecIntent::Canonical,
                ),
                Err(SpawnSpecError::NoSharedVersion { .. }) => (
                    SpawnSpecOutcome::NoSharedVersion(true),
                    SpecIntent::NoSharedVersion,
                ),
                Err(SpawnSpecError::Invalid(why)) => (
                    SpawnSpecOutcome::Invalid(why.reason().to_owned()),
                    SpecIntent::Invalid,
                ),
            };
            if read != intent {
                return Err(format!("spawn spec {name:?} is {read:?}, not {intent:?}"));
            }
            Ok(SpawnSpecFixture {
                name,
                json,
                outcome,
            })
        })
        .collect()
}

#[derive(Debug, Serialize)]
struct NegotiationFixture {
    ours: &'static [&'static str],
    theirs: &'static [&'static str],
    agreed: Option<String>,
}

const NEGOTIATIONS: &[(&[&str], &[&str])] = &[
    (&["1.4"], &["1.2"]),
    (&["1.2"], &["1.4"]),
    (&["1.0", "2.3"], &["2.1", "3.0"]),
    (&["1.0", "1.5"], &["1.9"]),
    (&["1.0"], &["2.0"]),
    (&["1.0"], &["x", "1", "1.0.0", "-1.0", "1.0"]),
    (&["1.0"], &["01.07"]),
    (&["1.0"], &["1.9007199254740992"]),
    (&["9007199254740992.0"], &["9007199254740992.0"]),
    (&["1.10"], &["1.9"]),
];

fn negotiation_fixtures() -> Vec<NegotiationFixture> {
    NEGOTIATIONS
        .iter()
        .map(|&(ours, theirs)| NegotiationFixture {
            ours,
            theirs,
            agreed: negotiate(ours, theirs).map(|v| v.to_string()),
        })
        .collect()
}

/// Codes by name, as a JSON object in the order given.
#[derive(Debug)]
struct Codes(Vec<(String, u8)>);

impl Serialize for Codes {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_map(self.0.iter().map(|(name, code)| (name, code)))
    }
}

#[derive(Debug, Serialize)]
struct Colours {
    text: String,
    background: String,
}

/// Each theme's colours, as a JSON object in `Theme::ALL`'s order.
#[derive(Debug)]
struct ThemeColours;

impl Serialize for ThemeColours {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let hex = |[r, g, b]: [u8; 3]| format!("#{r:02x}{g:02x}{b:02x}");
        serializer.collect_map(Theme::ALL.iter().map(|theme| {
            let colours = theme.colours();
            let drawn = Colours {
                text: hex(colours.text),
                background: hex(colours.background),
            };
            (theme.as_str(), drawn)
        }))
    }
}

/// Every limit and code a peer must share, under the names a reader of `holder.ts` knows.
#[derive(Debug, Serialize)]
struct Constants {
    #[serde(rename = "HOLDER_PROTOCOL_VERSION")]
    protocol_version: &'static str,
    #[serde(rename = "HOLDER_VERSION_MAX_BYTES")]
    version_max_bytes: usize,
    #[serde(rename = "HOLDER_TAG_NAME_MAX_BYTES")]
    tag_name_max_bytes: usize,
    #[serde(rename = "HOLDER_TAG_VALUE_MAX_BYTES")]
    tag_value_max_bytes: usize,
    #[serde(rename = "HOLDER_RESERVED_TAG_NAMES")]
    reserved_tag_names: &'static [&'static str],
    #[serde(rename = "HOLDER_RESERVED_ENV_NAMES")]
    reserved_env_names: &'static [&'static str],
    #[serde(rename = "HOLDER_MAX_COLS")]
    max_cols: u64,
    #[serde(rename = "HOLDER_MAX_ROWS")]
    max_rows: u64,
    #[serde(rename = "HOLDER_MAX_HISTORY_LINES")]
    max_history_lines: u64,
    #[serde(rename = "HOLDER_DEFAULT_HISTORY_LINES")]
    default_history_lines: u64,
    #[serde(rename = "HOLDER_MAX_REQUEST_BYTES")]
    max_request_bytes: usize,
    #[serde(rename = "HOLDER_MAX_REPLY_BYTES")]
    max_reply_bytes: usize,
    #[serde(rename = "HOLDER_REQUEST_CODES")]
    request_codes: Codes,
    #[serde(rename = "HOLDER_REPLY_CODES")]
    reply_codes: Codes,
    #[serde(rename = "HOLDER_ERROR_CODES")]
    error_codes: Vec<&'static str>,
    #[serde(rename = "HOLDER_THEME_COLOURS")]
    theme_colours: ThemeColours,
}

const REQUEST_CODES: [u8; 14] = [
    req::HELLO,
    req::SNAPSHOT,
    req::STATS,
    req::FOREGROUND,
    req::SCREEN,
    req::SUBSCRIBE,
    req::INPUT,
    req::RESIZE,
    req::CLOSE,
    req::SIGNAL,
    req::RESPAWN,
    req::SET_TAGS,
    req::SET_THEME,
    req::PASTE,
];

const REPLY_CODES: [(&str, u8); 14] = [
    ("hello", rep::HELLO),
    ("snapshot", rep::SNAPSHOT),
    ("stats", rep::STATS),
    ("foreground", rep::FOREGROUND),
    ("screen", rep::SCREEN),
    ("data", rep::DATA),
    ("gap", rep::GAP),
    ("resized", rep::RESIZED),
    ("title", rep::TITLE),
    ("alternate", rep::ALTERNATE),
    ("exited", rep::EXITED),
    ("respawned", rep::RESPAWNED),
    ("ok", rep::OK),
    ("error", rep::ERROR),
];

fn constants() -> Constants {
    Constants {
        protocol_version: PROTOCOL_VERSION,
        version_max_bytes: VERSION_MAX_BYTES,
        tag_name_max_bytes: TAG_NAME_MAX_BYTES,
        tag_value_max_bytes: TAG_VALUE_MAX_BYTES,
        reserved_tag_names: &RESERVED_TAG_NAMES,
        reserved_env_names: &RESERVED_ENV_NAMES,
        max_cols: MAX_COLS,
        max_rows: MAX_ROWS,
        max_history_lines: MAX_HISTORY_LINES,
        default_history_lines: DEFAULT_HISTORY_LINES,
        max_request_bytes: MAX_REQUEST_BYTES,
        max_reply_bytes: MAX_REPLY_BYTES,
        request_codes: Codes(
            REQUEST_CODES
                .iter()
                .map(|&code| (request_name(code).into_owned(), code))
                .collect(),
        ),
        reply_codes: Codes(
            REPLY_CODES
                .iter()
                .map(|&(name, code)| (name.to_owned(), code))
                .collect(),
        ),
        error_codes: ErrorCode::ALL.iter().map(|c| c.as_str()).collect(),
        theme_colours: ThemeColours,
    }
}

/// `value` as `JSON.stringify(value, null, 2)` writes it, with a newline after: every fixture's
/// layout. `serde_json`'s pretty printer would copy a canonical body's JSON as the encoder wrote
/// it, on one line, so the compact text is laid out here, its keys kept in the order written.
fn file(value: &impl Serialize) -> Result<String, String> {
    let compact = serde_json::to_string(value).map_err(|e| e.to_string())?;
    let mut out = String::with_capacity(compact.len() * 2);
    let mut depth = 0_usize;
    let newline = |out: &mut String, depth: usize| {
        out.push('\n');
        out.push_str(&"  ".repeat(depth));
    };
    let mut chars = compact.chars().peekable();
    let (mut quoted, mut escaped) = (false, false);
    while let Some(c) = chars.next() {
        if quoted {
            out.push(c);
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                quoted = false;
            }
            continue;
        }
        match c {
            '"' => {
                quoted = true;
                out.push(c);
            }
            '{' | '[' => {
                out.push(c);
                if let Some(close) = chars.next_if(|next| matches!(next, '}' | ']')) {
                    out.push(close);
                } else {
                    depth += 1;
                    newline(&mut out, depth);
                }
            }
            '}' | ']' => {
                depth = depth.saturating_sub(1);
                newline(&mut out, depth);
                out.push(c);
            }
            ',' => {
                out.push(c);
                newline(&mut out, depth);
            }
            ':' => out.push_str(": "),
            c => out.push(c),
        }
    }
    out.push('\n');
    Ok(out)
}

fn files() -> Result<BTreeMap<String, String>, String> {
    let at = |name: &str| format!("{PROTOCOL_VERSION}/{name}");
    Ok(BTreeMap::from([
        (at("constants.json"), file(&constants())?),
        (at("frames.json"), file(&frame_fixtures()?)?),
        (at("negotiation.json"), file(&negotiation_fixtures())?),
        (at("spawn-specs.json"), file(&spawn_spec_fixtures()?)?),
    ]))
}

fn main() -> ExitCode {
    let written = files()
        .and_then(|files| serde_json::to_string(&files).map_err(|e| e.to_string()))
        .and_then(|text| {
            std::io::stdout()
                .lock()
                .write_all((text + "\n").as_bytes())
                .map_err(|e| e.to_string())
        });
    match written {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let _ = writeln!(std::io::stderr(), "emit_fixtures: {error}");
            ExitCode::FAILURE
        }
    }
}
