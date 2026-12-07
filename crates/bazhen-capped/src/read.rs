//! What a run reads of its processes and their memory: `/proc`, a cgroup's counters and the
//! journal. Each parser takes text already read, so its tests need no process.

/// What a process with an empty name, or one that can't be read, is named: it still counts.
pub const UNNAMED: &str = "?";

/// systemd's id for a unit's OOM kill. Its text is reworded between releases (systemd 259 has
/// "The kernel OOM killer killed some processes in this unit."); the id is not.
const UNIT_OOM_MESSAGE_ID: &str = "fe6faa94e7774663a0da52717891d8ef";

fn or_unnamed(name: &str) -> String {
    if name.trim().is_empty() {
        UNNAMED.to_owned()
    } else {
        name.to_owned()
    }
}

/// The value of the first `<key> <n>` line, or 0: a `memory.stat` or `memory.events` counter.
fn counter(text: &str, key: &str) -> u64 {
    text.lines()
        .find_map(|line| line.strip_prefix(key)?.strip_prefix(' ')?.parse().ok())
        .unwrap_or(0)
}

/// The bytes a `memory.stat` counts as anonymous.
#[must_use]
pub fn stat_anon(text: &str) -> u64 {
    counter(text, "anon")
}

/// The kills a `memory.events` counts.
#[must_use]
pub fn oom_kills(text: &str) -> u64 {
    counter(text, "oom_kill")
}

/// The KiB of a `/proc/<pid>/status` or `smaps_rollup` field, `<field>:<blanks><n> kB`, or 0.
fn kib(text: &str, field: &str) -> u64 {
    text.lines()
        .find_map(|line| {
            let value = line.strip_prefix(field)?.strip_prefix(':')?;
            let trimmed = value.trim_start_matches([' ', '\t']);
            if trimmed.len() == value.len() {
                return None;
            }
            let value = trimmed.strip_suffix(" kB")?;
            if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            value.parse().ok()
        })
        .unwrap_or(0)
}

/// A `/proc/<pid>/status`'s own anonymous memory in bytes, resident and swapped out. Shared memory
/// is left to `smaps_shmem`: counted here, it would count once for every process that maps it. A
/// sum past `u64` reads as `u64::MAX`, which is past any cap.
#[must_use]
pub fn status_anon(text: &str) -> u64 {
    kib(text, "RssAnon")
        .saturating_add(kib(text, "VmSwap"))
        .saturating_mul(1024)
}

/// The shared memory a `/proc/<pid>/status` maps, resident, in bytes: all of it, which only
/// `smaps_rollup` apportions among the processes that map it.
#[must_use]
pub fn status_shmem(text: &str) -> u64 {
    kib(text, "RssShmem").saturating_mul(1024)
}

/// A `/proc/<pid>/smaps_rollup`'s share of the shared memory it maps, in bytes.
#[must_use]
pub fn smaps_shmem(text: &str) -> u64 {
    kib(text, "Pss_Shmem").saturating_mul(1024)
}

/// A `/proc/<pid>/stat`'s fields after the command, whose parens may hold spaces and parens.
fn stat_fields(text: &str) -> impl Iterator<Item = &str> {
    let after = text
        .rfind(')')
        .and_then(|at| text.get(at + 2..))
        .unwrap_or_default();
    after.split(' ')
}

/// Whether a `/proc/<pid>/stat` is a live process in group `pgid`; one whose every thread has
/// exited holds nothing.
#[must_use]
pub fn stat_in_group(text: &str, pgid: u32) -> bool {
    let group = stat_fields(text).nth(2).and_then(|g| g.parse::<u32>().ok());
    group == Some(pgid) && !bazhen_pid::stat::has_ended(text.as_bytes())
}

/// A `/proc/<pid>/stat`'s command name: what lies between its first paren and its last.
#[must_use]
pub fn stat_comm(text: &str) -> String {
    let name = match (text.find('('), text.rfind(')')) {
        (Some(open), Some(close)) => text.get(open + 1..close).unwrap_or_default(),
        _ => "",
    };
    or_unnamed(name)
}

/// The OOM kills systemd logged for a unit, in `journalctl -o json`'s one entry a line.
#[must_use]
pub fn journal_kills(text: &str) -> usize {
    text.lines()
        .filter(|line| {
            serde_json::from_str::<serde_json::Value>(line).is_ok_and(|entry| {
                entry.get("MESSAGE_ID").and_then(serde_json::Value::as_str)
                    == Some(UNIT_OOM_MESSAGE_ID)
            })
        })
        .count()
}

