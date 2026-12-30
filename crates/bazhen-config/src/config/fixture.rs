//! The config against what the TypeScript daemon made of each case, frozen in
//! packages/protocol/fixtures/config/ when the Rust daemon took over: every case's file and
//! environment, read to the same settings or refused with the same words. A case that sets a LAN
//! listener's key, or reaches the LAN listener, is refused here instead: this daemon serves
//! loopback only. So is a case the TypeScript daemon read to tmux as the default runtime: this
//! daemon runs holders only. A case that limits what agents may launch is refused for its key, which
//! this daemon hasn't, and one that lets plain HTTP in, or says who must pair, for the setting that did. The fixture is
//! never edited: test a change of behaviour in Rust.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use toml::de::{DeTable, DeValue};

use super::{
    Config, EVERY_BROWSER_PAIRS, HTTPS_ONLY, LOOPBACK_ONLY, NOT_A_RUNTIME, OriginsFrom,
    parse_config, resolve_config,
};

/// The fixture, with the notebook's table under its name: the TypeScript daemon called it the
/// bank, in each case's file, in the config it read and in its messages. A path that ends in
/// `bank` is only a value, and stays.
fn fixture() -> Value {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../packages/protocol/fixtures/config/typescript.json");
    let mut fixture: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let file = fixture["file"].as_str().unwrap().to_owned();
    for case in fixture["cases"].as_array_mut().unwrap() {
        case["toml"] = table_renamed(case["toml"].as_str().unwrap()).into();
        let outcome = &mut case["outcome"];
        let error = outcome["error"]
            .as_str()
            .map(|error| error.replace(&format!("{file}: bank"), &format!("{file}: notebook")));
        if let Some(error) = error {
            outcome["error"] = error.into();
        }
        if let Some(config) = outcome["config"].as_object_mut() {
            config.remove("launchLimits");
            config.remove("allowInsecureOrigins");
            config.remove("pairing");
            config.remove("pairingRequired");
            if let Some(path) = config.remove("bank") {
                config.insert("notebook".to_owned(), path);
            }
        }
    }
    fixture
}

/// `toml` with each `bank` that names the table renamed; every other one ends a path.
fn table_renamed(toml: &str) -> String {
    toml.split("bank")
        .enumerate()
        .fold(String::new(), |mut out, (i, part)| {
            if i > 0 {
                out.push_str(if out.ends_with('/') {
                    "bank"
                } else {
                    "notebook"
                });
            }
            out.push_str(part);
            out
        })
}

/// The port the TypeScript daemon served on where none was named.
const TYPESCRIPT_PORT: u16 = 7900;

/// The config as the fixture writes the TypeScript one.
fn as_json(config: &Config) -> Value {
    json!({
        "port": config.port.unwrap_or(TYPESCRIPT_PORT),
        "notebook": config.notebook,
        "loginShell": config.login_shell,
        "envRules": { "deny": config.env_rules.deny, "passthrough": config.env_rules.passthrough },
        "desktopNotifications": config.desktop_notifications,
        "retypeLastCommand": config.retype_last_command,
        "startDeadlineMs": config.start_deadline_ms,
        "maxOpenTerminals": config.max_open_terminals,
        "historyLines": config.history_lines,
        "defaultRuntime": "holder",
        "terminalCaps": {
            "terminal": config.terminal_caps.terminal,
            "total": config.terminal_caps.total,
            "swap": config.terminal_caps.swap,
        },
        "externalOrigins": config.external_origins,
        "externalOriginsFrom": config.external_origins_from.map(OriginsFrom::as_str),
    })
}

/// What this daemon makes of a case: its config, or its message.
fn outcome(file: &str, case: &Value) -> Result<Value, String> {
    let toml = case["toml"].as_str().unwrap();
    let env: BTreeMap<String, String> = serde_json::from_value(case["env"].clone()).unwrap();
    let parsed = parse_config(file, toml.as_bytes()).map_err(|e| e.0)?;
    resolve_config(&parsed, &|name| env.get(name).cloned())
        .map(|config| as_json(&config))
        .map_err(|e| e.0)
}

/// The first of the keys of `[web]` that this daemon refuses which a case's file sets, however the
/// file writes `web`: the daemon refuses them in this order, whatever order the file has them in.
fn refused_web_key(case: &Value) -> Option<&'static str> {
    let toml = case["toml"].as_str().unwrap();
    let (root, _) = DeTable::parse_recoverable(toml);
    let Some(DeValue::Table(web)) = root.get_ref().get("web").map(toml::Spanned::get_ref) else {
        return None;
    };
    ["lan_port", "lan_allow", "allow_insecure_origins", "pairing"]
        .into_iter()
        .find(|key| web.contains_key(*key))
}

/// Whether a case's file limits what agents may launch.
fn limits_launches(case: &Value) -> bool {
    let (root, _) = DeTable::parse_recoverable(case["toml"].as_str().unwrap());
    let Some(DeValue::Table(agents)) = root.get_ref().get("agents").map(toml::Spanned::get_ref)
    else {
        return false;
    };
    ["max_launched", "max_launch_depth"]
        .into_iter()
        .any(|key| agents.contains_key(key))
}

/// The cases whose file limits what agents may launch, counted so that a change to which cases this
/// takes for one shows.
const LIMIT_CASES: usize = 56;

