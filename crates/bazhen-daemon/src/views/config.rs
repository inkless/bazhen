//! The `config` view: what of `config.toml`, as last read, doesn't count, and where.

use bazhen_protocol::views::{
    CONFIG_SHOWN, ConfigFields, ConfigLists, ConfigMistake, ConfigView, ConfigWaiting, JsonObject,
    ViewBody,
};
use bazhen_store::{Reads, ViewerClass};

use super::{BuildError, Inputs, body_of};
use crate::in_force::Pending;

/// How long a setting's name may be, in bytes as JSON writes them.
const SETTING_MAX_BYTES: usize = 200;

pub(super) fn build(
    _: Reads<'_>,
    inputs: &Inputs,
    _: &JsonObject,
    viewer: ViewerClass,
) -> Result<ViewBody, BuildError> {
    let Some(applier) = &inputs.applier else {
        return body_of(&view(&Pending::default(), false));
    };
    body_of(&view(&applier.pending(), viewer == ViewerClass::Device))
}

fn view(pending: &Pending, may_reload: bool) -> ConfigView {
    let setting = |name: &String| super::row_text(name, SETTING_MAX_BYTES);
    let mistakes = pending.mistakes.iter().enumerate();
    let waiting = pending.after_restart.iter().enumerate();
    ConfigView {
        fields: ConfigFields {
            may_reload,
            unread: pending.unread,
            mistake_count: pending.mistakes.len() as u64,
            waiting_count: pending.after_restart.len() as u64,
        },
        lists: ConfigLists {
            mistakes: mistakes
                .take(CONFIG_SHOWN)
                .map(|(at, place)| ConfigMistake {
                    id: at.to_string(),
                    line: place.line.map(|line| line as u64),
                    setting: place.setting.as_ref().map(setting),
                })
                .collect(),
            waiting: waiting
                .take(CONFIG_SHOWN)
                .map(|(at, name)| ConfigWaiting {
                    id: at.to_string(),
                    setting: setting(name),
                })
                .collect(),
        },
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use bazhen_protocol::views::{CONFIG_SHOWN, JsonObject};
    use bazhen_store::{Store, ViewerClass};
    use serde_json::{Value, json};

    use super::{SETTING_MAX_BYTES, build, view};
    use crate::in_force::{Applier, Pending, Place, applier_on};
    use crate::testing::TempDir;
    use crate::views::Inputs;

    fn place(line: Option<usize>, setting: Option<&str>) -> Place {
        Place {
            line,
            setting: setting.map(str::to_owned),
        }
    }

    #[test]
    fn says_where_each_mistake_is_and_what_waits_for_a_restart() {
        let shown = view(
            &Pending {
                mistakes: vec![
                    place(Some(12), Some("memory.remind_at")),
                    place(Some(14), None),
                    place(None, None),
                ],
                after_restart: vec!["daemon.port".to_owned()],
                unread: false,
            },
            true,
        );
        assert_eq!(
            serde_json::to_value(shown).unwrap(),
            json!({
                "fields": {
                    "mayReload": true,
                    "unread": false,
                    "mistakeCount": 3,
                    "waitingCount": 1,
                },
                "lists": {
                    "mistakes": [
                        { "id": "0", "line": 12, "setting": "memory.remind_at" },
                        { "id": "1", "line": 14, "setting": null },
                        { "id": "2", "line": null, "setting": null },
                    ],
                    "waiting": [{ "id": "0", "setting": "daemon.port" }],
                },
            })
        );
    }

    #[test]
    fn counts_all_but_shows_the_first_ones_each_cut_to_fit_a_row() {
        let long = "l".repeat(SETTING_MAX_BYTES + 1);
        let pending = Pending {
            mistakes: vec![place(Some(1), Some(&long)); CONFIG_SHOWN + 1],
            after_restart: vec![long; CONFIG_SHOWN + 2],
            unread: false,
        };
        let shown = view(&pending, true);
        let counts = (shown.fields.mistake_count, shown.fields.waiting_count);
        assert_eq!(counts, (CONFIG_SHOWN as u64 + 1, CONFIG_SHOWN as u64 + 2));
        let lists = shown.lists;
        assert_eq!(
            (lists.mistakes.len(), lists.waiting.len()),
            (CONFIG_SHOWN, CONFIG_SHOWN)
        );
        let cut = "l".repeat(SETTING_MAX_BYTES);
        assert_eq!(lists.mistakes[0].setting.as_ref(), Some(&cut));
        assert_eq!(lists.waiting[0].setting, cut);
    }

    /// What the view's fields say to `viewer` over a daemon that has `applier`.
    fn fields(applier: Option<Applier>, viewer: ViewerClass) -> Value {
        let dir = TempDir::new("views-config");
        let store = Store::open(&dir.path().join("bazhen.db")).unwrap();
        let inputs = Inputs {
            applier: applier.map(Arc::new),
            ..Inputs::bare(store.kinds())
        };
        let body = build(store.reads(), &inputs, &JsonObject::new(), viewer).unwrap();
        serde_json::to_value(body).unwrap()["fields"].clone()
    }

    #[test]
    fn lets_only_a_paired_device_reload_the_file_and_only_where_the_daemon_can() {
        let may = |applier, viewer| fields(applier, viewer)["mayReload"].clone();
        let applier = || Some(applier_on("views-config-may", ""));
        assert_eq!(
            [
                may(applier(), ViewerClass::Device),
                may(applier(), ViewerClass::Owner),
                may(None, ViewerClass::Device),
            ],
            [true, false, false]
        );
    }

    #[test]
    fn says_what_the_last_apply_left_as_a_file_that_cant_be_read() {
        let applier = applier_on("views-config-unread", "");
        *applier.pending.lock().unwrap() = Pending {
            unread: true,
            ..Pending::default()
        };
        let shown = fields(Some(applier), ViewerClass::Device);
        assert_eq!(
            shown,
            json!({ "mayReload": true, "unread": true, "mistakeCount": 0, "waitingCount": 0 })
        );
    }
}
