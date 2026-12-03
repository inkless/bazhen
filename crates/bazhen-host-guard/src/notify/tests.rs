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

const TOLD: &str = "/run/bazhen/notify/told-1-0";

fn mac() -> Notifier {
    let port = NonZeroU16::new(7900).unwrap();
    let told = PathBuf::from("/run/bazhen/notify");
    Notifier::mac(
        PathBuf::from("/r/apps/notify-mac/dist/Bazhen.app"),
        port,
        told,
    )
    .unwrap()
}

#[test]
fn runs_notify_send_with_its_options_ended_so_a_dash_is_text_and_no_other_binary() {
    let notifier = Notifier::notify_send("/usr/bin/notify-send").unwrap();
    assert_eq!(notifier.status_argv(Path::new(TOLD)), None);
    assert_eq!(
        args(notifier.argv(SAID, Path::new(TOLD))),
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
fn opens_a_fresh_bazhen_app_with_its_stdout_where_it_says_what_came_of_it_and_no_other_bundle() {
    let port = NonZeroU16::new(7900).unwrap();
    let told = PathBuf::from("/run/bazhen/notify");
    let notifier = mac();
    let opening = |args: &[&str]| {
        [
            "-nW",
            "--stdout",
            TOLD,
            "/r/apps/notify-mac/dist/Bazhen.app",
            "--args",
        ]
        .iter()
        .chain(args)
        .map(|arg| (*arg).to_owned())
        .collect::<Vec<_>>()
    };
    assert_eq!(
        (
            args(notifier.argv(SAID, Path::new(TOLD))),
            notifier.status_argv(Path::new(TOLD)).map(args),
            notifier.path()
        ),
        (
            (
                "/usr/bin/open".to_owned(),
                opening(&[
                    "--title",
                    "-bazhen",
                    "--body",
                    "A tool call needs your approval",
                    "--port",
                    "7900",
                    "--timeout",
                    "5"
                ]),
                Duration::from_secs(15)
            ),
            Some((
                "/usr/bin/open".to_owned(),
                opening(&["--status"]),
                Duration::from_secs(2)
            )),
            Path::new("/r/apps/notify-mac/dist/Bazhen.app")
        )
    );
    let app = PathBuf::from("/x/Bazhen.app");
    assert_eq!(
        [
            Notifier::mac(PathBuf::from("Bazhen.app"), port, told.clone()).is_err(),
            Notifier::mac(PathBuf::from("/Applications/Other.app"), port, told.clone()).is_err(),
            Notifier::mac(
                PathBuf::from("/x/Bazhen.app/../Evil.app"),
                port,
                told.clone()
            )
            .is_err(),
            Notifier::mac(PathBuf::from("/x/../y/Bazhen.app"), port, told.clone()).is_err(),
            Notifier::mac(app.clone(), port, PathBuf::from("notify")).is_err(),
            Notifier::mac(app.clone(), port, PathBuf::from("/run/../tmp")).is_err(),
            Notifier::mac(app, port, told).is_err(),
        ],
        [true, true, true, true, true, true, false]
    );
}

#[test]
fn leaves_out_a_nul_no_argument_can_carry() {
    let notifier = Notifier::notify_send("/usr/bin/notify-send").unwrap();
    let (_, said, _) = args(notifier.argv(
        Notification {
            title: "proj\0ect",
            body: "\0body",
        },
        Path::new(TOLD),
    ));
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

#[test]
fn takes_what_bazhen_app_said_over_how_open_ended_and_a_run_that_said_nothing_as_a_failure() {
    let ok = || Ok(Ended::Exited(ExitStatus::from_raw(0)));
    let failed = || Ok(Ended::Exited(ExitStatus::from_raw(1 << 8)));
    let missing = || Ok(Ended::Unstarted(io::Error::from(io::ErrorKind::NotFound)));
    assert_eq!(
        [
            said("shown\n", ok()),
            said("shown\n", failed()),
            said("not-allowed\n", ok()),
            said("failed The operation couldn't be completed\n", ok()),
            said("", ok()),
            said("something else\n", ok()),
            said("", failed()),
            said("", missing()),
        ],
        [
            Shown::Ok,
            Shown::Ok,
            Shown::Failed(NOT_ALLOWED.to_owned()),
            Shown::Failed(
                "Bazhen.app couldn't post it: The operation couldn't be completed".to_owned()
            ),
            Shown::Failed(
                "Bazhen.app didn't say whether it showed; rebuild it with `make build-notify`"
                    .to_owned()
            ),
            Shown::Failed(
                "Bazhen.app didn't say whether it showed; rebuild it with `make build-notify`"
                    .to_owned()
            ),
            Shown::Failed("it exit status: 1".to_owned()),
            Shown::Missing,
        ]
    );
}

#[test]
fn reads_only_a_permission_bazhen_app_names() {
    assert_eq!(
        [
            permitted("allowed\n"),
            permitted("denied\n"),
            permitted("not-determined\n"),
            permitted("not-determined"),
            permitted(""),
            permitted("provisional\n"),
            permitted("shown\n"),
        ],
        [
            Some(Permission::Allowed),
            Some(Permission::Denied),
            Some(Permission::NotDetermined),
            Some(Permission::NotDetermined),
            None,
            None,
            None,
        ]
    );
}

#[test]
fn gives_each_run_a_new_file_only_its_user_can_read_and_removes_it_once_read() {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = std::env::temp_dir().join(format!("bz-told-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (first, second) = (Told::new(&dir).unwrap(), Told::new(&dir).unwrap());
    assert_ne!(first.0, second.0);
    let mode = std::fs::metadata(&first.0).unwrap().permissions().mode();
    std::fs::write(&first.0, "x".repeat(4096)).unwrap();
    let (said, path) = (first.read(), first.0.clone());
    drop(first);
    let gone = !path.exists();
    drop(second);
    std::fs::remove_dir(&dir).unwrap();
    assert_eq!((mode & 0o777, said.len(), gone), (0o600, 1024, true));
}
