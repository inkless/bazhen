//! An agent whose session is on an opencode server elsewhere: how its starter is run, and the one
//! look at that server a person or a start takes first.

use std::time::Duration;

use bazhen_opencode::{Ask, Join, Looked, Model, REACHED};
use bazhen_protocol::agents::{ExternalRefKind, HarnessId, RemoteWork};

use super::{NO_MODEL, Opencode, UNNAMED};
use crate::{LaunchError, LaunchRequest, LaunchSpec, RunPort, SessionRef, own_program};

/// How long a look may take: the launcher's command connects to another computer first.
pub(super) const LOOKED_WITHIN: Duration = Duration::from_secs(45);

/// The most a look may print. It lists at most a hundred sessions, each with a title and a folder.
const LOOKED_MAX: usize = 1 << 20;

impl Opencode {
    /// The start of `request` at `work`: on `session` where the agent is on one already, else on
    /// the one its launch picked, else on a new one there, whose id the starter tells once it is
    /// made.
    pub(super) fn joined(
        &self,
        request: &LaunchRequest,
        work: &RemoteWork,
        session: Option<String>,
    ) -> Result<LaunchSpec, LaunchError> {
        let refused = |why: &str| LaunchError::Refused(why.to_owned());
        if request.permission_mode.is_some() {
            return Err(refused(
                "an agent on another computer's opencode takes no permission mode: the settings \
                 there decide",
            ));
        }
        let launcher = request.launcher.as_ref();
        let launcher = launcher.ok_or_else(|| refused("it has no launcher to find its server"))?;
        let session = session.or_else(|| work.session.clone());
        let model = request.model.as_ref().map(|name| model(name.as_str()));
        let model = model.transpose()?;
        if request.effort.is_some() && model.is_none() {
            return Err(refused(NO_MODEL));
        }
        let join = Join {
            program: own_program(HarnessId::Opencode).program.to_owned(),
            launcher: launcher.name.clone(),
            server: launcher.command.clone(),
            on: work.on.clone(),
            session: session.clone(),
            folder: Some(work.folder.clone()),
            title: request.name.clone().unwrap_or_else(|| UNNAMED.to_owned()),
            model,
            effort: request.effort.as_ref().map(|e| e.as_str().to_owned()),
            hook: Some(self.hook.clone()),
        };
        let join = serde_json::to_string(&join).map_err(|err| refused(&err.to_string()))?;
        Ok(LaunchSpec {
            argv: vec![
                self.starter()?,
                "opencode".to_owned(),
                "join".to_owned(),
                join,
            ],
            env: Vec::new(),
            theme: request.theme,
            session: session.map(|id| SessionRef {
                kind: ExternalRefKind::OpencodeSession,
                id,
            }),
            model: None,
        })
    }
}

/// opencode's model `name`, or why it is none.
pub(super) fn model(name: &str) -> Result<Model, LaunchError> {
    Model::parse(name).ok_or_else(|| {
        LaunchError::Refused(format!(
            "opencode has no model {name}: it names each as <provider>/<model>"
        ))
    })
}

/// What `ask` finds, asked through `cli`, the `bazhen` that is the starter. What fails is said in
/// the starter's own last line, which holds the words of the launcher's command. It is a refusal
/// where the server was reached.
pub(super) async fn look(run: &dyn RunPort, cli: String, ask: &Ask) -> Result<Looked, LaunchError> {
    let away = |why: &str| LaunchError::Unavailable(why.to_owned());
    let ask = serde_json::to_string(ask).map_err(|err| away(&err.to_string()))?;
    let words = ["opencode", "look", &ask].map(str::to_owned);
    let argv: Vec<String> = std::iter::once(cli).chain(words).collect();
    let ran = run
        .run_fed(&argv, "", LOOKED_MAX, LOOKED_WITHIN)
        .await
        .map_err(|err| away(&format!("asking there failed: {}", err.message)))?;
    let last = ran.stderr.lines().rev().map(str::trim);
    let last = last.into_iter().find(|line| !line.is_empty());
    match (ran.code, last) {
        (Some(0), _) => serde_json::from_str(&ran.stdout)
            .map_err(|err| away(&format!("what it found can't be read: {err}"))),
        (Some(code), Some(why)) if code == i32::from(REACHED) => {
            Err(LaunchError::Refused(why.to_owned()))
        }
        (Some(_), Some(why)) => Err(away(why)),
        (Some(code), None) => Err(away(&format!("it exited with {code}"))),
        (None, _) => Err(away("a signal ended it")),
    }
}
