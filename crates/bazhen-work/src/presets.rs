//! The presets in force and the words agents are told, read from the config folder by
//! bazhen-work-config: served on `GET /v1/presets` and, word for word as an agent starts with them, on
//! `GET /v1/presets/texts`, given the core as what an agent launched with no
//! prompt of its own is told, and composed for a launch from a preset, which is the work layer's.

use std::collections::BTreeMap;
use std::path::Path;

use axum::Extension;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use bazhen_daemon::layer::{
    Caller, LabelWord, Launch, LaunchError, LayerTx, PathId, Prompt, RouteCore, Told, ToldNow,
    Worktree, fail, internal, names_preset, told_of_new,
};
use bazhen_protocol::agents::LaunchAgentRequest;
use bazhen_protocol::daemon::ErrorCode;
use bazhen_protocol::edge::edge;
use bazhen_protocol::ids::AgentId;
use bazhen_protocol::names::Preset;
use bazhen_protocol::presets::{
    FilledIn, PartOf, PresetsResponse, StartText, StartTextsResponse, TextPart, TextPiece, pieces,
};
use bazhen_protocol::told::ToldOf;
use bazhen_work_config::Snapshot;

use crate::task_verbs::{Granting, granting};

/// The label key of the preset an agent was launched from: the word agents made before have it under.
const PRESET_LABEL: &str = "role";

/// The labels of an agent launched from `preset`.
pub(crate) fn preset_labels(
    preset: &Preset,
) -> Result<BTreeMap<LabelWord, LabelWord>, &'static str> {
    let key = LabelWord::parse(PRESET_LABEL).ok_or("the preset's label key isn't a label word")?;
    let value = LabelWord::parse(preset.as_str()).ok_or("the preset isn't a label word")?;
    Ok(BTreeMap::from([(key, value)]))
}

/// The preset an agent labelled `labels` was launched from, if it was launched from one.
pub(crate) fn preset_of(labels: &BTreeMap<LabelWord, LabelWord>) -> Option<Preset> {
    labels
        .get(&LabelWord::parse(PRESET_LABEL)?)
        .and_then(|preset| Preset::parse(preset.as_str()))
}

/// Why `preset` can't be given: nothing defines it, though `now` may have taken its place.
pub(crate) fn undefined(preset: &str, now: Option<&Preset>) -> String {
    now.map_or_else(
        || format!("no preset is defined as {preset}: bazhen presets lists them"),
        |now| format!("the preset {preset} is now {now}: name {now} instead"),
    )
}

/// What an agent launched with no prompt of its own is told, from the config folder `config`:
/// Bazhen's words, then its preset's, if its labels name one, and the user's own last, read again as
/// its files change.
/// An agent launched from a preset names one here only to be held to what it was told, or to be
/// started again if that was before the core kept it.
pub(crate) fn told(config: &Path) -> Told {
    let config = crate::config::at(config);
    let of_minimal = config.clone();
    Told::new(move |labels| {
        let (now, preset) = (config.current(), preset_of(labels));
        ToldNow {
            prompt: prompt_of(&now, preset.as_ref()),
            gone: preset.is_some_and(|preset| now.book().held(&preset).is_none()),
        }
    })
    .and_minimal(move || minimal_prompt(&of_minimal.current()))
}

/// The prompt a Minimal agent starts with, in its parts, none of which a launch fills in.
fn minimal_prompt(now: &Snapshot) -> Prompt {
    let parts = now.minimal_parts().into_iter();
    parts.fold(Prompt::default(), |prompt, (of, text)| {
        // Keep the original part name so old and new launches share one storage format.
        let key = if of == ToldOf::Minimal {
            "plain"
        } else {
            of.name()
        };
        prompt.with_as_written(key, &text)
    })
}

/// The prompt an agent launched from `preset` starts with, in its parts.
pub(crate) fn prompt_of(now: &Snapshot, preset: Option<&Preset>) -> Prompt {
    let parts = now.launch_parts(preset).into_iter();
    parts.fold(Prompt::default(), |prompt, (of, text)| match of {
        PartOf::Own => prompt.with_as_written(of.name(), &text),
        PartOf::Shared | PartOf::Preset | PartOf::Folder => prompt.with(of.name(), &text),
    })
}

