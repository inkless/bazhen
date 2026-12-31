//! The daemon over the two agents that a test of the agents drives: what a test of a layer's routes
//! that reach agents, or of anything else the daemon serves, drives.

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::State;
use bazhen_protocol::ids::AgentId;
use serde_json::{Value, json};

use super::{Failed, StubHarness, TempDir};
use crate::layer::{ActingCore, Launcher, RouteCore, WorkCore};
use crate::routes::{PathId, Shared};
use bazhen_agents::testing::{self as below, Promised};
use bazhen_away::testing::Computer;

/// The daemon, two agents launched on the fake runtime and running: `to`, and `peer`. It lends all
/// that the agents' own tests ask of theirs.
#[derive(Debug)]
pub struct Daemon {
    /// The whole state the routes are given. It holds the agents' own, so a part put in the place
    /// of another here isn't in what the agents below deliver by.
    pub(crate) shared: Shared,
    away: Computer,
}

impl std::ops::Deref for Daemon {
    type Target = Computer;

    fn deref(&self) -> &Computer {
        &self.away
    }
}

impl Daemon {
    /// The daemon over `away`, whose store has no layers.
    pub(crate) fn of(away: Computer) -> Self {
        let mut shared = over(&away);
        shared.told = below::told();
        Self { shared, away }
    }

    /// The daemon, with room for `terminals` open at once, its store opened with `segments`.
    ///
    /// # Errors
    ///
    /// Making its directory, opening the store, or launching either agent.
    pub fn try_with(
        stub: StubHarness,
        terminals: u64,
        segments: &[bazhen_store::Segment],
    ) -> Result<Self, Failed> {
        Self::try_on(TempDir::try_new("mail")?, stub, terminals, segments, &[])
    }

    /// The daemon, its store in memory where the system has a folder there.
    ///
    /// # Errors
    ///
    /// As [`Daemon::try_with`].
    pub fn try_in_memory(stub: StubHarness) -> Result<Self, Failed> {
        Self::try_on(TempDir::try_in_memory("mail")?, stub, 100, &[], &[])
    }

    /// The daemon, as [`Daemon::try_with`], its store opened with `layers`, whose hooks on an
    /// agent's end run as the daemon's do.
    ///
    /// # Errors
    ///
    /// As [`Daemon::try_with`], or a layer the store didn't open with.
    pub fn try_layered(
        stub: StubHarness,
        terminals: u64,
        layers: &[crate::layer::Layer],
    ) -> Result<Self, Failed> {
        let segments: Vec<_> = layers.iter().map(crate::layer::Layer::segment).collect();
        Self::try_on(
            TempDir::try_new("mail")?,
            stub,
            terminals,
            &segments,
            layers,
        )
    }

    fn try_on(
        dir: TempDir,
        stub: StubHarness,
        terminals: u64,
        segments: &[bazhen_store::Segment],
        layers: &[crate::layer::Layer],
    ) -> Result<Self, Failed> {
        let told = crate::layer::told(layers, &dir.path().join("config"))
            .map_err(Failed::from)?
            .unwrap_or_else(below::told);
        let agents = below::Daemon::try_on(dir, stub, terminals, segments, &|store, dir, live| {
            let [notebook, config] = ["notebook", "config"].map(|name| dir.join(name));
            let folders =
                crate::layer::folders(layers, &notebook, &config, true).map_err(Failed::from)?;
            Ok(Promised {
                told: told.clone(),
                also_told: crate::layer::also_told(store, layers).map_err(Failed::from)?,
                folders: folders.kept_by(Arc::new(live.clone().keeping())),
                places: crate::layer::places(store, layers).map_err(Failed::from)?,
                on_close: crate::layer::on_closes(store, layers).map_err(Failed::from)?,
                on_items: crate::layer::on_items(store, layers).map_err(Failed::from)?,
                mail: below::mail(),
            })
        })?;
        let waits = crate::layer::wait_kinds(&agents.shared.store, layers).map_err(Failed::from)?;
        let config = agents.config();
        let root = config.parent().unwrap_or(&config).to_owned();
        let placing = crate::layer::placing(&agents.shared.store, layers, &root.join("notebook"))
            .map_err(Failed::from)?;
        let mut made = Self::of(Computer::on(agents, Arc::from(crate::routes::hostname())));
        let plugins = crate::plugins::Plugins::new(crate::plugins::World {
            dir: config.join(crate::plugins::FOLDER),
            parts: crate::layer::plugin_parts(layers).map_err(Failed::from)?,
            placing: Some(placing),
            folder: root.join("copies"),
            home: root,
            live: made.shared.live.clone(),
            uid: rustix::process::getuid().as_raw(),
            env: [("PATH".into(), "/usr/bin:/bin".into())].into(),
            ..crate::plugins::World::default()
        });
        made.shared = made.shared.with_layer_waits(waits).with_plugins(plugins);
        made.shared.told = told;
        Ok(made)
    }

