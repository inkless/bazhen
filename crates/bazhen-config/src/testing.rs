//! What the tests of the settings, and of the crates above them, build on. Compiled only in tests:
//! under the `testing` feature, which a shipped build never turns on, what a crate above takes too.

#[cfg(test)]
mod own;

use std::ffi::OsStr;

use futures_util::future::BoxFuture;

use crate::env::login::{Failed, Whence};
use crate::env::{Answered, Asks, Env, EnvRules, Terminal, refreshed, text};

#[cfg(test)]
pub(crate) use own::*;

/// A login shell whose rc files add a variable no agent may inherit and one no holder takes,
/// or, asked for one with `HANGS` set, never end.
#[derive(Debug)]
pub struct Echo;

impl Echo {
    pub(crate) const SHELL: &str = "/bin/echo-sh";
}

impl Asks for Echo {
    fn terminal<'a>(
        &'a self,
        starter: &'a Env,
        _: Whence,
        _: &'a EnvRules,
    ) -> BoxFuture<'a, Terminal> {
        let terminal = Terminal {
            shell: Self::SHELL.to_owned(),
            base: starter.clone(),
        };
        Box::pin(std::future::ready(terminal))
    }

    fn ask<'a>(
        &'a self,
        starter: &'a Env,
        _: Whence,
        rules: &'a EnvRules,
    ) -> BoxFuture<'a, Answered> {
        let mut env = starter.clone();
        env.insert("FROM_RC".into(), "1".into());
        let hangs = env.contains_key(OsStr::new("HANGS"));
        env.insert("TMUX".into(), "/tmp/t".into());
        env.insert("__proto__".into(), "x".into());
        let answered = if hangs {
            Err(Failed::TimedOut)
        } else {
            Ok(refreshed(&text(env), rules))
        };
        let shell = Self::SHELL.to_owned();
        let base = starter.clone();
        Box::pin(async move {
            Answered {
                shell,
                base,
                env: answered,
            }
        })
    }
}
