//! Whether a run that starts the daemon may run here. Its holders signal every process in their
//! sessions when they close, and its agents are real CLIs, so it runs only on a host that exists
//! to be thrown away, which carries root's marker; never by an environment variable, which any
//! agent sets out of habit.

/// Why a run that starts the daemon won't run here.
pub const REFUSAL: &str = "Refusing to run: these tests start the daemon and agent processes, \
     and run only in the test container (make test-real) or CI, on a Linux host carrying a \
     root-owned /etc/bazhen-disposable-host. Never create that file on a machine you work on.";

/// The refusal for a host, as whether it runs Linux and carries root's marker; `None` where a run
/// may start.
pub fn refusal(linux: bool, marked: bool) -> Option<&'static str> {
    (!(linux && marked)).then_some(REFUSAL)
}

/// The refusal for this host, or `None` where a run may start.
pub fn here() -> Option<&'static str> {
    refusal(cfg!(target_os = "linux"), bazhen_rails::sandboxed())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lets_a_run_start_only_on_linux_carrying_roots_marker() {
        assert_eq!(refusal(true, true), None);
        assert_eq!(refusal(true, false), Some(REFUSAL));
        assert_eq!(refusal(false, true), Some(REFUSAL));
        assert!(REFUSAL.contains("make test-real"));
    }
}
