fn main() {
    // The harness shows the hook's stderr to the agent, and its input holds prompts and tool
    // input, so a panic tells where and not what.
    bazhen_panic::log_panics(bazhen_panic::Also::Stderr);
    std::process::exit(bazhen_hook::exit_code());
}
