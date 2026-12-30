//! `bazhen opencode`: the first process of an opencode agent's terminal, which runs a server for
//! that agent and opencode's screen on it, or that screen on a server elsewhere (bazhen-opencode).
//! The daemon starts it, as it starts `bazhen mcp`, so nothing more has to be installed.

use std::process::ExitStatus;

use bazhen_opencode::{Ask, Join, Plan, REACHED, why_not};

use crate::Exit;
use crate::args::Parsed;
use crate::out::Out;

pub(crate) const OPENCODE_USAGE: &str = "usage:
  bazhen opencode <plan>
  bazhen opencode models <program> <lock>
  bazhen opencode join <join>
  bazhen opencode look <ask>
  bazhen opencode connect <command>
opencode runs opencode for one agent, in that agent's terminal, on a server of the agent's own that
ends with it. Bazhen starts it for each opencode agent, with <plan>, a JSON object, saying which
session and what it may do unasked. models prints the models that <program> offers, one a line, asked
of a server it starts under the lock at <lock> and ends. join shows a session on a server elsewhere,
which the command in <join>, a JSON object, finds; look prints, as one JSON object, the sessions,
repositories and models there that <ask>, a JSON object, asks for. connect opens the way to one with
<command>, a JSON list of its words, and ends once it is open.";

/// The word that asks for the models in place of an agent.
const MODELS: &str = "models";

/// The word that opens a session on a server elsewhere.
const JOIN: &str = "join";

/// The word that asks what is on one.
const LOOK: &str = "look";

/// The word that opens the way to one.
const CONNECT: &str = "connect";

/// The most words `p` may hold.
pub(crate) fn most_words(p: &Parsed) -> usize {
    match p.word(1) {
        Some(MODELS) => 4,
        Some(JOIN | LOOK | CONNECT) => 3,
        _ => 2,
    }
}

/// Runs what the plan `p` holds says, and ends as opencode's screen did.
pub(crate) fn start(p: &Parsed, out: &mut Out) -> Exit {
    if let Some(other) = p.given().next() {
        out.err(&format!("opencode takes no --{other}\n{OPENCODE_USAGE}"));
        return Exit::Usage;
    }
    match p.word(1) {
        Some(MODELS) => return models(p, out),
        Some(JOIN) => return join(p, out),
        Some(LOOK) => return look(p, out),
        Some(CONNECT) => return connect(p, out),
        _ => {}
    }
    let plan = p.word(1).map(serde_json::from_str::<Plan>);
    let Some(Ok(plan)) = plan else {
        out.err(&format!("opencode needs a plan\n{OPENCODE_USAGE}"));
        return Exit::Usage;
    };
    match bazhen_opencode::run(&plan, &mut |line| out.err(line)) {
        Ok(ended) => as_it_ended(ended),
        Err(error) => {
            out.err(&error.to_string());
            Exit::Failed
        }
    }
}

fn as_it_ended(screen: ExitStatus) -> Exit {
    screen
        .code()
        .and_then(|code| u8::try_from(code).ok())
        .map_or(Exit::Failed, Exit::Code)
}

/// Shows the session that `p` says on a server elsewhere, and ends as its screen did.
fn join(p: &Parsed, out: &mut Out) -> Exit {
    let Some(Ok(plan)) = p.word(2).map(serde_json::from_str::<Join>) else {
        out.err(&format!("join needs what to join\n{OPENCODE_USAGE}"));
        return Exit::Usage;
    };
    match bazhen_opencode::join(&plan, &mut |line| out.err(line)) {
        Ok(ended) => as_it_ended(ended),
        Err(error) => {
            out.err(&error.to_string());
            Exit::Failed
        }
    }
}

/// Prints what is on a server elsewhere. Why it can't be told is the last line on stderr, and the
/// exit tells whether the server was reached.
fn look(p: &Parsed, out: &mut Out) -> Exit {
    let Some(Ok(ask)) = p.word(2).map(serde_json::from_str::<Ask>) else {
        out.err(&format!("look needs what to ask\n{OPENCODE_USAGE}"));
        return Exit::Usage;
    };
    let looked = bazhen_opencode::look(&ask, &mut |line| out.err(line))
        .map_err(|error| why_not(&error))
        .and_then(|looked| {
            serde_json::to_string(&looked).map_err(|error| (error.to_string(), false))
        });
    match looked {
        Ok(looked) => {
            out.line(&looked);
            Exit::Done
        }
        Err((why, reached)) => {
            out.err(&why);
            if reached {
                Exit::Code(REACHED)
            } else {
                Exit::Failed
            }
        }
    }
}

/// Opens the way to a server elsewhere. Why it can't be opened is the last line on stderr.
fn connect(p: &Parsed, out: &mut Out) -> Exit {
    let Some(Ok(command)) = p.word(2).map(serde_json::from_str::<Vec<String>>) else {
        out.err(&format!("connect needs a command\n{OPENCODE_USAGE}"));
        return Exit::Usage;
    };
    match bazhen_opencode::connect(&command, &mut |line| out.err(line)) {
        Ok(()) => Exit::Done,
        Err(why) => {
            out.err(&why);
            Exit::Failed
        }
    }
}

/// Prints the models that opencode offers, one a line, each effort it takes after a tab.
fn models(p: &Parsed, out: &mut Out) -> Exit {
    let (Some(program), Some(lock)) = (p.word(2), p.word(3)) else {
        out.err(&format!(
            "models needs a program and a lock\n{OPENCODE_USAGE}"
        ));
        return Exit::Usage;
    };
    match bazhen_opencode::models(program, lock) {
        Ok(models) => {
            for model in models {
                let words = std::iter::once(model.name).chain(model.efforts);
                out.line(&words.collect::<Vec<_>>().join("\t"));
            }
            Exit::Done
        }
        Err(error) => {
            out.err(&error.to_string());
            Exit::Failed
        }
    }
}
