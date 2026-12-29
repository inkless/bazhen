//! The desktop notifier this daemon shows notifications through, found once at start: notify-send
//! on Linux, and none elsewhere. One installed later is picked up by a restart.

use std::future::Future;
use std::path::Path;
use std::pin::Pin;

use bazhen_host_guard::notify::{Notification, Notifier, find_notify_send};

use crate::notify::{Show, Shown};

/// host-guard's outcome, as the desktop reads it.
impl Show for Notifier {
    fn show<'a>(
        &'a self,
        title: &'a str,
        body: &'a str,
    ) -> Pin<Box<dyn Future<Output = Shown> + Send + 'a>> {
        Box::pin(async move {
            match Notifier::show(self, Notification { title, body }).await {
                bazhen_host_guard::notify::Shown::Ok => Shown::Ok,
                bazhen_host_guard::notify::Shown::Missing => Shown::Missing,
                bazhen_host_guard::notify::Shown::Failed(why) => Shown::Failed(why),
            }
        })
    }
}

/// The notifier for `os` (as `std::env::consts::OS` names it); none where Bazhen has none.
pub(crate) fn found(os: &str) -> Option<Notifier> {
    found_where(os, Path::is_file)
}

/// [`found`], with notify-send looked for where `is_file` says a file is.
fn found_where(os: &str, is_file: impl Fn(&Path) -> bool) -> Option<Notifier> {
    if os != "linux" {
        return None;
    }
    find_notify_send(is_file).and_then(|binary| Notifier::notify_send(binary).ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_notify_send_on_linux_only_where_distributions_install_it() {
        let at = |is_file: fn(&Path) -> bool| found_where("linux", is_file);
        assert_eq!(
            [
                at(|path| path == Path::new("/usr/local/bin/notify-send")),
                at(|path| path.ends_with("notify-send") && path.starts_with("/opt")),
                at(|_| false),
            ],
            [
                Notifier::notify_send("/usr/local/bin/notify-send").ok(),
                None,
                None
            ]
        );
    }

    #[test]
    fn finds_none_on_a_mac_though_notify_send_is_there() {
        assert_eq!(found_where("macos", |_| true), None);
    }
}
