#![no_main]

use bazhen_capped::{
    children_in, gpgconf_dirs, hides_pids, homedir_arg, journal_kills, oom_kills, owner_above,
    parse_ps, pause_pid, percent_decoded, ps_group_names, smaps_shmem, socket_inode, stat_anon,
    stat_comm, stat_in_group, status_anon, status_shmem, tracer_pid, tree_rows, unix_paths,
    whole_number,
};
use libfuzzer_sys::fuzz_target;

// Any text, as a cgroup's counters, a process's `/proc` files, `ps` or the journal could hold it
// once a program names itself, or `gpgconf`, a `pause.pid`, `/proc/net/unix`, a mount table, a
// thread's children or a command line another process wrote, or the owner a parent capped names: no
// reader may panic, what precedes the last `)` of a stat never changes whether it is in a group, as
// a name in front of it can't, and each reader of a value set around the text reads that value back
// whatever the text holds.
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
    let _ = (pause_pid(&text), unix_paths(&text), gpgconf_dirs(&text));
    let _ = (homedir_arg(&text), socket_inode(&text), tracer_pid(&text));
    let _ = owner_above(&text, 50, |_| Some(1), |_| None, |_| None);
    let _ = hides_pids(&text);
    let listed = children_in(Ok(vec!["1".to_owned()]), |_| Ok(text.to_string()));
    if let Ok(children) = &listed {
        assert!(children.len() <= text.len());
    }
    if !text.contains('%') {
        assert_eq!(
            percent_decoded(&format!("{text}%3a%25")),
            format!("{text}:%")
        );
    }
    if !text.contains('\0') {
        let named = format!("gpg-agent\0--homedir\0{text}\0--daemon");
        assert_eq!(homedir_arg(&named).as_deref(), Some(&*text));
    }
    let digits = whole_number(&text);
    assert!(digits.is_none() || text.bytes().all(|b| b.is_ascii_digit()));
    if let Some(n) = digits {
        assert_eq!(
            tracer_pid(&format!("Name:\tx\nTracerPid:\t{text}\n")),
            Some(n)
        );
        assert_eq!(pause_pid(&format!(" {text}\n")), Some(n).filter(|&n| n > 0));
    }
    let inode = u64::try_from(data.len()).ok();
    assert_eq!(socket_inode(&format!("socket:[{}]", data.len())), inode);
});
