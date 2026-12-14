fn main() -> std::process::ExitCode {
    // Before the spec is read, so a panic reading it reaches the daemon, which reads stderr until
    // `ready`, without its message.
    bazhen_panic::log_panics(bazhen_panic::Also::Stderr);
    bazhen_holder::start::run()
}
