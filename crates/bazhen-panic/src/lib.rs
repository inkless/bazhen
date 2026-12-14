//! How a long-lived Bazhen process, the daemon or a terminal's holder, tells of a panic: where it
//! happened, always, and its message only when that is a literal written in the source. A message
//! formatted at run time, as `unwrap`, `expect` on a `Result` and `assert_eq!` format theirs, can
//! hold whatever the process held, a person's typed text or a message among it, so only its length
//! is told; the location names the line whose words it formatted.

use std::any::Any;
use std::backtrace::{Backtrace, BacktraceStatus};
use std::borrow::Cow;
use std::io::Write as _;

/// Where a panic is told besides the log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Also {
    /// Stderr too, for a process whose stderr someone reads apart from its log.
    Stderr,
    /// Nowhere: the process logs to its stderr already.
    Nowhere,
}

/// Replaces the panic hook, the default one included, which prints the whole message to stderr,
/// with one that logs the location, the message as [`message`] tells it, and the backtrace's
/// frames when `RUST_BACKTRACE` asks for them.
pub fn log_panics(also: Also) {
    std::panic::set_hook(Box::new(move |panic| {
        let location = panic.location().map(ToString::to_string);
        let message = message(panic.payload());
        let backtrace = Backtrace::capture();
        let frames =
            (backtrace.status() == BacktraceStatus::Captured).then(|| backtrace.to_string());
        tracing::error!(location, message = %message, backtrace = frames, "panicked");
        if also == Also::Stderr {
            let at = location.as_deref().unwrap_or("a place it can't name");
            let mut line = format!("panicked at {at}: {message}\n");
            if let Some(frames) = frames {
                line.push_str(&frames);
            }
            // Nothing is left to tell when stderr is gone.
            let _ = std::io::stderr().write_all(line.as_bytes());
        }
    }));
}

/// A panic's message as a log may tell it: a literal from the source as it is, and anything
/// formatted by its length alone.
pub fn message(payload: &(dyn Any + Send)) -> Cow<'static, str> {
    if let Some(literal) = payload.downcast_ref::<&'static str>() {
        Cow::Borrowed(literal)
    } else if let Some(formatted) = payload.downcast_ref::<String>() {
        Cow::Owned(format!("a formatted message of {} bytes", formatted.len()))
    } else {
        Cow::Borrowed("a message that isn't text")
    }
}

#[cfg(test)]
mod tests {
    use std::io::Read as _;

    use super::*;

    fn logged(body: impl FnOnce()) -> String {
        let (mut reader, writer) = std::io::pipe().unwrap();
        let subscriber = tracing_subscriber::fmt()
            .with_writer(move || writer.try_clone().unwrap())
            .with_ansi(false)
            .finish();
        tracing::subscriber::with_default(subscriber, body);
        let mut log = String::new();
        reader.read_to_string(&mut log).unwrap();
        log
    }

    #[test]
    fn tells_a_literal_message_as_it_is_and_a_formatted_one_by_its_length() {
        let literal: Box<dyn Any + Send> = Box::new("the ring is full");
        let formatted: Box<dyn Any + Send> = Box::new(String::from("export TOKEN=s3cret"));
        let other: Box<dyn Any + Send> = Box::new(7_u8);
        assert_eq!(
            [&literal, &formatted, &other].map(|payload| message(payload.as_ref())),
            [
                "the ring is full",
                "a formatted message of 19 bytes",
                "a message that isn't text"
            ]
        );
    }

    #[test]
    fn logs_where_a_panic_happened_but_never_what_its_message_formatted() {
        let before = std::panic::take_hook();
        log_panics(Also::Nowhere);
        let secret = "s3cret";
        let log = logged(|| {
            let _ = std::panic::catch_unwind(|| panic!("typed {secret}"));
            let _ = std::panic::catch_unwind(|| panic!("xyzzy"));
        });
        // The test's own hook back, so an assertion that fails tells where.
        drop(std::panic::take_hook());
        std::panic::set_hook(before);
        assert!(!log.contains("s3cret"), "{log}");
        assert!(log.contains("a formatted message of 12 bytes"), "{log}");
        assert!(log.contains("xyzzy"), "{log}");
        assert!(log.contains(&format!("{}:", file!())), "{log}");
    }
}
