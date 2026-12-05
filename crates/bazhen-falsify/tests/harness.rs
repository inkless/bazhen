//! The rail's `--harness`, started as `scripts/xtask.sh` starts it, naming a root that holds
//! nothing, with nothing on PATH: it lists falsify's own files, and runs nothing to do it.

use std::error::Error;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

type Result<T, E = Box<dyn Error>> = std::result::Result<T, E>;

#[test]
fn lists_its_own_files_and_the_scripts_it_runs_with_nothing_on_path() -> Result<()> {
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("falsify-harness");
    if root.exists() {
        fs::remove_dir_all(&root)?;
    }
    let bin = root.join("bin");
    fs::create_dir_all(&bin)?;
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
            "crates/bazhen-falsify/\ncrates/bazhen-host-guard/\ncrates/bazhen-pid/\n\
             crates/bazhen-rails/\nscripts/falsify-read.ts\nscripts/falsify-reporter.ts\n\
             scripts/falsify-serve.ts\nscripts/is-main.ts\n\
             scripts/standards-corpus-cases.ts\nscripts/test-calls.ts\nscripts/xtask.sh\n"
                .to_owned()
        )
    );
    Ok(())
}
