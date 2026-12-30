//! `read_latest <file>`: reads a release's `latest.json` as every installed Bazhen does, and prints the
//! version it names, or says why they would all pass over it.

use std::io::Write as _;

use bazhen_protocol::latest::Latest;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args_os()
        .nth(1)
        .ok_or("usage: read_latest <file>")?;
    let latest = Latest::read(&std::fs::read(&path)?)
        .map_err(|why| format!("{} {}", path.display(), why.as_str()))?;
    writeln!(std::io::stdout(), "{}", latest.version)?;
    Ok(())
}
