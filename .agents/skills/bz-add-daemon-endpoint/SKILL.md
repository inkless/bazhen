---
name: bz-add-daemon-endpoint
description: Adds or changes a Bazhen daemon endpoint under /v1 and its protocol message, from the Rust type in crates/bazhen-protocol through make schema to the axum route in crates/bazhen-daemon, its caller checks, its errors and its tests. Use when changing Bazhen's source in this repository to add, extend or change an API route. Not for adding a crate (bz-add-rust-crate), and not for operating a running Bazhen through its CLI.
---

# Add a daemon endpoint

**Gate: the protocol change is additive.** Within `/v1`, add optional fields and new messages.
Never rename, remove or tighten anything that has shipped: every client on `/v1` reads it.

`POST /v1/shells/{id}/rename` is the exemplar each step points at: its message is
`RenameShellRequest` in `crates/bazhen-protocol/src/shells.rs`, and its route is `rename` in
`crates/bazhen-daemon/src/shell_routes.rs`.

## Steps

1. **The message type,** in the `crates/bazhen-protocol/src/` module of its noun. Hand-written
   serde, camelCase on the wire, a `schemars` attribute where the published schema needs more than
   the Rust type says (`docs/standards/rust.md` § Protocol types). A new field on a shipped
   message is optional. A request the daemon reads from a client gets an `EdgeCheck` in
   `crates/bazhen-protocol/src/edge.rs`, holding it to every rule past its shape (lengths in code
   points, trimming, no control characters), with its tests beside the others there; give it a
   line in `verdict` in `crates/bazhen-protocol/src/schema.rs` and in
   `crates/bazhen-protocol/fuzz/fuzz_targets/edge.rs`.
2. **Register it and give it examples.** Add the type to `schema::add_messages` in
   `crates/bazhen-protocol/src/schema.rs`, and to `MESSAGES` in
   `crates/bazhen-protocol/examples/emit_api_fixtures.rs` and
   `crates/bazhen-protocol/tests/fixtures.rs` (`at_edge` and `round_trips_at_edge` for a request
   with an edge check). Write its file of inputs in `crates/bazhen-protocol/examples/api_inputs/`,
   as `crates/bazhen-protocol/examples/api_inputs/RenameShellRequest.json` is: each example, and
   each again with a field no version defines.
3. **Run `make schema`** and commit everything it writes, in the same commit: the JSON Schema in
   `packages/protocol/schema/`, the web's zod and constants in `packages/protocol/src/gen/`, the
   API fixtures in `packages/protocol/fixtures/api/`, and the list of
   schema files the Rust crates hash, `crates/bazhen-protocol/src/id/files.rs`. Its check fails on any
   place of the schema no example holds and names it: add the example and run it again. Review the
   diff of `packages/protocol/fixtures/api/`; a changed `parsed` changes what a wire reads as. A
   change the schema can't show, such as a new rule in an `EdgeCheck` or what the daemon does with
   a message, bumps `REVISION` in `crates/bazhen-protocol/src/semantics.rs` with its `REASON`.
4. **The handler,** in the module of its noun under `crates/bazhen-daemon/src/`, under
   `crates/bazhen-agents/src/` for agents, their hooks and mail, and what waits for the human, or
   under `crates/bazhen-away/src/` for the messages between the agents of two computers
   (`shell_routes.rs`, `agent_routes.rs`, `task_verbs.rs`, `paired.rs` and the like). It takes
   `State(shared): State<Shared>`, its `Path` and the body as `Bytes`, reads the body as the
   request (`parsed`, then `checked`, in `crates/bazhen-daemon/src/shell_routes.rs`), and hands it
   to the domain, which owns the store writes and the terminals. Anything that blocks runs off the
   runtime (`docs/standards/rust.md` § Async and the daemon). It answers with the response type
   from `bazhen-protocol`, as `axum::Json`, never a `serde_json::Value` built by hand.
5. **Route it,** once, in `core_routes` in `crates/bazhen-daemon/src/routes.rs`, its path
   without the `/v1` prefix: `.both` serves it on the Unix socket and over HTTP. Only a route
   whose point is to be on one listener is `.socket_only` or `.http_only`, with a comment saying
   why, and goes in the list that
   `serves_every_core_route_on_both_listeners_but_those_named_one_s_alone` pins. A path no route
   serves answers 404 through `unrouted`. A route that takes more than axum's default body, or
   should take less, says so with `DefaultBodyLimit`, as the shell report routes do. Add the
   message and a path to `ROUTES` in `crates/bazhen-daemon/src/routes/edge.rs`, so the route is
   held to refuse exactly what its edge check refuses, case by case over the corpus
   `make schema` writes.
