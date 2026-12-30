//! `read_latest <file>`: reads a release's `latest.json` as every installed Bazhen does, and prints the
//! version it names, or says why they would all pass over it.

use std::process::ExitCode;

use bazhen_protocol::latest::Latest;

fn read(path: &str) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|why| format!("{path}: {why}"))?;
    Latest::read(&bytes)
        .map(|latest| latest.version)
        .map_err(|why| format!("{path} {}", why.as_str()))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [path] = args.as_slice() else {
        eprintln!("usage: read_latest <file>");
        return ExitCode::from(2);
    };
    match read(path) {
        Ok(version) => {
            println!("{version}");
            ExitCode::SUCCESS
        }
        Err(why) => {
            eprintln!("{why}");
            ExitCode::FAILURE
        }
    }
}
