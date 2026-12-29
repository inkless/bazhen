//! Plugins in their folders, as a daemon reads them beside its start and again at a Reload.

use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::time::Duration;

use serde_json::json;

use crate::support::{Daemon, Res, wait_within};

const ABOUT: &str = "api = \"0.1\"\ntitle = \"Tickets\"\n[links]\nrun = \"links.sh\"\n\
                     patterns = [\"https://example.atlassian.net/browse/*\"]\n";

/// Makes `folder` a plugin whose `plugin.toml` is `about`.
fn plugin(folder: &Path, about: &str) -> Res<()> {
    fs::create_dir_all(folder)?;
    fs::write(folder.join("plugin.toml"), about)?;
    let script = folder.join("links.sh");
    fs::write(&script, "#!/bin/sh\n")?;
    Ok(fs::set_permissions(
        &script,
        fs::Permissions::from_mode(0o755),
    )?)
}

/// Holds the `nth` line of the log on the plugin `name`, once it is there, to `words`.
fn says(daemon: &Daemon, name: &str, nth: usize, words: &str) -> Res<()> {
    let begins = format!("the plugin {name}");
    let line = || {
        let log = daemon.log();
        let mut lines = log.lines().filter(|line| line.contains(&begins));
        lines.nth(nth).map(str::to_owned)
    };
    let what = format!("line {nth} on {name} in the log");
    wait_within(&what, Duration::from_secs(10), || Ok(line().is_some()))?;
    let line = line().unwrap_or_default();
    assert!(line.contains(words), "{line}");
    Ok(())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn reads_a_broken_plugin_beside_a_good_one_at_its_start_and_again_at_a_reload() -> Res<()> {
    bazhen_test_signal::require_sandbox()?;
    let mut daemon = Daemon::unstarted()?;
    let plugins = daemon.home.join("config/plugins");
    plugin(&plugins.join("good"), ABOUT)?;
    plugin(&plugins.join("bad"), &format!("{ABOUT}every_minutes = 0\n"))?;
    daemon.restart()?;
    says(
        &daemon,
        "bad",
        0,
        "can't be used: plugin.toml: [links]: its every_minutes is a whole number from 1 \
         to 1440",
    )?;
    says(&daemon, "good", 0, ": \"Tickets\", 2 files in ")?;

    plugin(&plugins.join("bad"), &ABOUT.replace("Tickets", "Mended"))?;
    let url = daemon.url();
    let phone = daemon.pair_browser("Phone", &url)?;
    let shows = [("Origin", url.as_str()), ("authorization", phone.as_str())];
    let reloaded = daemon.browser("POST", "/v1/config/reload", &shows, Some(&json!({})))?;
    assert_eq!(reloaded.status, 200);
    says(&daemon, "bad", 1, ": \"Mended\", 2 files in ")
}
