//! The holder soak: a real daemon on holders under hours of load and churn, and the verdict on what
//! it recorded (docs/standards/testing.md § The holder soak).

mod driver;
pub mod event;
mod js;
pub mod judge;
pub mod profile;
pub mod run;
pub mod sample;
pub mod screen;
pub mod worker;

/// `bazhen-soak run …`: a run, refused off a disposable host, into the directory it names, which
/// is then judged; or, with `--judge <dir>`, that directory judged again. The directory to judge,
/// and whether to save the verdict there, as a run does.
///
/// # Errors
///
/// The usage, a refusal off a disposable host, or why the run couldn't start.
pub fn soak(args: &[String]) -> Result<(std::path::PathBuf, bool), String> {
    use driver::profile::{Asked, parse};
    let stamp = jiff::Timestamp::now().to_string().replace([':', '.'], "-");
    match parse(args, &stamp)? {
        Asked::Judge(dir) => Ok((dir, false)),
        Asked::Run {
            profile,
            out,
            faults,
        } => {
            // Before anything is made: a run's holders signal every process in their sessions.
            if !bazhen_rails::sandboxed() {
                return Err(
                    "a soak runs only on a disposable host: its holders signal every \
                     process in their sessions as they close; make soak-vm runs one on a VM"
                        .to_owned(),
                );
            }
            let _ = writeln_out(&format!(
                "soak: {}, {} h measured, into {}",
                profile.name,
                profile.hours,
                out.display()
            ));
            Ok((driver::run(*profile, &out, faults)?, true))
        }
    }
}

fn writeln_out(line: &str) -> std::io::Result<()> {
    use std::io::Write as _;
    writeln!(std::io::stdout(), "{line}")
}
