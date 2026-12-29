//! Runs a test command under a memory cap and a time cap, so a test that runs away dies alone.
//!
//! On Linux a run also sees what its command started that escaped its scope or group: on the host
//! it names each and fails; in a sandbox it starts only under a scope or a capped that owns the PID
//! namespace, and that owner kills each escapee too (`cover`, `escape`).

mod args;
mod caps;
mod cli;
mod cover;
mod emit;
mod escape;
mod first;
mod helper;
mod leaves;
#[cfg(target_os = "macos")]
mod macos;
mod mark;
mod owned;
mod probe;
mod read;
mod report;
mod run;
mod shared;
mod sys;
mod wakeups;

pub use args::{
    COUNTED_KILLS_FLAG, Cap, ENCLOSED_FLAG, Invocation, Kind, OWN_SCOPE_FLAG, TEST_BINARY_CAP,
    Usage, parse_args, parse_duration, parse_size,
};
pub use caps::{
    CAPPED_ENV, Read, capped_scope, cgroup_limit, clamp_memory, fallback_watchdog, is_ancestor,
    read_file, scope_argv, slice_memory, unsplit_scope,
};
pub use cli::{KILLS_ENV, enclosed_here, run};
pub use cover::{
    Cover, Escapes, INITS, Namespace, OWNER_ENV, OWNS_ENV, Owns, children_in, cover, cover_here,
    hides_pids, judge_claim, owner_above,
};
pub use emit::emit_self;
pub use escape::{
    Escapee, Stopped, Stopping, Subreaper, TEST_HOST_MODE_ENV, counts_escapes, counts_escapes_here,
    tracer_pid, whole_number,
};
pub use helper::output;
pub use leaves::{
    IN_SCOPE_FLAG, LEAVES, REFUSED, RUNNER_ROOM, enter_leaves, in_scope_args, split_in_scope,
    tests_memory,
};
pub use mark::{
    EXE_ENV, EXE_FD_FLAG, RUN_ENV, split_exe_fd, start_token, take_exe_fd, take_own_name,
};
pub use owned::{cpu_limit, owned_argv};
pub use probe::{
    RunKind, Verdict, choose_mode, enclosed, judge_probe, probe_systemd, random, unit_name,
};
pub use read::{
    UNNAMED, journal_args, journal_kills, oom_kills, smaps_shmem, stat_anon, stat_comm,
    stat_in_group, status_anon, status_shmem,
};
pub use report::{
    Ended, Mode, Status, exit_status, format_bytes, format_duration, name_counts, report,
};
pub use run::{
    Around, LEFTOVER_SETTLE, RunError, Watch, enclosing_cap, names_of, run_group, run_in,
    run_in_scope,
};
pub use shared::{gpgconf_dirs, homedir_arg, pause_pid, percent_decoded, socket_inode, unix_paths};
