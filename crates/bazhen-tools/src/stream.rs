//! Generated terminal streams, the same on every run: what an agent's session prints, and the
//! worst case for the engine's history store. `scripts/engine-snapshot/` holds a recording of
//! each, which the engine's snapshot test replays in the viewer.

use std::fmt::Write as _;

/// How wide `sgr_stream`'s lines are.
const SGR_COLS: usize = 160;

const WORDS: [&str; 17] = [
    "the", "holder", "keeps", "a", "ring", "of", "bytes", "by", "offset", "and", "answers",
    "queries", "itself", "while", "the", "daemon", "restarts",
];
const SPINNER: [char; 10] = ['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏'];
const TOOLS: [&str; 4] = ["Read", "Edit", "Bash", "Grep"];

/// The pseudo-random numbers the streams draw. The multiply runs in a double, which rounds once
/// the product passes 2^53, as the TypeScript generator these streams came from did, so they stay
/// the streams the recordings hold.
struct Random(u32);

impl Random {
    fn new() -> Self {
        Self(42)
    }

    /// The next number below `n`, which is never 0.
    fn below(&mut self, n: usize) -> usize {
        let product = f64::from(self.0) * 1_103_515_245.0 + 12_345.0;
        self.0 = low_31_bits(product);
        usize::try_from(self.0).unwrap_or(0) % n.max(1)
    }

    fn word(&mut self) -> &'static str {
        WORDS.get(self.below(WORDS.len())).copied().unwrap_or("")
    }

    fn sentence(&mut self, n: usize) -> String {
        (0..n).map(|_| self.word()).collect::<Vec<_>>().join(" ")
    }
}

/// The low 31 bits of `x`, a positive whole number below 2^64, as `x & 0x7fffffff` takes them in
/// JavaScript.
fn low_31_bits(x: f64) -> u32 {
    let bits = x.to_bits();
    let mantissa = (bits & ((1 << 52) - 1)) | (1 << 52);
    let exponent = i32::try_from((bits >> 52) & 0x7ff).unwrap_or(0) - 1075;
    let whole = if exponent >= 0 {
        mantissa.checked_shl(exponent.unsigned_abs()).unwrap_or(0)
    } else {
        mantissa.checked_shr(exponent.unsigned_abs()).unwrap_or(0)
    };
    u32::try_from(whole & 0x7fff_ffff).unwrap_or(0)
}

/// An agent-like stream of at least `lines` lines: tool calls in colour, spinner redraws, diffs on
/// coloured backgrounds, boxes, and a footer repainted in place.
pub fn agent_stream(lines: usize) -> String {
    let mut rand = Random::new();
    let mut out = String::new();
    let mut written = 0;
    let mut turn = 0;
    while written < lines {
        let tool = TOOLS.get(rand.below(4)).copied().unwrap_or("");
        let colour = rand.below(230) + 16;
        let file = rand.sentence(1);
        write!(
            out,
            "\x1b[38;5;{colour}m●\x1b[0m \x1b[1m{tool}\x1b[0m(src/{file}.ts)\r\n"
        )
        .ok();
        for s in 0..6 {
            let frame = SPINNER.get(s % SPINNER.len()).copied().unwrap_or(' ');
            write!(
                out,
                "\r\x1b[2K\x1b[33m{frame}\x1b[0m \x1b[2mThinking… ({s}s · esc to interrupt)\x1b[0m"
            )
            .ok();
        }
        let words = 8 + rand.below(10);
        write!(out, "\r\x1b[2K  ⎿  {}\r\n", rand.sentence(words)).ok();
        written += 2;
        if turn % 3 == 0 {
            for _ in 0..4 {
                let add = rand.below(2) == 0;
                let bg = if add {
                    "48;2;20;60;20"
                } else {
                    "48;2;70;20;20"
                };
                let sign = if add { "+" } else { "-" };
                write!(out, "     \x1b[{bg}m{sign} {}\x1b[0m\r\n", rand.sentence(6)).ok();
            }
            written += 4;
        }
        if turn % 10 == 0 {
            let title = format!("{:<58.58}", rand.sentence(5));
            let rule = "─".repeat(60);
            write!(
                out,
                "╭{rule}╮\r\n│ \x1b[1;36m{title}\x1b[0m │\r\n╰{rule}╯\r\n"
            )
            .ok();
            write!(out, "\x1b[2A\x1b[2K│ {:<58} │\x1b[2B\r\n", "updated").ok();
            written += 4;
        }
        turn += 1;
    }
    out
}