/// `GET /v1/presets`: the presets in force, each user file read again if it changed since the last
/// answer.
pub(crate) async fn presets(State(core): State<RouteCore>) -> Response {
    let config = crate::config::at(core.config());
    let folder = core.config().to_owned();
    let read = move || {
        let files = files_in(&folder);
        (config.current(), folder.display().to_string(), files)
    };
    match core.blocking(read).await {
        Ok((now, folder, files)) => axum::Json(PresetsResponse {
            presets: now.book().presets().to_vec(),
            problems: now.problems().to_vec(),
            notices: now.notices().to_vec(),
            folder,
            files,
        })
        .into_response(),
        Err(err) => internal(&err),
    }
}

/// The files beside presets that change what agents are told and that a page of the app shows.
const FILES: [&str; 5] = [
    "AGENTS.md",
    "prompts/bazhen.md",
    "prompts/minimal.md",
    crate::reminders::NEARLY_FULL,
    crate::reminders::SHORTENED,
];

/// Those of [`FILES`] that are in the config folder.
fn files_in(folder: &Path) -> Vec<String> {
    let there = |file: &&str| folder.join(file).symlink_metadata().is_ok();
    FILES.into_iter().filter(there).map(str::to_owned).collect()
}

/// `GET /v1/presets/texts`: what an agent started now would be told, read as a launch reads it.
pub(crate) async fn texts(State(core): State<RouteCore>) -> Response {
    let config = crate::config::at(core.config());
    let folder = core.config().to_owned();
    let read = move || (config.current(), crate::reminders::texts(&folder));
    match core.blocking(read).await {
        Ok((now, reminders)) => axum::Json(StartTextsResponse {
            shared: pieces(&now.shared(), &FilledIn::AT_LAUNCH),
            minimal: now.minimal(),
            own: now.own().to_owned(),
            presets: now
                .book()
                .presets()
                .iter()
                .map(|preset| text_of(&now, &preset.key))
                .collect(),
            worktree: worktree(),
            reminders,
            tools: core.verbs(),
        })
        .into_response(),
        Err(err) => internal(&err),
    }
}

fn text_of(now: &Snapshot, preset: &Preset) -> StartText {
    let parts = now.launch_parts(Some(preset)).into_iter();
    StartText {
        key: preset.clone(),
        parts: parts
            .map(|(of, text)| TextPart {
                of,
                pieces: pieces_of(of, &text),
            })
            .collect(),
    }
}

/// `text`, a part of what an agent starts with, in its pieces: a launch fills in nothing in the
/// user's own words.
fn pieces_of(of: PartOf, text: &str) -> Vec<TextPiece> {
    match of {
        PartOf::Own => pieces(text, &[]),
        PartOf::Shared | PartOf::Preset | PartOf::Folder => pieces(text, &FilledIn::AT_LAUNCH),
    }
}

/// What an agent in a worktree made for it is told of it.
fn worktree() -> Vec<TextPiece> {
    let marks = FilledIn::OF_A_WORKTREE;
    let [cwd, main, branch, starts] = marks.map(FilledIn::placeholder);
    pieces(&told_of_new(cwd, main, branch, starts), &marks)
}

/// `POST /v1/presets/:preset/agents`: an agent launched from the preset, told Bazhen's words and the
/// preset's, labelled with the preset, as the core's launch takes the rest of the body.
pub(crate) async fn launch(
    State(core): State<RouteCore>,
    Extension(caller): Extension<Caller>,
    PathId(preset): PathId,
    body: Bytes,
) -> Response {
    let invalid = |why: &str| fail(StatusCode::BAD_REQUEST, ErrorCode::InvalidRequest, why);
    let req = match edge::<LaunchAgentRequest>(&body) {
        Ok(req) => req,
        Err(refused) => return invalid(&refused.0),
    };
    if names_preset(&body) {
        return invalid("the preset is the path's: the body names none");
    }
    if req.instructions.is_some() {
        return invalid("a preset is its instructions: a launch in one can't go without them");
    }
    let config = crate::config::at(core.config());
    let now = match core.blocking(move || config.current()).await {
        Ok(now) => now,
        Err(err) => return internal(&err),
    };
    let Some(named) = Preset::parse(&preset) else {
        return invalid(&undefined(&preset, None));
    };
    if now.book().get(&named).is_none() {
        let took_over = now.book().renamed(&named).map(|r| &r.key);
        return invalid(&undefined(&preset, took_over));
    }
    let preset = named;
    let labels = match preset_labels(&preset) {
        Ok(labels) => labels,
        Err(err) => return internal(&err),
    };
    let launch = launch_of(req, prompt_of(&now, Some(&preset)), labels);
    let alone = |_: &LayerTx<'_>, _: &AgentId| Ok::<_, Granting>(());
    match core.acting_for(&caller).launch(launch, alone).await {
        Ok((response, _)) => axum::Json(response).into_response(),
        Err(LaunchError::Refused(refused)) => refused.response(),
        Err(LaunchError::Unavailable) => fail(
            StatusCode::SERVICE_UNAVAILABLE,
            ErrorCode::Unavailable,
            "this daemon runs no terminals",
        ),
        Err(LaunchError::Also(err)) => granting(err),
    }
}