6. **Say who may call it,** in `crates/bazhen-daemon/src/callers.rs`. A route is the human's
   unless `AGENT_OPEN` lists its method and path. If agents must not use it, add it to
   `HUMANS_ONLY` with what an agent is told it can't do. A layer's route is opened to agents by
   its layer's `agent_open` instead, which the daemon checks at start, and each route lets an
   agent through only if it is one opened to agents. The socket's `guard` reads who called from
   the peer's process (`crates/bazhen-access/src/peer.rs`) and the agent's token; over HTTP the
   Host and Origin allowlists (`crates/bazhen-access/src/guard.rs`), the pairing gate
   (`paired::gate` in `crates/bazhen-daemon/src/paired.rs`) and `http_guard` come first. A handler
   that needs the caller reads it from the `Caller` extension through `callers::caller_of`, and
   one that needs the paired device reads `Viewer`.
7. **Errors.** The domain's failures are a `thiserror` enum, one variant per kind a client tells
   apart (`ShellError` in `crates/bazhen-terminals/src/shells.rs`). The route maps each variant to a
   status and an `ErrorCode` in one function (`refusal` in
   `crates/bazhen-daemon/src/shell_routes.rs`) and answers through `routes::fail`, the protocol's
   one error shape. A failure nothing expects goes to `routes::internal`, which logs it and tells
   the client nothing. Text from outside the daemon (a harness's stderr, a holder's error) passes
   through `failure::detail` or `failure_detail` in `crates/bazhen-terminals/src/failure.rs` before an
   answer or the store carries it, which redacts secrets and caps its length.
8. **Rust tests,** each failing first (`bz-write-rust-test`): the body's reading in the handler
   module's `mod tests` (as `takes_a_name_trimmed_and_refuses_one_a_client_couldnt_show` in
   `crates/bazhen-daemon/src/shell_routes.rs`), the domain's behaviour beside the domain, and the
   caller rule in `crates/bazhen-daemon/src/callers.rs`' tests if it is new. Run
   `make test-rust ARGS='<name>'`.
9. **Black-box tests** in `crates/bazhen-daemon-bin/tests/api`, through the built daemon: success, a
   malformed body, and each expected failure, with `Daemon::call` from its `support` (exemplar:
   `crates/bazhen-daemon-bin/tests/api/budget.rs`, which reads a route's status, and a refusal's, over
   the socket). They start real holders, so they run only through `make test-real ARGS=rust`,
   never on the host. The example's rename route has none yet: its cover is the Rust tests of
   step 8. If the web client calls the route, it imports the type from `@bazhen/protocol/web`, and
   an e2e test in `tests/e2e` covers it (`make test-real ARGS=e2e`).
10. Run `make check`. Before pushing, run `make test-real ARGS=falsify` and handle what it reports as in
    `bz-write-rust-test` step 6.

## Checklist

- [ ] The change is additive, and `make schema`'s output is in the same commit.
- [ ] The request is read and edge-checked in the handler, and the route is in `ROUTES`.
- [ ] `AGENT_OPEN` or `HUMANS_ONLY` says who may call it.
- [ ] Each expected failure is a typed variant with its own status and `ErrorCode`.
- [ ] Tests cover success, a malformed request and each expected failure, in the handler's
      and domain's Rust tests and in `crates/bazhen-daemon-bin/tests/api`.

## Gotchas

- **The Host and Origin allowlists are a DNS-rebinding defence,** and the pairing gate keeps an
  unpaired browser out. Both wrap the whole `/v1` nest in `http_router`: never route around them.
- **A route left out of `AGENT_OPEN` refuses agents.** That is the safe default, but an agent's
  own tool that needs the route fails with 403 until it is listed.
- **Never match a failure by its message text.** Map the variant; the text is for people.
- **A route on one listener alone is a decision, not a default.** One on the socket alone isn't
  reachable from the web client, and stop, pairing codes and the hooks stay off HTTP on purpose.
  Never widen a route's reach without saying why.

## Rationalizations

| Thought                                       | Answer                                                                                     |
| --------------------------------------------- | ------------------------------------------------------------------------------------------ |
| "Renaming the field is cleaner"               | It breaks every client on `/v1`. Add the new field, and deprecate the old one in a comment |
| "serde already refuses a bad body"            | serde checks the shape. The edge check holds the rules zod holds the web to                |
| "A `Value` answer is quicker"                 | The response type is what the fixtures and the web's zod are held to                       |
| "The schema can be regenerated later"         | `make check` fails without it, and its hash is what tells a client the daemon changed      |
| "The unit test covers it, skip the api suite" | Only the black-box suite runs the daemon with its holders, its socket and its guards       |