    /// Ends the daemon and starts it again over the same store, with the same agents, as a restart
    /// does: what it held in memory is gone. For one whose store has no layers.
    ///
    /// # Errors
    ///
    /// As [`Daemon::try_with`].
    pub fn try_restart(&mut self) -> Result<(), Failed> {
        self.away.try_restart()?;
        self.shared = over(&self.away);
        self.shared.told = below::told();
        Ok(())
    }

    /// The handle the routes of the layer named `layer` act through for `caller`, the human as
    /// `None`, launching on the daemon's agents: what a layer's test writes and reads with.
    ///
    /// # Errors
    ///
    /// The store wasn't opened with a layer of that name.
    pub fn try_acting(
        &self,
        layer: &'static str,
        caller: Option<AgentId>,
    ) -> Result<ActingCore, Failed> {
        Ok(self
            .route_core(layer)?
            .acting_for(&crate::testing::caller(caller)))
    }

    /// Runs the hooks of `layers` at start, as the daemon does before it takes any command, their
    /// mail handed to the daemon's agents: a hook that fails is logged, and keeps nothing it
    /// wrote.
    ///
    /// # Errors
    ///
    /// A layer the store wasn't opened with.
    pub fn try_start_hooks(&self, layers: &[crate::layer::Layer]) -> Result<(), Failed> {
        self.runtime
            .block_on(crate::layer::at_start(
                &self.shared.store,
                layers,
                self.shared.agents.as_ref(),
            ))
            .map_err(Failed::from)
    }

    /// The handle the layer named `layer` writes through as the system, as its hooks do.
    ///
    /// # Errors
    ///
    /// The store wasn't opened with a layer of that name.
    pub fn try_system(&self, layer: &'static str) -> Result<WorkCore, Failed> {
        let owner = self.owner(layer)?;
        Ok(
            WorkCore::new(self.shared.store.clone(), owner, layer, self.launcher())
                .with_plugins(Arc::clone(&self.shared.plugins)),
        )
    }

    /// Has `config.toml` give each of `plugins`, by name, the pages it makes.
    pub fn give_pages(&self, plugins: &[(&str, &[&str])]) {
        let named = plugins.iter().map(|(name, pages)| {
            let plugin = bazhen_config::config::NamedPlugin {
                folder: None,
                pages: pages.iter().map(|&page| page.to_owned()).collect(),
            };
            ((*name).to_owned(), Ok(plugin))
        });
        let plugins = bazhen_config::config::NamedPlugins {
            named: named.collect(),
            ..Default::default()
        };
        self.shared.live.replace(crate::in_force::InForce {
            plugins,
            ..Default::default()
        });
    }

    /// Confirms the plugin `name` from a phone, as it is in its folder now, or stops it where it isn't
    /// `to_run`.
    ///
    /// # Errors
    ///
    /// Why it isn't.
    pub fn try_decide(&self, name: &str, to_run: bool) -> Result<(), Failed> {
        let (store, plugins, name) = (&self.shared.store, &self.shared.plugins, name.to_owned());
        self.runtime.block_on(async {
            let phone = bazhen_store::NewDevice {
                name: "Phone".to_owned(),
                public_key: super::a_key(),
                origin: "https://h".to_owned(),
            };
            let paired = store.run(move |store| store.pair_device(&phone)).await??;
            let phone = paired.device_id;
            if !to_run {
                return Ok(plugins.stop(store, name, phone).await?);
            }
            let shown = plugins.offer(store, name.clone()).await?.fingerprint;
            Ok(plugins.confirm(store, name, shown, phone).await?)
        })
    }

    /// The handle the routes of the layer named `layer` are given, which reads the daemon's
    /// config folder: what a layer's test calls its routes with.
    ///
    /// # Errors
    ///
    /// The store wasn't opened with a layer of that name.
    pub fn try_route_core(&self, layer: &'static str) -> Result<RouteCore, Failed> {
        self.route_core(layer)
    }