/// The launch `req` asks for, from the preset whose `prompt` and `labels` these are.
fn launch_of(
    req: LaunchAgentRequest,
    prompt: Prompt,
    labels: BTreeMap<LabelWord, LabelWord>,
) -> Launch {
    Launch {
        idempotency_key: req.idempotency_key,
        harness: req.harness,
        cwd: req.cwd,
        project: req.project,
        name: req.name,
        cols: req.cols,
        rows: req.rows,
        compact_window_tokens: req.compact_window_tokens,
        model: req.model,
        effort: req.effort,
        permission_mode: req.permission_mode,
        session: req.session,
        launcher: req.launcher,
        launcher_digest: req.launcher_digest,
        prompt,
        labels,
        by: None,
        worktree: Worktree::Folder,
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    /// A folder of the test's own, removed when it is dropped, whether the test passed or not.
    struct Folder(PathBuf);

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn words(told: &ToldNow) -> String {
        told.prompt.text().to_owned()
    }

    #[test]
    fn tells_an_agent_the_fleets_words_then_its_launch_roles_from_the_config_folder() {
        let folder =
            Folder(std::env::temp_dir().join(format!("bz-work-told-{}", std::process::id())));
        let config = &folder.0;
        std::fs::create_dir_all(config.join("prompts")).unwrap();
        std::fs::create_dir_all(config.join("presets")).unwrap();
        std::fs::write(config.join("prompts/bazhen.md"), "Our own fleet.\n").unwrap();
        std::fs::write(
            config.join("presets/tester.md"),
            "---\ntitle: Tester\n---\nTest it.\n",
        )
        .unwrap();
        let told = told(config);
        assert_eq!(
            [
                words(&told.now(&BTreeMap::new())),
                words(&told.now(&preset_labels(&Preset::parse("tester").unwrap()).unwrap()))
            ],
            [
                "Our own fleet.".to_owned(),
                "Our own fleet.\n\n## You were started as: Tester\n\nTest it.".to_owned()
            ]
        );
    }

    #[test]
    fn tells_an_agent_whose_file_is_still_in_roles_the_fleets_words_and_its_own_once_it_is_moved() {
        let folder =
            Folder(std::env::temp_dir().join(format!("bz-work-unmoved-{}", std::process::id())));
        let config = &folder.0;
        for (file, text) in [
            ("prompts/bazhen.md", "Our own fleet.\n"),
            ("roles/tester.md", "---\ntitle: Tester\n---\nTest it.\n"),
        ] {
            std::fs::create_dir_all(config.join(file).parent().unwrap()).unwrap();
            std::fs::write(config.join(file), text).unwrap();
        }
        let told = told(config);
        let labels = preset_labels(&Preset::parse("tester").unwrap()).unwrap();
        let before = words(&told.now(&labels));
        std::fs::rename(config.join("roles"), config.join("presets")).unwrap();
        assert_eq!(
            [before, words(&told.now(&labels))],
            [
                "Our own fleet.".to_owned(),
                "Our own fleet.\n\n## You were started as: Tester\n\nTest it.".to_owned()
            ]
        );
    }

    #[test]
    fn a_launch_in_a_role_keeps_the_launcher_it_names_and_what_was_shown_of_it() {
        let req: LaunchAgentRequest = serde_json::from_value(serde_json::json!({
            "idempotencyKey": "k-1", "harness": "claude-code", "cwd": "/",
            "launcher": "gateway", "launcherDigest": "a".repeat(64),
        }))
        .unwrap();
        let launch = launch_of(req, "".into(), BTreeMap::new());
        assert_eq!(
            (launch.launcher.unwrap().as_str(), launch.launcher_digest),
            ("gateway", Some("a".repeat(64)))
        );
    }
}
