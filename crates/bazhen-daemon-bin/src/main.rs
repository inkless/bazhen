fn main() -> std::process::ExitCode {
    // To stderr until the log is set up, when `run` sets the hook again to tell the log alone.
    bazhen_panic::log_panics(bazhen_panic::Also::Stderr);
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    bazhen_daemon::run(&args, &bazhen_daemon_bin::LAYERS)
}
