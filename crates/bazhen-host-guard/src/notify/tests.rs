use std::os::unix::process::ExitStatusExt as _;
use std::process::ExitStatus;

use rustix::process::Pid;

use super::*;
use crate::{Target, Unsafe};

const SAID: Notification<'static> = Notification {
    title: "-bazhen",
    body: "A tool call needs your approval",
};

fn args(
    (program, args, limit): (PathBuf, Vec<OsString>, Duration),
) -> (String, Vec<String>, Duration) {
    let text = |arg: OsString| arg.into_string().unwrap();
    (
        text(program.into_os_string()),
        args.into_iter().map(text).collect(),
        limit,
    )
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
    let notifier = Notifier::notify_send("/usr/bin/notify-send").unwrap();
    assert_eq!(
        args(notifier.argv(SAID)),
        (
            "/usr/bin/notify-send".to_owned(),
            [
                "--app-name=Bazhen",
                "--",
                "-bazhen",
                "A tool call needs your approval"
            ]
            .map(str::to_owned)
            .to_vec(),
            Duration::from_secs(5)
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
fn opens_a_fresh_bazhen_app_and_waits_for_it_and_no_other_bundle() {
    let port = NonZeroU16::new(7900).unwrap();
    let app = PathBuf::from("/r/apps/notify-mac/dist/Bazhen.app");
    let notifier = Notifier::mac(app.clone(), port).unwrap();
    assert_eq!(
        (args(notifier.argv(SAID)), notifier.path()),
        (
            (
                "/usr/bin/open".to_owned(),
                [
                    "-nW",
                    "/r/apps/notify-mac/dist/Bazhen.app",
                    "--args",
                    "--title",
                    "-bazhen",
                    "--body",
                    "A tool call needs your approval",
                    "--port",
                    "7900",
                    "--timeout",
                    "5"
                ]
                .map(str::to_owned)
                .to_vec(),
                Duration::from_secs(15)
            ),
            app.as_path()
        )
    );
    assert_eq!(
        [
            Notifier::mac(PathBuf::from("Bazhen.app"), port).is_err(),
            Notifier::mac(PathBuf::from("/Applications/Other.app"), port).is_err(),
            Notifier::mac(PathBuf::from("/x/Bazhen.app/../Evil.app"), port).is_err(),
            Notifier::mac(PathBuf::from("/x/../y/Bazhen.app"), port).is_err(),
        ],
        [true; 4]
    );
}

#[test]
fn leaves_out_a_nul_no_argument_can_carry() {
    let notifier = Notifier::notify_send("/usr/bin/notify-send").unwrap();
    let (_, said, _) = args(notifier.argv(Notification {
        title: "proj\0ect",
        body: "\0body",
    }));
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