/// `lines` lines 160 columns wide, every word in its own bold, foreground and background.
pub fn sgr_stream(lines: usize) -> String {
    let mut rand = Random::new();
    let mut out = String::new();
    for _ in 0..lines {
        let mut width = 0;
        while width < SGR_COLS {
            let word: String = rand.word().chars().take(SGR_COLS - width).collect();
            let bold = if rand.below(2) == 0 { 22 } else { 1 };
            let fg = rand.below(256);
            let bg = rand.below(256);
            write!(out, "\x1b[{bold};38;5;{fg};48;5;{bg}m{word}").ok();
            width += word.len();
        }
        out.push_str("\x1b[0m\r\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use sha2::{Digest as _, Sha256};

    use super::*;

    fn sha256(text: &str) -> String {
        Sha256::digest(text.as_bytes())
            .iter()
            .fold(String::new(), |mut hex, b| {
                write!(hex, "{b:02x}").unwrap();
                hex
            })
    }

    /// What a stream prints, line by line, without its colours.
    fn printed(stream: &str) -> Vec<String> {
        let mut plain = String::new();
        let mut rest = stream;
        while let Some(at) = rest.find("\x1b[") {
            plain.push_str(rest.get(..at).unwrap());
            let after = rest.get(at + 2..).unwrap();
            let end = after.find('m').unwrap();
            plain.push(' ');
            rest = after.get(end + 1..).unwrap();
        }
        plain.push_str(rest);
        let mut lines: Vec<String> = plain.split("\r\n").map(str::to_owned).collect();
        lines.pop();
        lines
    }

    // The recordings the engine's snapshot test replays in the viewer are these streams.
    #[test]
    fn the_engine_snapshot_recordings_are_these_streams_byte_for_byte() {
        let recordings =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/engine-snapshot");
        let read = |name: &str| std::fs::read(recordings.join(name)).unwrap();
        assert_eq!(read("agent-stream.bin"), agent_stream(400).into_bytes());
        assert_eq!(read("sgr-stream.bin"), sgr_stream(300).into_bytes());
    }

    // These digests were the TypeScript generator's, which these streams replaced byte for byte;
    // they hold a change to either stream to a deliberate one.
    #[test]
    fn makes_the_same_streams_as_the_typescript_byte_for_byte() {
        let digests: Vec<(usize, String, String)> = [1, 50, 10_050]
            .into_iter()
            .map(|n| (n, sha256(&agent_stream(n)), sha256(&sgr_stream(n))))
            .collect();
        let want = |n, agent: &str, sgr: &str| (n, agent.to_owned(), sgr.to_owned());
        assert_eq!(
            digests,
            [
                want(
                    1,
                    "a46fd861fbf99d5842cbc3f2074afb796a726f0307789dd30544125f4c9cbc29",
                    "2171f62857cd885a5ab8cee20f6cc9991a40a2626d6aafa010e28202387e2e54",
                ),
                want(
                    50,
                    "99db326fa1913f10f49401bbfdf2d766ca5f6aaab2058bf5ed5431996d2d8d57",
                    "a512ab863c8fede20f352937ef48a636d359cc3362487d66e6346192785ae0ec",
                ),
                want(
                    10_050,
                    "b8a0dc6cedab8376efb0efc4552cef978fc82c1b4ce64e91d1ba2114f1c8e5e7",
                    "80da66c1361319ed7ebc91018cc465ce701bd99ecc48b1d2a1ef7f5881bc7d87",
                ),
            ]
        );
    }

    #[test]
    fn an_sgr_stream_prints_the_lines_asked_for_each_a_full_160_columns() {
        let lines: Vec<String> = printed(&sgr_stream(50))
            .into_iter()
            .map(|line| line.replace(' ', ""))
            .collect();
        assert_eq!(lines.len(), 50);
        assert!(lines.iter().all(|line| line.len() == SGR_COLS), "{lines:?}");
    }

    #[test]
    fn an_sgr_stream_changes_colour_for_every_word() {
        let line = sgr_stream(1);
        let words = printed(&line).concat().split_whitespace().count();
        assert_eq!(line.matches("\x1b[").count(), words + 1);
    }

    #[test]
    fn an_agent_stream_prints_at_least_the_lines_asked_for() {
        assert!(agent_stream(1000).matches("\r\n").count() >= 1000);
    }

    /// JavaScript's `x & 0x7fffffff` of a double past 2^53, whose low bits the rounding zeroed.
    #[test]
    fn keeps_the_low_31_bits_of_a_double_as_javascript_does() {
        let x = 2_368_475_786_000_000_000.0_f64;
        assert_eq!(x.to_bits() & 1, 0);
        assert_eq!(
            [low_31_bits(x), low_31_bits(12_345.0)],
            [1_000_662_016, 12_345]
        );
    }
}