/// journalctl's arguments for the OOM kills systemd logged for `unit` since `since` (seconds since
/// the epoch), matched by id in the journal and printed as the id alone, so the output stays a line
/// an entry however much the unit logged.
#[must_use]
pub fn journal_args(unit: &str, since: u64) -> Vec<String> {
    [
        "--user",
        "-u",
        unit,
        &format!("MESSAGE_ID={UNIT_OOM_MESSAGE_ID}"),
        &format!("--since=@{since}"),
        "-o",
        "json",
        "--output-fields=MESSAGE_ID",
        "--no-pager",
    ]
    .map(str::to_owned)
    .to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_cgroups_anonymous_bytes_and_its_kills() {
        assert_eq!(stat_anon("file 900\nanon 1234\nanon_thp 0\n"), 1234);
        assert_eq!(oom_kills("low 0\nhigh 0\nmax 3\noom 1\noom_kill 2\n"), 2);
    }

    #[test]
    fn counts_the_oom_kills_systemd_logged_for_a_scope_by_their_message_id_in_any_wording() {
        let oom = UNIT_OOM_MESSAGE_ID;
        let entry = |id: Option<&str>, message: &str| match id {
            Some(id) => serde_json::json!({ "MESSAGE_ID": id, "MESSAGE": message }).to_string(),
            None => serde_json::json!({ "MESSAGE": message }).to_string(),
        };
        let log = [
            entry(None, "Started bazhen-capped-1-1.scope - /usr/bin/node."),
            entry(Some(oom), "bazhen-capped-1-1.scope: A process of this unit has been killed by the OOM killer."),
            entry(Some(oom), "bazhen-capped-1-1.scope: The kernel OOM killer killed some processes in this unit."),
            entry(Some(oom), "bazhen-capped-1-1.scope: The kernel OOM killer killed some processes in this unit."),
            entry(Some("ae8f7b866b0347b9af31fe1c80b127c0"), "bazhen-capped-1-1.scope: Consumed 1.2s CPU time."),
            entry(None, "a process said: killed by the OOM killer"),
            serde_json::json!({ "MESSAGE_ID": [oom] }).to_string(),
            "-- No entries --".to_owned(),
            format!("{{\"MESSAGE_ID\":\"{oom}"),
            "null".to_owned(),
            String::new(),
        ]
        .join("\n");
        assert_eq!(journal_kills(&log), 3);
    }

    #[test]
    fn asks_the_journal_for_a_units_oom_kills_alone_as_one_id_a_line() {
        let args = journal_args("bazhen-capped-1-1.scope", 5);
        let head = [
            "--user",
            "-u",
            "bazhen-capped-1-1.scope",
            "MESSAGE_ID=fe6faa94e7774663a0da52717891d8ef",
            "--since=@5",
        ];
        assert_eq!(args.get(..5), Some(head.map(str::to_owned).as_slice()));
        for word in ["-o", "json", "--output-fields=MESSAGE_ID"] {
            assert!(args.iter().any(|a| a == word), "{word}");
        }
    }

    #[test]
    fn counts_a_live_process_in_a_group_past_a_command_with_parens_and_no_zombie_or_other_group() {
        assert!(stat_in_group("10 (a (b) 42) S 1 42 42 0 -1", 42));
        assert!(!stat_in_group(
            "11 (sh) Z 1 42 42 0 -1 0 0 0 0 0 0 0 0 0 20 0 1 0 7",
            42
        ));
        assert!(!stat_in_group("12 (sh) S 42 43 43 0 -1", 42));
    }

    /// A first thread's state shows for the whole process: a `Z` whose other threads run, or whose
    /// count can't be read, is still in its group and takes the group's SIGKILL.
    #[test]
    fn counts_a_member_whose_first_thread_has_exited_while_others_run() {
        let line = |state: &str, threads: &str| {
            format!("11 (sh) {state} 1 42 42 0 -1 0 0 0 0 0 0 0 0 0 20 0 {threads} 0 7")
        };
        assert_eq!(
            [
                stat_in_group(&line("Z", "3"), 42),
                stat_in_group(&line("Z", "1"), 42),
                stat_in_group(&line("X", "3"), 42),
                stat_in_group("11 (sh) Z 1 42 42 0 -1", 42),
            ],
            [true, false, false, true]
        );
    }

    #[test]
    fn names_a_process_past_a_command_with_parens_or_as_unnamed_when_empty() {
        assert_eq!(stat_comm("10 (a (b) 42) S 1 42 42 0 -1"), "a (b) 42");
        assert_eq!(stat_comm("10 () S 1 42 42 0 -1"), UNNAMED);
    }

    #[test]
    fn reads_a_processs_own_anonymous_memory_and_its_share_of_shared_memory() {
        let status = "VmRSS:\t 900 kB\nRssAnon:\t 300 kB\nRssFile:\t 600 kB\nRssShmem:\t 20 kB\nVmSwap:\t 5 kB\n";
        assert_eq!(status_anon(status), 305 * 1024);
        assert_eq!(status_shmem(status), 20 * 1024);
        let rollup = "Rss:\t 1000 kB\nPss:\t 400 kB\nPss_Anon:\t 100 kB\nPss_Shmem:\t 75 kB\n";
        assert_eq!(smaps_shmem(rollup), 75 * 1024);
    }

    /// The fuzzer's crash: kB counts whose bytes, or whose sum, pass `u64` read as past any cap.
    #[test]
    fn reads_memory_past_u64_as_the_most_there_is() {
        let status = "RssAnon:\t 3009999999949996140 kB\nVmSwap:\t 18446744073709551615 kB\n";
        let rollup = "Pss_Shmem:\t 18446744073709551615 kB\n";
        assert_eq!(
            (status_anon(status), smaps_shmem(rollup)),
            (u64::MAX, u64::MAX)
        );
    }
}
