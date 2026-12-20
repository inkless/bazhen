use std::io::{self, Write as _};
use std::os::unix::process::CommandExt as _;
use std::process::{Command, ExitCode};

use bazhen_capped::Status;
use bazhen_rails::{Env, remove_own_link, root_of};

fn say(line: &str) {
    // Nothing is left to tell of a stderr that can't be written.
    let _ = writeln!(std::io::stderr(), "{line}");
}

/// The scope's first process: makes its two cgroups, moves into the runner's, and becomes the
/// command, with this pid, which the run waits on. Nothing runs uncapped if a step refuses.
fn in_scope(tests_max: u64, command: &[String]) -> ExitCode {
    let made = bazhen_capped::enter_leaves(
        tests_max,
        || {
            bazhen_capped::unsplit_scope(&bazhen_capped::read_file)
                .ok_or_else(|| io::Error::other("it runs in no capped scope of its own"))
        },
        |scope, leaves, caps| bazhen_cgroup::make_leaves(scope, leaves, caps).map(drop),
    );
    if let Err(why) = made {
        say(&format!("capped: {why}"));
        return ExitCode::from(bazhen_capped::REFUSED);
    }
    let Some((program, args)) = command.split_first() else {
        return ExitCode::from(2);
    };
    let error = Command::new(program).args(args).exec();
    say(&format!("capped: couldn't run {program}: {error}"));
    ExitCode::from(127)
}

fn main() -> ExitCode {
    // Its first act, so the scans that look for a capped by name see it from the start.
    if let Err(error) = bazhen_capped::take_own_name() {
        say(&format!(
            "capped: couldn't name itself bazhen-capped: {error}"
        ));
        return ExitCode::from(1);
    }
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let argv = match bazhen_capped::split_exe_fd(&argv) {
        Ok((Some(fd), rest)) => {
            // Next, so the command inherits no descriptor.
            if let Err(error) = bazhen_capped::take_exe_fd(fd) {
                say(&format!(
                    "capped: couldn't close descriptor {fd} it was started through: {error}"
                ));
                return ExitCode::from(1);
            }
            rest
        }
        Ok((None, rest)) => rest,
        Err(usage) => {
            say(&usage.to_string());
            return ExitCode::from(2);
        }
    };
    // The link scripts/xtask.sh ran this through, which it leaves for the program to remove. On
    // macOS the runner runs a test binary under this one by that path, so it goes when the run
    // ends, not before. A link it can't remove is left for the script's sweep.
    let env: Env = std::env::vars_os().collect();
    let remove_link = || {
        if let Some(root) = root_of(&env) {
            let _ = remove_own_link(&env, &root);
        }
    };
    let link_held = cfg!(target_os = "macos");
    if !link_held {
        remove_link();
    }
    // First, so an inherited ignored SIGCHLD can't reap the command before the run has seen it end.
    if let Err(error) = bazhen_host_guard::keep_exited_children() {
        say(&format!(
            "capped: couldn't keep its children's ends to wait for: {error}"
        ));
        remove_link();
        return ExitCode::from(1);
    }
    if let Some(split) = bazhen_capped::split_in_scope(argv) {
        remove_link();
        return match split {
            Ok((tests_max, command)) => in_scope(tests_max, command),
            Err(usage) => {
                say(&usage.to_string());
                ExitCode::from(2)
            }
        };
    }
    if argv == [bazhen_rails::EMIT_SELF_FLAG] {
        remove_link();
        return match bazhen_capped::emit_self() {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                say(&format!("capped: {error}"));
                ExitCode::from(1)
            }
        };
    }
    if argv == [bazhen_capped::ENCLOSED_FLAG] {
        remove_link();
        let capped = std::env::var(bazhen_capped::CAPPED_ENV).ok();
        return match bazhen_capped::enclosed_here(capped.as_deref()) {
            Ok(None) => ExitCode::SUCCESS,
            Ok(Some(why)) => {
                say(&format!("capped: {why}."));
                ExitCode::from(1)
            }
            Err(error) => {
                say(&format!("capped: {error}"));
                ExitCode::from(1)
            }
        };
    }
    let invocation = match bazhen_capped::parse_args(argv) {
        Ok(invocation) => invocation,
        Err(usage) => {
            say(&usage.to_string());
            remove_link();
            return ExitCode::from(2);
        }
    };
    let ran = bazhen_capped::run(&invocation, say);
    if link_held {
        remove_link();
    }
    match ran {
        Ok(Status::Code(code)) => ExitCode::from(u8::try_from(code & 0xff).unwrap_or(1)),
        Ok(Status::Signal(raw)) => match rustix::process::Signal::from_named_raw(raw) {
            Some(signal) => bazhen_host_guard::die_by(signal),
            None => ExitCode::from(1),
        },
        Err(error) => {
            say(&format!("capped: {error}"));
            ExitCode::from(1)
        }
    }
}
