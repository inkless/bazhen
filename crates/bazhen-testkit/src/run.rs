//! A program started with exactly the environment it is given, none of its caller's: Playwright
//! merges its own whole environment into each web server's, and a real model credential or
//! provider switch must never reach the daemon or the agents it launches.

use std::process::Command;

use crate::Error;

/// What `run` was asked to start: the environment, as `NAME=VALUE` words, then the program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launch {
    pub env: Vec<(String, String)>,
    pub program: String,
    pub args: Vec<String>,
}

impl Launch {
    /// Reads `NAME=VALUE… -- PROGRAM [ARG…]`.
    ///
    /// # Errors
    ///
    /// With no `--` or no program after it, a word before it that isn't `NAME=VALUE`, or a name
    /// given twice.
    pub fn parse(words: &[String]) -> Result<Self, Error> {
        let at = words
            .iter()
            .position(|word| word == "--")
            .ok_or_else(|| Error::Failed("run: no -- before the program".to_owned()))?;
        let (pairs, rest) = words.split_at(at);
        let Some((program, args)) = rest.get(1..).and_then(<[String]>::split_first) else {
            return Err(Error::Failed("run: no program after --".to_owned()));
        };
        let mut env: Vec<(String, String)> = Vec::new();
        for pair in pairs {
            let (name, value) = pair
                .split_once('=')
                .filter(|(name, _)| !name.is_empty())
                .ok_or_else(|| Error::Failed(format!("run: {pair:?} is not NAME=VALUE")))?;
            if env.iter().any(|(seen, _)| seen == name) {
                return Err(Error::Failed(format!("run: {name} is given twice")));
            }
            env.push((name.to_owned(), value.to_owned()));
        }
        Ok(Self {
            env,
            program: program.clone(),
            args: args.to_vec(),
        })
    }

    /// The program, set to run with exactly the environment given.
    pub fn command(&self) -> Command {
        let mut command = Command::new(&self.program);
        command
            .args(&self.args)
            .env_clear()
            .envs(self.env.iter().map(|(name, value)| (name, value)));
        command
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(text: &str) -> Vec<String> {
        text.split(' ').map(str::to_owned).collect()
    }

    #[test]
    fn reads_the_environment_before_the_program_and_its_arguments_after() {
        assert_eq!(
            Launch::parse(&words("A=1 B=x=y C= -- make -C .. web-app-dev")).unwrap(),
            Launch {
                env: vec![
                    ("A".to_owned(), "1".to_owned()),
                    ("B".to_owned(), "x=y".to_owned()),
                    ("C".to_owned(), String::new()),
                ],
                program: "make".to_owned(),
                args: words("-C .. web-app-dev"),
            }
        );
    }

    #[test]
    fn refuses_a_word_that_sets_nothing_a_name_twice_or_no_program() {
        for wrong in [
            "A -- env",
            "=1 -- env",
            "A=1 A=2 -- env",
            "A=1 env",
            "A=1 --",
        ] {
            assert!(Launch::parse(&words(wrong)).is_err(), "{wrong}");
        }
    }
}
