use std::io::Write as _;
use std::process::ExitCode;

use bazhen_capped::Status;
use bazhen_rails::{Env, remove_own_link, root_of};

fn say(line: &str) {
    // Nothing is left to tell of a stderr that can't be written.
    let _ = writeln!(std::io::stderr(), "{line}");
}

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let argv = match bazhen_capped::split_exe_fd(&argv) {
        Ok((Some(fd), rest)) => {
            // Its first act, so the command inherits no descriptor and the scans see its name.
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
