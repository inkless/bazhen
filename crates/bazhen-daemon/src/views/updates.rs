//! The `updates` view: the newer Bazhen the daily look found, whether it looks, and the one that runs.

use bazhen_protocol::views::{
    JsonObject, Update, UpdatesFields, UpdatesLists, UpdatesView, ViewBody,
};
use bazhen_store::{Reads, ViewerClass};

use super::{BuildError, Inputs, body_of};

pub(super) fn build(
    reads: Reads<'_>,
    inputs: &Inputs,
    _: &JsonObject,
    _: ViewerClass,
) -> Result<ViewBody, BuildError> {
    let kept = reads.updates()?;
    let (looking, newer) = inputs.updates.state(&kept);
    let closed = kept.closed.map(|version| version.to_string());
    let newer = newer.map(|(newer, latest)| Update {
        closed: closed.as_ref() == Some(&newer.version),
        version: newer.version,
        date: latest.date.clone(),
        news: latest.news.clone(),
        command: newer.command,
        page: newer.page,
    });
    let (going, failure) = inputs.updates.state_of_runs();
    body_of(&UpdatesView {
        fields: UpdatesFields {
            looking,
            newer,
            this: inputs.updates.this().cloned(),
            installed: inputs.updates.installed(),
            going,
            failure,
        },
        lists: UpdatesLists {},
    })
}

#[cfg(test)]
mod tests {
    use crate::testing::Made as _;
    use std::sync::Arc;
    use std::time::Duration;

    use bazhen_install::runs::Act;
    use bazhen_install::stand_in::StandIn as Installed;
    use bazhen_protocol::daemon::InstalledBy;
    use bazhen_protocol::views::ThisBazhen;
    use bazhen_store::{AppendError, Store};
    use serde_json::{Value, json};

    use super::*;
    use crate::testing::TempDir;
    use crate::updates::testing::{StandIn, file};
    use crate::updates::{Install, Updates};

    /// What the view of an install of `version` says over `store`.
    fn fields(store: &Store, version: &str) -> Value {
        let source = StandIn::with(|_, _| ()).source();
        let install = Install::asking(version, Some(InstalledBy::Homebrew), source);
        let inputs = Inputs {
            updates: Arc::new(Updates::of(Some(install))),
            ..Inputs::bare(store.kinds())
        };
        shown(store, &inputs)
    }

    fn shown(store: &Store, inputs: &Inputs) -> Value {
        let body = build(
            store.reads(),
            inputs,
            &JsonObject::new(),
            ViewerClass::Owner,
        );
        serde_json::to_value(body.unwrap()).unwrap()["fields"].clone()
    }

    fn store(dir: &TempDir, heard: &str) -> Store {
        let mut store = Store::open(&dir.path().join("bazhen.db")).unwrap();
        let latest = bazhen_protocol::latest::Latest::read(file(heard).as_bytes()).unwrap();
        store
            .write(|w| Ok::<_, AppendError>(w.look_heard(&latest)?))
            .unwrap();
        store
    }

    #[test]
    fn shows_the_version_heard_of_with_how_it_is_got() {
        let dir = TempDir::new("views-updates");
        assert_eq!(
            fields(&store(&dir, "0.3.0"), "0.2.0"),
            json!({
                "looking": "on",
                "newer": {
                    "version": "0.3.0",
                    "date": "2027-02-14",
                    "news": ["One press."],
                    "command": "brew upgrade bazhen",
                    "page": "https://github.com/inkless/bazhen/releases/tag/v0.3.0",
                    "closed": false,
                },
                "this": null,
                "installed": null,
                "going": null,
                "failure": null,
            })
        );
    }

    #[test]
    fn shows_only_a_version_newer_than_the_one_that_runs() {
        let newer = |heard: &str, runs: &str| {
            let dir = TempDir::new("views-updates-newer");
            !fields(&store(&dir, heard), runs)["newer"].is_null()
        };
        assert_eq!(
            [
                newer("0.3.0", "0.2.0"),
                newer("0.3.0", "0.3.0"),
                newer("0.3.0", "0.3.1"),
                newer("0.3.0", "0.3.0-beta.2"),
                newer("0.3.0-beta.2", "0.3.0"),
                newer("0.3.0-beta.2", "0.3.0-beta.1"),
            ],
            [true, false, false, true, false, true]
        );
    }

    #[test]
    fn shows_none_while_it_doesnt_look_and_says_what_keeps_it() {
        let dir = TempDir::new("views-updates-off");
        let mut store = store(&dir, "0.3.0");
        store
            .write(|w| Ok::<_, AppendError>(w.switch_look(false)?))
            .unwrap();
        assert_eq!(
            [
                fields(&store, "0.2.0"),
                shown(&store, &Inputs::bare(store.kinds())),
            ],
            [
                json!({
                    "looking": "off", "newer": null, "this": null,
                    "installed": null, "going": null, "failure": null,
                }),
                json!({
                    "looking": "never", "newer": null, "this": null,
                    "installed": null, "going": null, "failure": null,
                }),
            ]
        );
    }

    #[test]
    fn shows_what_is_installed_by_now_and_how_the_last_restart_failed() {
        let dir = TempDir::new("views-updates-installed");
        let store = Store::open(&dir.path().join("bazhen.db")).unwrap();
        let install = Installed::that("echo bazhen 0.2.0", dir.path()).unwrap();
        let updates = Updates::by(Some(install.this())).at(&dir.path().join("sock"), dir.path());
        let updates = Arc::new(updates);
        let newer = r#"[ "$1" = --version ] && exec echo bazhen 0.3.0; echo full >&2; exit 1"#;
        install.put(newer).unwrap();
        assert!(updates.is_another_installed());
        let (ended, heard) = std::sync::mpsc::channel();
        let by = updates.by.as_ref().unwrap();
        let begun = updates
            .runs
            .begin(Act::Restart, by, move || ended.send(()).unwrap());
        begun.unwrap();
        heard.recv_timeout(Duration::from_secs(5)).unwrap();
        let inputs = Inputs {
            updates,
            ..Inputs::bare(store.kinds())
        };
        let fields = shown(&store, &inputs);
        assert_eq!(
            [&fields["installed"], &fields["going"], &fields["failure"]],
            [
                &json!("0.3.0"),
                &json!(null),
                &json!({ "to": null, "wentBack": false, "why": "full" }),
            ]
        );
    }

    #[test]
    fn names_the_bazhen_that_runs_also_where_it_never_looks() {
        let dir = TempDir::new("views-updates-this");
        let store = Store::open(&dir.path().join("bazhen.db")).unwrap();
        let this = ThisBazhen {
            version: "0.1.0-dev+52b92b426".to_owned(),
            folder: "/src/target/release".to_owned(),
            by: None,
            checkout: true,
        };
        let inputs = Inputs {
            updates: Arc::new(Updates::by(Some(this))),
            ..Inputs::bare(store.kinds())
        };
        assert_eq!(
            shown(&store, &inputs),
            json!({
                "looking": "never",
                "newer": null,
                "this": {
                    "version": "0.1.0-dev+52b92b426",
                    "folder": "/src/target/release",
                    "checkout": true,
                },
                "installed": null,
                "going": null,
                "failure": null,
            })
        );
    }
}
