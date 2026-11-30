#![no_main]

use bazhen_capped::{
    journal_kills, oom_kills, parse_ps, ps_group_names, smaps_shmem, stat_anon, stat_comm,
    stat_in_group, status_anon, status_shmem, tree_rows,
};
use libfuzzer_sys::fuzz_target;

// Any text, as a cgroup's counters, a process's `/proc` files, `ps` or the journal could hold it
// once a program names itself: no reader may panic, and what precedes the last `)` of a stat never
// changes whether it is in a group, as a name in front of it can't.
fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    let _ = (
        stat_anon(&text),
        oom_kills(&text),
        status_anon(&text),
        status_shmem(&text),
    );
    let _ = (
        smaps_shmem(&text),
        journal_kills(&text),
        ps_group_names(&text, 42),
    );
    let rows = parse_ps(&text);
    if let Some(root) = rows.first() {
        assert!(tree_rows(&rows, root.pid).len() <= rows.len());
    }
    let grouped = stat_in_group(&text, 42);
    let named = format!("1 (any) name{text}");
    if text.contains(')') {
        assert_eq!(stat_in_group(&named, 42), grouped);
    }
    assert!(!stat_comm(&text).is_empty());
});
