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
    body_of(&UpdatesView {
        fields: UpdatesFields {
            looking,
            newer,
            this: inputs.updates.this().cloned(),
        },
        lists: UpdatesLists {},
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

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
                json!({ "looking": "off", "newer": null, "this": null }),
                json!({ "looking": "never", "newer": null, "this": null }),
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
            })
        );
    }
}