    /// The handle the routes of the layer named `layer` are given on a daemon over the same
    /// store that runs no agents, as one with no terminals does.
    ///
    /// # Errors
    ///
    /// The store wasn't opened with a layer of that name.
    pub fn try_unserved_route_core(&self, layer: &'static str) -> Result<RouteCore, Failed> {
        let owner = self.owner(layer)?;
        Ok(RouteCore::new(
            self.shared.store.clone(),
            owner,
            layer,
            crate::layer::Launcher::default(),
            std::sync::Arc::from(self.config().as_path()),
        ))
    }

    fn route_core(&self, layer: &'static str) -> Result<RouteCore, Failed> {
        let owner = self.owner(layer)?;
        Ok(RouteCore::new(
            self.shared.store.clone(),
            owner,
            layer,
            self.launcher(),
            std::sync::Arc::from(self.config().as_path()),
        ))
    }

    fn owner(&self, layer: &str) -> Result<bazhen_store::Owner, Failed> {
        self.shared
            .store
            .owner(layer)
            .ok_or_else(|| Failed::from(format!("the store has no layer {layer}")))
    }

    fn launcher(&self) -> Launcher {
        let launcher = Launcher::default();
        if let Some(agents) = &self.shared.agents {
            launcher.get_or_init(|| Arc::clone(agents));
        }
        launcher
            .plugins
            .get_or_init(|| Arc::clone(&self.shared.plugins));
        launcher
    }

    /// Sends `body` to `to` under `key`, as `caller`, and waits for any push it starts; answers
    /// the status and the JSON answered, or null where it wasn't JSON.
    ///
    /// # Errors
    ///
    /// Reading the answer's body.
    pub fn try_send(
        &self,
        caller: Option<&AgentId>,
        to: &AgentId,
        key: &str,
        body: &str,
    ) -> Result<(u16, Value), Failed> {
        let sent = self.try_send_to(caller, to.as_str(), key, body)?;
        self.settle();
        Ok(sent)
    }

    /// Sends `body` to the agent the path `to` names, under `key`, as `caller`, and hands it
    /// over, leaving any push it starts under way; answers as `try_send` does.
    ///
    /// # Errors
    ///
    /// Reading the answer's body.
    pub fn try_send_to(
        &self,
        caller: Option<&AgentId>,
        to: &str,
        key: &str,
        body: &str,
    ) -> Result<(u16, Value), Failed> {
        let request = json!({ "idempotencyKey": key, "body": body }).to_string();
        let caller = axum::Extension(crate::testing::caller(caller.cloned()));
        let response = self.runtime.block_on(crate::away::send_message(
            State(self.shared.for_away.clone()),
            PathId(to.to_owned()),
            caller,
            Bytes::from(request),
        ));
        self.away.deliver_handed();
        let status = response.status().as_u16();
        let bytes = self
            .runtime
            .block_on(axum::body::to_bytes(response.into_body(), 1 << 20))?;
        Ok((
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        ))
    }

    /// The socket's router, the routes of `layers` mounted beside the core's and opened to agents
    /// as the daemon opens them. Served, their handles launch and mail through the daemon's
    /// agents; unserved, through none, as on a daemon that runs no terminals.
    ///
    /// # Errors
    ///
    /// The layers' routes unbuilt.
    pub fn try_socket_router(
        &self,
        layers: &[crate::layer::Layer],
        served: bool,
    ) -> Result<axum::Router, Failed> {
        let launcher = if served {
            self.launcher()
        } else {
            Launcher::default()
        };
        let config = self.config();
        let (layered_routes, open) =
            crate::layer::routes(&self.shared.store, layers, &launcher, &config)?;
        let views = crate::views::Views::of(&self.shared.store, layers)?;
        Ok(crate::routes::socket_router_with(
            self.shared.clone().with_agent_open(open).with_views(views),
            layered_routes,
        ))
    }

