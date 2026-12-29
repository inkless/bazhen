use std::os::unix::process::ExitStatusExt as _;
use std::process::ExitStatus;

use rustix::process::Pid;

use super::*;
use crate::{Target, Unsafe};

const SAID: Notification<'static> = Notification {
    title: "-bazhen",
    body: "A tool call needs your approval",
};

fn args(n: Notification<'_>) -> [String; 4] {
    Notifier::args(n).map(|arg| arg.into_string().unwrap())
}

#[test]
fn finds_notify_send_only_where_distributions_install_it() {
    let only = |there: &'static str| move |path: &Path| path == Path::new(there);
    assert_eq!(
        [
            find_notify_send(only("/usr/local/bin/notify-send")),
            find_notify_send(|_| true),
            find_notify_send(only("/opt/bin/notify-send")),
        ],
        [
            Some("/usr/local/bin/notify-send"),
            Some("/usr/bin/notify-send"),
            None
        ]
    );
}

#[test]
fn runs_notify_send_with_its_options_ended_so_a_dash_is_text_and_no_other_binary() {
    assert_eq!(
        (Notifier::notify_send("/usr/bin/notify-send"), args(SAID)),
        (
            Ok(Notifier("/usr/bin/notify-send")),
            [
                "--app-name=Bazhen",
                "--",
                "-bazhen",
                "A tool call needs your approval"
            ]
            .map(str::to_owned)
        )
    );
    assert_eq!(
        [
            Notifier::notify_send("notify-send").err(),
            Notifier::notify_send("/tmp/notify-send").err(),
        ],
        [
            Some(Refused("notify-send".to_owned())),
            Some(Refused("/tmp/notify-send".to_owned())),
        ]
    );
}

#[test]
fn leaves_out_a_nul_no_argument_can_carry() {
    let said = args(Notification {
        title: "proj\0ect",
        body: "\0body",
    });
    assert_eq!(said[2..], ["project".to_owned(), "body".to_owned()]);
}

#[test]
fn takes_only_a_notifier_not_there_or_not_runnable_for_missing_and_any_other_end_as_a_failure() {
    let unstarted = |kind| Ok(Ended::Unstarted(io::Error::from(kind)));
    let refused = Err(crate::Error::Unsafe {
        target: Target::Group(Pid::from_raw(2).unwrap()),
        why: Unsafe::This,
    });
    let ended = [
        shown(Ok(Ended::Exited(ExitStatus::from_raw(0)))),
        shown(unstarted(io::ErrorKind::NotFound)),
        shown(unstarted(io::ErrorKind::PermissionDenied)),
        shown(unstarted(io::ErrorKind::WouldBlock)),
        shown(unstarted(io::ErrorKind::InvalidInput)),
        shown(Ok(Ended::Exited(ExitStatus::from_raw(1 << 8)))),
        shown(Ok(Ended::Unwaited(io::Error::from(io::ErrorKind::Other)))),
        shown(Ok(Ended::TimedOut)),
        shown(refused),
    ];
    assert_eq!(
        ended.map(|shown| match shown {
            Shown::Ok => "ok",
            Shown::Missing => "missing",
            Shown::Failed(_) => "failed",
        }),
        [
            "ok", "missing", "missing", "failed", "failed", "failed", "failed", "failed", "failed"
        ]
    );
}
