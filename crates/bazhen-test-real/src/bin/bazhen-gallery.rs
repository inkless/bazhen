//! The gallery rail, `scripts/xtask.sh gallery [--update] [--platform <os/arch>] [--image <image>]
//! [-- <playwright args>…]`, which `make test-gallery` and `make gallery-baselines` run: the
//! gallery's stories in their renderer, through a plain docker on any host.

use std::io::Write as _;
use std::process::ExitCode;

use bazhen_rails::{Env, remove_own_link, root_of};
use bazhen_test_real::host::Machine;
use bazhen_test_real::renderer::gallery;

fn say(line: &str) {
    // Nothing is left to tell of a stderr that can't be written.
    let _ = writeln!(std::io::stderr(), "gallery: {line}");
}

fn main() -> ExitCode {
    let env: Env = std::env::vars_os().collect();
    if let Some(root) = root_of(&env) {
        // A link it can't remove is left for the script's sweep.
        let _ = remove_own_link(&env, &root);
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cwd = match std::env::current_dir() {
        Ok(cwd) => cwd,
        Err(error) => {
            say(&format!("couldn't read the working directory: {error}"));
            return ExitCode::from(1);
        }
    };
    let host = match Machine::new(env, &cwd) {
        Ok(host) => host,
        Err(error) => {
            say(&error.to_string());
            return ExitCode::from(1);
        }
    };
    match gallery(&args, &host) {
        Ok(code) => ExitCode::from(u8::try_from(code).unwrap_or(1)),
        Err(error) => {
            say(&error.to_string());
            ExitCode::from(1)
        }
    }
}