    /// Where the routes of `layers` judge the edge's corpus otherwise than the edge: each case
    /// `cargo xtask schema` wrote of a message in `routes`, each a message and the path it is
    /// posted to, that `judged` keeps, sent to its route over the socket as the human, that the
    /// route refuses as invalid where the edge takes it, or takes where the edge refuses it; and
    /// each message of which the corpus holds no case the edge takes, or none it refuses. None,
    /// when they agree.
    ///
    /// # Errors
    ///
    /// The corpus unread, which the schema's xtask writes, or the layers' routes unbuilt.
    pub fn try_edge_disagreements(
        &self,
        layers: &[crate::layer::Layer],
        routes: &[(&str, &str)],
        judged: impl Fn(&Value) -> bool,
    ) -> Result<Vec<String>, Failed> {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let corpus = root.join("target/protocol-shadow/corpus.json");
        let text = std::fs::read_to_string(&corpus).map_err(|err| {
            format!(
                "{}: {err}; `scripts/xtask.sh xtask schema` writes it",
                corpus.display()
            )
        })?;
        let cases: Vec<Value> = serde_json::from_str(&text)?;
        let service = self.try_socket_router(layers, true)?;
        let mut found = Vec::new();
        let mut counts: std::collections::BTreeMap<&str, (usize, usize)> = routes
            .iter()
            .map(|(message, _)| (*message, (0, 0)))
            .collect();
        for case in &cases {
            let message = case["schema"].as_str().unwrap_or_default();
            let Some((_, path)) = routes.iter().find(|(m, _)| *m == message) else {
                continue;
            };
            if !judged(case) {
                continue;
            }
            let edge = |side: &str| {
                case.get("edge")
                    .and_then(|edge| edge.get(side))
                    .is_some_and(|value| !value.is_null())
            };
            let edge_refuses = match (edge("taken"), edge("refused")) {
                (false, false) => continue,
                (_, refused) => refused,
            };
            if let Some(count) = counts.get_mut(message) {
                if edge_refuses {
                    count.1 += 1;
                } else {
                    count.0 += 1;
                }
            }
            let body = case["body"].as_str().unwrap_or_default();
            let request = axum::http::Request::builder()
                .method(axum::http::Method::POST)
                .uri(*path)
                .header("content-type", "application/json")
                .body(axum::body::Body::from(body.to_owned()))?;
            let response = self
                .runtime
                .block_on(tower::ServiceExt::oneshot(service.clone(), request))?;
            let status = response.status().as_u16();
            let bytes = self
                .runtime
                .block_on(axum::body::to_bytes(response.into_body(), 1 << 20))?;
            let answer: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
            let route_refuses = matches!(status, 400 | 413)
                && answer.get("error").and_then(Value::as_str) == Some("invalid_request");
            if route_refuses != edge_refuses {
                let edge = if edge_refuses { "refuses" } else { "takes" };
                found.push(format!(
                    "{message}{} ({}): the edge {edge} {body}, and {path} answers {status} {answer}",
                    case["path"].as_str().unwrap_or_default(),
                    case["kind"].as_str().unwrap_or_default(),
                ));
            }
        }
        for (message, (taken, refused)) in counts {
            if taken == 0 || refused == 0 {
                found.push(format!(
                    "the corpus holds {taken} cases of {message} the edge takes and {refused} it \
                     refuses; each route needs both"
                ));
            }
        }
        Ok(found)
    }

    /// Answers `request`, as `POST /v1/waits` does over the socket, for `caller`, the human's as
    /// `None`: its status and body.
    ///
    /// # Errors
    ///
    /// Reading the answer's body.
    pub fn try_wait(
        &self,
        caller: Option<&AgentId>,
        request: &Value,
    ) -> Result<(u16, Value), Failed> {
        let request = request.to_string();
        let response = self.runtime.block_on(crate::waits::condition::wait(
            State(self.shared.clone()),
            axum::Extension(crate::waits::On::Socket),
            axum::Extension(crate::testing::caller(caller.cloned())),
            None,
            None,
            Bytes::from(request),
        ));
        let status = response.status().as_u16();
        let bytes = self
            .runtime
            .block_on(axum::body::to_bytes(response.into_body(), 1 << 20))?;
        Ok((
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        ))
    }
}

/// The routes' state over what `away` shares, the same parts, not copies of them.
fn over(away: &Computer) -> Shared {
    let below = &away.shared;
    let mut shared = Shared::new(&"f".repeat(64), below.stop.clone(), below.store.clone());
    shared.for_away.for_agents = below.for_agents.clone();
    shared.for_away.lines = below.lines.clone();
    shared.for_away.host = Arc::clone(&below.host);
    shared
}
