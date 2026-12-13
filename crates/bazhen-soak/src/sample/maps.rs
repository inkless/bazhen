//! The large blocks of memory a process holds, from its `/proc/<pid>/smaps`, and the first bytes
//! of one, which say what put it there.
//!
//! A block is an anonymous private mapping of [`LEAST_BYTES`] or more that is neither a glibc arena
//! heap nor a thread's stack. With the daemon's mmap threshold pinned, each allocation that size is
//! a mapping of its own, so a block is one allocation, or neighbours the kernel merged.

use std::fs::File;
use std::os::unix::fs::FileExt as _;

/// The least a mapping holds to count as a block.
pub(crate) const LEAST_BYTES: u64 = 4 << 20;
/// glibc puts each thread arena's heap on a boundary of its own size, which is this on 64-bit.
const ARENA_HEAP_BYTES: u64 = 64 << 20;
/// How much of a block's start is copied: enough to tell VT text, JSON, a protocol frame or a fill
/// apart, and little enough to carry nothing more of what the process held.
pub(crate) const HEAD_BYTES: usize = 512;

/// One block: where it is, and how much of it is resident.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Block {
    pub(crate) start: u64,
    pub(crate) end: u64,
    pub(crate) rss: u64,
}

impl Block {
    pub(crate) const fn bytes(&self) -> u64 {
        self.end.saturating_sub(self.start)
    }
}

/// A mapping's first line in smaps: `start-end perms offset dev inode [path]`.
struct Mapping<'a> {
    start: u64,
    end: u64,
    perms: &'a str,
    path: &'a str,
}

fn mapping(line: &str) -> Option<Mapping<'_>> {
    let mut fields = line.split_whitespace();
    let (start, end) = fields.next()?.split_once('-')?;
    let start = u64::from_str_radix(start, 16).ok()?;
    let end = u64::from_str_radix(end, 16).ok()?;
    let perms = fields.next()?;
    let _offset = fields.next()?;
    let _device = fields.next()?;
    let _inode = fields.next()?;
    let path = fields.next().unwrap_or("");
    Some(Mapping {
        start,
        end,
        perms,
        path,
    })
}

fn kib_field(line: &str, key: &str) -> Option<u64> {
    let kib: u64 = line
        .strip_prefix(key)?
        .split_whitespace()
        .next()?
        .parse()
        .ok()?;
    kib.checked_mul(1024)
}

/// Whether a mapping is anonymous memory of the process's own: no file, and private.
fn anonymous(m: &Mapping<'_>) -> bool {
    m.perms == "rw-p" && (m.path.is_empty() || m.path.starts_with("[anon:"))
}

/// The blocks in a process's smaps, in address order.
pub(crate) fn large_blocks(smaps: &str) -> Vec<Block> {
    let mut blocks = Vec::new();
    // Where the last mapping's guard page ended, if it was one: a thread's stack sits on top.
    let mut guard_end = None;
    let mut open: Option<Block> = None;
    for line in smaps.lines() {
        if let Some(m) = mapping(line) {
            blocks.extend(open.take());
            let block = anonymous(&m)
                && m.end.saturating_sub(m.start) >= LEAST_BYTES
                && !m.start.is_multiple_of(ARENA_HEAP_BYTES)
                && guard_end != Some(m.start);
            if block {
                open = Some(Block {
                    start: m.start,
                    end: m.end,
                    rss: 0,
                });
            }
            guard_end = (m.perms == "---p").then_some(m.end);
        } else if let (Some(block), Some(rss)) = (open.as_mut(), kib_field(line, "Rss:")) {
            block.rss = rss;
        }
    }
    blocks.extend(open);
    blocks
}

