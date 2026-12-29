fn main() -> std::process::ExitCode {
    // Its stderr goes to whoever ran it, an agent among them, so a panic tells where and not what.
    bazhen_panic::log_panics(bazhen_panic::Also::Stderr);
    bazhen::main(&bazhen_client::layout::version(
        env!("CARGO_PKG_VERSION"),
        option_env!("BAZHEN_COMMIT"),
    ))
}