/// The cases the TypeScript daemon read to tmux as the default runtime, counted so that a change
/// to which cases this takes for one shows. `runtime` is read before `web`, so a case that sets a
/// LAN listener's key too is refused for tmux.
const TMUX_CASES: usize = 1;

/// The cases that set a LAN listener's key in `[web]`, counted so that a change to which cases
/// this takes for one shows.
const LAN_KEY_CASES: usize = 107;

/// The cases that let plain HTTP in by a key in `[web]` or by its variable, counted so that a change to which cases
/// this takes for one shows.
const INSECURE_CASES: usize = 22;

/// The cases that say who must pair by a key in `[web]` or by its variable, and are refused for that
/// alone, counted so that a change to which cases this takes for one shows.
const PAIRING_CASES: usize = 30;

#[test]
fn reads_every_case_as_the_typescript_daemon_does() {
    let fixture = fixture();
    let file = fixture["file"].as_str().unwrap();
    let cases = fixture["cases"].as_array().unwrap();
    assert!(cases.len() > 500, "{} cases", cases.len());
    let mut wrong = Vec::new();
    let mut lan_key_cases = 0;
    let mut tmux_cases = 0;
    let mut limit_cases = 0;
    let mut insecure_cases = 0;
    let mut pairing_cases = 0;
    for case in cases {
        let got = outcome(file, case);
        let ts = &case["outcome"];
        let right = if ts["syntax"] == true {
            // A TOML parser's own words differ past what it says the file is, and this daemon
            // names the line before them.
            got.as_ref().is_err_and(|message| {
                message
                    .strip_prefix(&format!("{file}:"))
                    .and_then(|rest| rest.split_once(": Invalid TOML document: "))
                    .is_some_and(|(line, _)| line.parse::<usize>().is_ok())
            })
        } else if limits_launches(case) {
            limit_cases += 1;
            got.as_ref().is_err_and(|message| {
                message.starts_with(&format!("{file}: agents: Unrecognized key"))
            })
        } else if ts["config"]["defaultRuntime"] == "tmux" {
            tmux_cases += 1;
            got == Err(format!("{file}: runtime.default: {NOT_A_RUNTIME}"))
        } else if let Some(key @ "allow_insecure_origins") = refused_web_key(case) {
            insecure_cases += 1;
            got == Err(format!("{file}: web.{key}: {HTTPS_ONLY}"))
        } else if refused_web_key(case) == Some("pairing")
            // The origins are read first, so bad ones are what is said.
            && !ts["error"]
                .as_str()
                .is_some_and(|error| error.contains(": web.external_origins: "))
        {
            pairing_cases += 1;
            got == Err(format!(
                "{file}: web.pairing: {EVERY_BROWSER_PAIRS} Delete this line."
            ))
        } else if let Some(key) = refused_web_key(case).filter(|key| *key != "pairing") {
            lan_key_cases += 1;
            got == Err(format!("{file}: web.{key}: {LOOPBACK_ONLY}"))
        } else if case["lan"] == true {
            got == Err(format!("web.listen: {LOOPBACK_ONLY}"))
        } else if case["env"]["BAZHEN_ALLOW_INSECURE_ORIGINS"]
            .as_str()
            .is_some_and(|set| !set.is_empty())
            // The shell is read first, so a bad one is what is said.
            && !ts["error"]
                .as_str()
                .is_some_and(|error| error.starts_with("BAZHEN_AGENTS_SHELL="))
        {
            insecure_cases += 1;
            got == Err(format!("BAZHEN_ALLOW_INSECURE_ORIGINS: {HTTPS_ONLY}"))
        } else if case["env"]["BAZHEN_PAIRING"]
            .as_str()
            .is_some_and(|set| !set.is_empty())
            // Every other variable is read first, so a bad one is what is said.
            && ts["error"]
                .as_str()
                .is_none_or(|error| error.starts_with("BAZHEN_PAIRING="))
        {
            pairing_cases += 1;
            got == Err(format!("BAZHEN_PAIRING: {EVERY_BROWSER_PAIRS} Unset it."))
        } else if let Some(message) = ts["error"].as_str() {
            // tmux was one of the TypeScript daemon's runtimes, and isn't one here.
            let message = message
                .replace(r#""tmux"|"holder""#, r#""holder""#)
                .replace(", or set web.allow_insecure_origins", "");
            got == Err(message)
        } else {
            got.as_ref() == Ok(&ts["config"])
        };
        if !right {
            wrong.push(format!("{}: got {got:?}, expected {ts}", case["name"]));
        }
    }
    assert!(
        wrong.is_empty(),
        "{} wrong:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
    assert_eq!(
        (
            lan_key_cases,
            tmux_cases,
            limit_cases,
            insecure_cases,
            pairing_cases
        ),
        (
            LAN_KEY_CASES,
            TMUX_CASES,
            LIMIT_CASES,
            INSECURE_CASES,
            PAIRING_CASES
        )
    );
}

#[test]
fn the_fixture_reaches_the_lan_and_the_file_s_syntax() {
    let fixture = fixture();
    let cases = fixture["cases"].as_array().unwrap();
    assert!(cases.iter().any(|c| c["lan"] == true));
    assert!(cases.iter().any(|c| c["outcome"]["syntax"] == true));
}
