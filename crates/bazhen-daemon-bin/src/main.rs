mod fits;
mod going_back;
mod put_back;

fn main() -> std::process::ExitCode {
    // To stderr until the log is set up, when `run` sets the hook again to tell the log alone.
    bazhen_panic::log_panics(bazhen_panic::Also::Stderr);
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    // Says what a links script printed that can't be used, for `bazhen tasks links check`.
    if args == ["check-links"] {
        return bazhen_work::check_links();
    }
    // Says which `bazhen` the person's terminals would run, for `bazhen find --login-env`.
    if args == bazhen_config::find::ARGS {
        return bazhen_config::find::run();
    }
    let version = bazhen_daemon::version(env!("CARGO_PKG_VERSION"), option_env!("BAZHEN_COMMIT"));
    // Says whether this build can go on with what is here, for `bazhen restart`.
    if args == ["fits"] {
        return fits::run(&version);
    }
    // Brings back the database from before a newer build changed it, for `bazhen update`.
    match args.as_slice() {
        [verb] if verb == "put-back" => return put_back::run(None),
        [verb, copy] if verb == "put-back" => return put_back::run(Some(copy)),
        // What is lost by going back to that copy, and what stays taken away, for `bazhen rollback`.
        [verb, copy] => {
            if let Some(exit) = going_back::run(verb, copy) {
                return exit;
            }
        }
        _ => {}
    }
    bazhen_daemon::run(&args, &version, &bazhen_daemon_bin::LAYERS)
}