/// The first [`HEAD_BYTES`] of the block at `start` in process `pid`'s memory. Opening another
/// process's memory needs ptrace rights over it, which an ancestor has under yama's default
/// scope; the driver is the daemon's parent.
pub(crate) fn read_head(pid: u32, start: u64) -> Result<Vec<u8>, String> {
    let path = format!("/proc/{pid}/mem");
    let file = File::open(&path).map_err(|e| format!("opening {path}: {e}"))?;
    let mut head = vec![0; HEAD_BYTES];
    let read = file
        .read_at(&mut head, start)
        .map_err(|e| format!("reading {path} at {start:#x}: {e}"))?;
    head.truncate(read);
    Ok(head)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A mapping as smaps prints it, with the two fields the parser reads among those it doesn't.
    fn entry(range: &str, perms: &str, inode: &str, path: &str, rss_kib: u64) -> String {
        format!(
            "{range} {perms} 00000000 00:00 {inode}      {path}\n\
             Size:              99999 kB\n\
             KernelPageSize:        4 kB\n\
             Rss:               {rss_kib} kB\n\
             Pss:               {rss_kib} kB\n\
             Anonymous:         {rss_kib} kB\n\
             VmFlags: rd wr mr mw me ac sd\n"
        )
    }

    #[test]
    fn finds_a_mapped_allocation_with_its_resident_size() {
        // The block the a45c061d soak's daemon held from 14.7 h on, between two arena heaps.
        let smaps = [
            entry("7a42e4000000-7a42e4f41000", "rw-p", "0", "", 15784),
            entry("7a42e4f41000-7a42e8000000", "---p", "0", "", 0),
            // Mappings sit end to end: only a guard page below makes one a stack.
            entry(
                "7a42f1400000-7a42f1480000",
                "r--p",
                "1234",
                "/usr/lib/x.so",
                512,
            ),
            entry("7a42f1480000-7a42f1df4000", "rw-p", "0", "", 9680),
            entry("7a42f4000000-7a42f4400000", "rw-p", "0", "", 3992),
        ]
        .concat();
        assert_eq!(
            large_blocks(&smaps),
            [Block {
                start: 0x7a42_f148_0000,
                end: 0x7a42_f1df_4000,
                rss: 9680 * 1024,
            }]
        );
        assert_eq!(large_blocks(&smaps)[0].bytes(), 9680 * 1024);
    }

    #[test]
    fn passes_over_arena_heaps_stacks_files_and_small_mappings() {
        let passed = [
            (
                "an arena heap",
                entry("7a42e4000000-7a42e4f41000", "rw-p", "0", "", 15784),
            ),
            (
                "a thread's stack on its guard page",
                [
                    entry("7a42f0000000-7a42f0001000", "---p", "0", "", 0),
                    entry("7a42f0001000-7a42f0801000", "rw-p", "0", "", 8192),
                ]
                .concat(),
            ),
            (
                "the main heap",
                entry("5f00a1234000-5f00a1b34000", "rw-p", "0", "[heap]", 9216),
            ),
            (
                "a file's",
                entry(
                    "7a42f1480000-7a42f1df4000",
                    "rw-p",
                    "1234",
                    "/usr/lib/x.so",
                    9680,
                ),
            ),
            (
                "a read-only one",
                entry("7a42f1480000-7a42f1df4000", "r--p", "0", "", 9680),
            ),
            (
                "a shared one",
                entry("7a42f1480000-7a42f1df4000", "rw-s", "0", "", 9680),
            ),
            (
                "one under 4 MiB",
                entry("7a42f1480000-7a42f187f000", "rw-p", "0", "", 4092),
            ),
        ];
        for (what, smaps) in passed {
            assert_eq!(large_blocks(&smaps), [], "{what}");
        }
    }

    #[test]
    fn counts_a_mapping_glibc_names_as_anonymous() {
        let smaps = entry(
            "7a42f1480000-7a42f1df4000",
            "rw-p",
            "0",
            "[anon: glibc: malloc]",
            9680,
        );
        assert_eq!(large_blocks(&smaps).len(), 1);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn reads_the_head_of_a_child_s_memory_as_its_parent() {
        use std::process::{Command, Stdio};
        let mut child = Command::new("cat")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let pid = child.id();
        let maps = std::fs::read_to_string(format!("/proc/{pid}/maps")).unwrap();
        // Its first mapping is its program's ELF header.
        let first = maps.lines().find_map(mapping).unwrap();
        let head = read_head(pid, first.start);
        // Closing its input ends it.
        drop(child.stdin.take());
        assert!(child.wait().unwrap().success());
        let head = head.unwrap();
        assert_eq!(head.len(), HEAD_BYTES);
        assert_eq!(head.get(..4), Some(&b"\x7fELF"[..]));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn says_why_a_head_cant_be_read() {
        let mut gone = std::process::Command::new("true").spawn().unwrap();
        let pid = gone.id();
        assert!(gone.wait().unwrap().success());
        let refused = read_head(pid, 0x1000).unwrap_err();
        assert!(
            refused.starts_with(&format!("opening /proc/{pid}/mem: ")),
            "{refused}"
        );
    }
}
