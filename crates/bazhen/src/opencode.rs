//! `bazhen opencode`: the first process of an opencode agent's terminal, which runs a server for
//! that agent and opencode's screen on it (bazhen-opencode). The daemon starts it, as it starts
//! `bazhen mcp`, so nothing more has to be installed.

use bazhen_opencode::Plan;

use crate::Exit;
use crate::args::Parsed;
use crate::out::Out;

pub(crate) const OPENCODE_USAGE: &str = "usage:
  bazhen opencode <plan>
  bazhen opencode models <program> <lock>
opencode runs opencode for one agent, in that agent's terminal, on a server of the agent's own that
ends with it. Bazhen starts it for each opencode agent, with <plan>, a JSON object, saying which
session and what it may do unasked. models prints the models that <program> offers, one a line, asked
of a server it starts under the lock at <lock> and ends.";

/// The word that asks for the models in place of an agent.
const MODELS: &str = "models";

/// The most words `p` may hold.
pub(crate) fn most_words(p: &Parsed) -> usize {
    if p.word(1) == Some(MODELS) { 4 } else { 2 }
}

/// Runs what the plan `p` holds says, and ends as opencode's screen did.
pub(crate) fn start(p: &Parsed, out: &mut Out) -> Exit {
    if let Some(other) = p.given().next() {
        out.err(&format!("opencode takes no --{other}\n{OPENCODE_USAGE}"));
        return Exit::Usage;
    }
    if p.word(1) == Some(MODELS) {
        return models(p, out);
    }
    let plan = p.word(1).map(serde_json::from_str::<Plan>);
    let Some(Ok(plan)) = plan else {
        out.err(&format!("opencode needs a plan\n{OPENCODE_USAGE}"));
        return Exit::Usage;
    };
    match bazhen_opencode::run(&plan, &mut |line| out.err(line)) {
        Ok(ended) => ended
            .code()
            .and_then(|code| u8::try_from(code).ok())
            .map_or(Exit::Failed, Exit::Code),
        Err(error) => {
            out.err(&error.to_string());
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
