//! Each view the test daemon serves, read as the human's app reads it and as an agent would: so a
//! test of the layers the daemon ships sees that none of their views reaches an agent.

use std::os::fd::AsFd as _;
use std::os::unix::net::UnixStream;

use axum::body::Body;
use axum::http::Request;
use bazhen_peer::Peer;
use rustix::process::Pid;
use tower::ServiceExt as _;

use super::{Daemon, Failed, try_runtime};
use crate::layer::Layer;
use crate::peer::{PeerSocket, Peers, READ, UNPROBED};

/// The token `try_views_read` has the agent `to` present.
const TOKEN: &str = "vvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvv";

/// What a GET of a view answers an agent and the human.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViewRead {
    /// The GET's path, its args included.
    pub path: String,
    /// The status answered the agent `to`, presenting its token on the socket.
    pub agent: u16,
    /// The status answered the human.
    pub human: u16,
}

impl Daemon {
    /// A GET of each view the daemon serves with `layers`' beside the core's, `args` after the
    /// name of each view they name, as the agent `to` and the human are answered it. The agent
    /// presents its token on the socket from a process under no terminal of an agent's: a token
    /// this records for `to` in the store, over the one it had.
    ///
    /// # Errors
    ///
    /// A layer's views refused, the token unrecorded, or an answer unread.
    pub fn try_views_read(
        &self,
        layers: &[Layer],
        args: &[(&str, String)],
    ) -> Result<Vec<ViewRead>, Failed> {
        let runtime = try_runtime()?;
        let to = self.to.as_str().to_owned();
        let hash = crate::tokens::hash_of(TOKEN);
        runtime.block_on(self.store().run(move |store| {
            store.write(|w| {
                w.connection().execute(
                    "UPDATE agent_sessions SET token_hash = ?1 WHERE id = ?2",
                    (hash, to),
                )
            })
        }))??;
        let views = crate::views::Views::of(&self.shared.store, layers)?;
        let paths: Vec<String> = views
            .names()
            .into_iter()
            .map(|name| {
                let args = args.iter().find(|(view, _)| *view == name);
                format!(
                    "/v1/views/{name}{}",
                    args.map_or("", |(_, args)| args.as_str())
                )
            })
            .collect();
        let mut shared = self.shared.clone().with_views(views);
        shared.peers = Peers::with(READ, |_, _| {
            let pid = |raw| Pid::from_raw(raw).ok_or(bazhen_peer::Refused::Endless);
            Ok(Peer::unmarked(pid(500)?, vec![pid(1)?]))
        })
        .with_probes(UNPROBED);
        let router = crate::routes::socket_router_with(shared, crate::layer::Routes::default());
        let status = |path: &str, agent: bool| -> Result<u16, Failed> {
            let mut request = Request::builder().method("GET").uri(path);
            if agent {
                request = request.header("bazhen-agent-token", TOKEN);
            }
            let mut request = request.body(Body::empty())?;
            let (ours, _theirs) = UnixStream::pair()?;
            if agent {
                request
                    .extensions_mut()
                    .insert(PeerSocket::accepted_now(ours.as_fd()));
            }
            let response = runtime.block_on(router.clone().oneshot(request))?;
            Ok(response.status().as_u16())
        };
        paths
            .into_iter()
            .map(|path| {
                Ok(ViewRead {
                    agent: status(&path, true)?,
                    human: status(&path, false)?,
                    path,
                })
            })
            .collect()
    }
}
