//! The rail's `--harness`, started as `scripts/xtask.sh` starts it, naming a root whose `node` is a
//! stub that echoes what it was asked to run.

use std::error::Error;
use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::PathBuf;
use std::process::Command;

type Result<T, E = Box<dyn Error>> = std::result::Result<T, E>;

#[test]
fn lists_its_own_files_then_those_the_trees_falsify_lists() -> Result<()> {
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("falsify-harness");
    if root.exists() {
        fs::remove_dir_all(&root)?;
    }
    let bin = root.join("bin");
    fs::create_dir_all(&bin)?;
    let node = bin.join("node");
    fs::write(&node, "#!/bin/sh\necho \"node $*\"\n")?;
    fs::set_permissions(&node, fs::Permissions::from_mode(0o755))?;
    let out = Command::new(env!("CARGO_BIN_EXE_bazhen-falsify"))
        .arg("--harness")
        .env_remove("CARGO_MANIFEST_DIR")
        .env("BAZHEN_RAIL_ROOT", &root)
        .env("PATH", &bin)
        .output()?;
    assert_eq!(
        (out.status.code(), String::from_utf8(out.stdout)?),
        (
            Some(0),
            format!(
                "crates/bazhen-falsify/\ncrates/bazhen-host-guard/\ncrates/bazhen-pid/\n\
                 crates/bazhen-rails/\nscripts/falsify-reporter.ts\nscripts/is-main.ts\n\
                 scripts/test-calls.ts\nscripts/xtask.sh\nnode {}/scripts/falsify.ts --harness\n",
                root.display()
            )
        )
    );
    Ok(())
}
