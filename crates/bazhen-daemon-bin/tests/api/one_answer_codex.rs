//! What the real Codex does with the two commands of a run that is asked for one answer: the listing
//! names the machine's MCP servers and reaches none, and the run is given nothing its user set up
//! but the sign-in and the `AGENTS.md` of its home.

use std::fs;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::time::Duration;

use bazhen_harness::{
    HarnessId, Listing, Output, one_answer_argv, one_answer_listing, one_answer_question,
    read_one_answer,
};
use bazhen_testkit::fake_responses::FakeResponses;
use serde_json::{Value, json};

use crate::support::{Daemon, Ran, Res, ran};

/// Past what a run takes to start and be answered on a loaded runner.
const RUN: Duration = Duration::from_secs(60);

const RULES: &str = "RULES-OF-THIS-RUN: answer in \"two\" lines.";

/// An MCP server over HTTP that never answers, and counts who asked.
struct Server(TcpListener);

impl Server {
    fn start() -> Res<Self> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        listener.set_nonblocking(true)?;
        Ok(Self(listener))
    }

    fn was_reached(&self) -> bool {
        self.0.accept().is_ok()
    }

    /// The config of a machine whose two MCP servers are this one and one that leaves the file
    /// `started` as it starts, as the Codex home `dir`.
    fn on_machine(&self, dir: &Path, started: &Path) -> Res<()> {
        fs::create_dir_all(dir)?;
        let config = format!(
            "[mcp_servers.web]\nurl = \"http://{}/mcp\"\n\
             [mcp_servers.\"lo.cal\"]\ncommand = \"touch\"\nargs = [\"{}\"]\n",
            self.0.local_addr()?,
            started.display()
        );
        Ok(fs::write(dir.join("config.toml"), config)?)
    }
}

/// Runs the command `argv` gives Codex, with `env` over its environment and `input` on its stdin.
fn run(daemon: &Daemon, argv: &[String], env: &Listing, input: &str) -> Res<Ran> {
    let file = daemon.home.join("asked.json");
    fs::write(&file, input)?;
    let mut command = daemon.codex_command(argv.get(1..).ok_or("no arguments")?, &file);
    command.envs(env.env.iter().map(|(name, value)| (name, value)));
    ran(&mut command, RUN, "codex")
}

fn output(ran: &Ran) -> Output {
    Output {
        code: ran.code,
        stdout: ran.stdout.clone(),
        stderr: ran.stderr.clone(),
    }
}

/// A daemon laid out on a fresh home, and the listing whose empty home is that of a machine with
/// `server`: a config of the machine's own is one folder for every test.
fn laid_out(server: &Server) -> Res<(Daemon, Listing, PathBuf)> {
    let daemon = Daemon::unstarted()?;
    let (machine, started) = (daemon.home.join("machine"), daemon.home.join("started"));
    server.on_machine(&machine, &started)?;
    let listing = one_answer_listing(HarnessId::Codex, None, &machine).ok_or("no listing")?;
    Ok((daemon, listing, started))
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn the_listing_before_a_codex_answer_names_each_mcp_server_and_reaches_none() {
    bazhen_test_signal::require_sandbox().unwrap();
    let server = Server::start().unwrap();
    let (daemon, listing, started) = laid_out(&server).unwrap();
    // With a way out it does reach the one over HTTP, or the run without would show nothing.
    let open = Listing {
        argv: listing.argv.clone(),
        env: listing.env[..1].to_vec(),
    };
    let mut seen = Vec::new();
    for listing in [&open, &listing] {
        let ran = run(&daemon, &listing.argv, listing, "").unwrap();
        let listed: Value = serde_json::from_str(&ran.stdout).unwrap_or_default();
        let names: Vec<_> = listed.as_array().into_iter().flatten().collect();
        let names: Vec<_> = names
            .iter()
            .filter_map(|one| one["name"].as_str())
            .collect();
        seen.push((format!("{names:?}"), server.was_reached(), started.exists()));
    }
    let names = r#"["lo.cal", "web"]"#.to_owned();
    assert_eq!(seen, [(names.clone(), true, false), (names, false, false)]);
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn codex_answers_by_the_rules_with_no_server_skill_or_config_of_its_user_and_saves_no_session() {
    bazhen_test_signal::require_sandbox().unwrap();
    let (server, model) = (Server::start().unwrap(), FakeResponses::start().unwrap());
    let (daemon, listing, started) = laid_out(&server).unwrap();
    let home = daemon.codex_dir();
    let skill = home.join("skills/planted");
    fs::create_dir_all(&skill).unwrap();
    fs::write(
        skill.join("SKILL.md"),
        "---\nname: planted\ndescription: PLANTED-SKILL\n---\nNothing.\n",
    )
    .unwrap();
    // The user's own config names the same servers, which would start if it were read.
    server.on_machine(&home, &started).unwrap();
    let listed = run(&daemon, &listing.argv, &listing, "").unwrap();
    let listed = output(&listed);
    let (rules, asked) = (
        RULES,
        json!({ "command": "ls of-this-request" }).to_string(),
    );
    let mut argv =
        one_answer_argv(HarnessId::Codex, None, rules, "a-model", Some(&listed)).unwrap();
    let provider = format!(
        "model_providers.fake={{name=\"fake\",base_url=\"{}/v1\",wire_api=\"responses\"}}",
        model.url()
    );
    let last = argv.len() - 1;
    argv.splice(
        last..last,
        ["-c", &provider, "-c", "model_provider=\"fake\""].map(str::to_owned),
    );
    let none = Listing {
        argv: Vec::new(),
        env: Vec::new(),
    };
    let ran = run(&daemon, &argv, &none, &one_answer_question(&asked)).unwrap();
    let sent = model.requests();
    let answer = read_one_answer(HarnessId::Codex, &output(&ran));
    assert!(answer.is_ok(), "{answer:?}: {ran:?}");
    let [body] = &sent[..] else {
        panic!("it asked the model {} times: {sent:#?}", sent.len());
    };
    let has = |text: &str| body.contains(serde_json::to_string(text).unwrap().trim_matches('"'));
    // What is wrong with it is named, not shown: Codex's own instructions in it are long.
    let mut missing = vec![RULES, &asked];
    missing.retain(|text| !has(text));
    let mut unwanted = vec![
        "PLANTED-SKILL",
        "permissions instructions",
        "environment_context",
    ];
    unwanted.retain(|text| has(text));
    assert_eq!((missing, unwanted), (Vec::new(), Vec::new()));
    let saved = home.join("sessions").exists();
    assert_eq!(
        (server.was_reached(), started.exists(), saved),
        (false, false, false),
        "{ran:?}"
    );
}
