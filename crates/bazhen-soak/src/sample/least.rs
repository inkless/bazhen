//! A process's fewest fds over a few reads, so a connection passing through isn't counted as a
//! leak: a leak is there at every read.

use std::collections::HashMap;
use std::time::Duration;

use super::SocketTable;

/// One read of a process, or nothing where the OS won't say.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Use {
    /// Its resident memory in bytes, where the OS says.
    pub(crate) rss: Option<u64>,
    pub(crate) fds: usize,
    pub(crate) ptys: usize,
    /// Its pidfds, where the OS names them.
    pub(crate) pidfds: Option<usize>,
    /// What each of its fds is, where the OS says.
    pub(crate) targets: Option<Vec<String>>,
}

/// How `least_fds` reads a process, waits between reads, and picks each wait.
pub(crate) trait Reading {
    async fn use_of(&mut self, pid: u32) -> Option<Use>;
    /// The pids of a process's live children, or none where the OS won't say.
    fn children(&mut self, pid: u32) -> Option<Vec<u32>>;
    async fn pause(&mut self, gap: Duration);
    /// A number in `[0, 1)`.
    fn random(&mut self) -> f64;
    /// The host's socket table, read at each of a parent's reads.
    async fn sockets(&mut self) -> SocketTable;
}

/// A process's fewest fds and PTY masters over its reads, its fds at each, and a parent's pidfds,
/// children, fd targets and the host's sockets, all from the one read its fds are from.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct LeastUse {
    pub(crate) fds: usize,
    pub(crate) ptys: usize,
    pub(crate) reads: Vec<usize>,
    /// None for a process that isn't one of the parents, or where the OS names no pidfd.
    pub(crate) pidfds: Option<usize>,
    /// None where children came or went at every read.
    pub(crate) children: Option<Vec<u32>>,
    pub(crate) targets: Option<Vec<String>>,
    pub(crate) sockets: Option<SocketTable>,
}

/// One read of a parent: its fds, the pidfds among them, and its children if they held still.
#[derive(Debug)]
struct ParentRead {
    fds: usize,
    pidfds: usize,
    children: Option<Vec<u32>>,
    targets: Option<Vec<String>>,
    sockets: Option<SocketTable>,
}

impl ParentRead {
    /// Whether this is a better read than `best`: steady, then fewer fds, then fewer children.
    fn better_than(&self, best: Option<&Self>) -> bool {
        let Some(best) = best else {
            return true;
        };
        if self.children.is_some() != best.children.is_some() {
            return self.children.is_some();
        }
        if self.fds != best.fds {
            return self.fds < best.fds;
        }
        let count = |read: &Self| read.children.as_ref().map_or(0, Vec::len);
        count(self) < count(best)
    }
}

fn same_children(a: &[u32], b: &[u32]) -> bool {
    a.len() == b.len() && a.iter().all(|pid| b.contains(pid))
}

/// Each of `pids`' fewest open fds and PTY masters, over `reads` reads, with its fds at each read;
/// none for one unreadable. The gaps between reads are random, from half a second to one and a
/// half: at a fixed gap the reads keep the phase of whatever the processes do on a timer, so a read
/// that catches the daemon's once-a-second poll of every holder has the next ones catch it too.
///
/// Of each of `parents`, its fds, pidfds and children all come from one read, so a passing fd at
/// one read and a passing child at another can't add up to a pidfd with no child. Its children are
/// listed before and after its fds are read, and a read whose child came or went between them is
/// steady only in its fds and pidfds. The read is the steady one with the fewest fds, then the
/// fewest children; where none is steady, the one with the fewest fds, with no children.
pub(crate) async fn least_fds(
    pids: &[u32],
    reads: usize,
    parents: &[u32],
    reading: &mut impl Reading,
) -> HashMap<u32, LeastUse> {
    let mut least: HashMap<u32, LeastUse> = HashMap::new();
    let mut best: HashMap<u32, ParentRead> = HashMap::new();
    for i in 0..reads {
        if i > 0 {
            let gap = Duration::from_millis(500).mul_f64(1.0 + 2.0 * reading.random());
            reading.pause(gap).await;
        }
        for &pid in pids {
            let parent = parents.contains(&pid);
            let before = if parent { reading.children(pid) } else { None };
            let now = reading.use_of(pid).await;
            let after = if parent { reading.children(pid) } else { None };
            let Some(now) = now else {
                continue;
            };
            let entry = least.entry(pid).or_insert_with(|| LeastUse {
                fds: now.fds,
                ptys: now.ptys,
                ..LeastUse::default()
            });
            entry.fds = entry.fds.min(now.fds);
            entry.ptys = entry.ptys.min(now.ptys);
            entry.reads.push(now.fds);
            let Some(pidfds) = now.pidfds.filter(|_| parent) else {
                continue;
            };
            let steady = match (&before, &after) {
                (Some(before), Some(after)) => same_children(before, after),
                _ => false,
            };
            let sockets = match now.targets {
                Some(_) => Some(reading.sockets().await),
                None => None,
            };
            let read = ParentRead {
                fds: now.fds,
                pidfds,
                children: after.filter(|_| steady),
                targets: now.targets,
                sockets,
            };
            if read.better_than(best.get(&pid)) {
                best.insert(pid, read);
            }
        }
    }
    for (pid, read) in best {
        if let Some(found) = least.get_mut(&pid) {
            found.pidfds = Some(read.pidfds);
            found.children = read.children;
            found.targets = read.targets;
            found.sockets = read.sockets;
        }
    }
    least
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::future::Future;
    use std::pin::pin;
    use std::task::{Context, Poll, Waker};

    use super::*;

    const PID: u32 = 7;

    /// Runs a future that never waits on anything outside itself.
    fn now<T>(future: impl Future<Output = T>) -> T {
        let mut future = pin!(future);
        let mut context = Context::from_waker(Waker::noop());
        loop {
            if let Poll::Ready(value) = future.as_mut().poll(&mut context) {
                return value;
            }
        }
    }

    /// A daemon with `fds` fds, and one more for the 100 ms of each second it polls every holder.
    struct Polled {
        fds: usize,
        clock: Duration,
        random: Box<dyn FnMut() -> f64>,
    }

    impl Reading for Polled {
        fn use_of(&mut self, _: u32) -> impl Future<Output = Option<Use>> {
            let polling = self.clock.subsec_millis() < 100;
            std::future::ready(Some(Use {
                fds: self.fds + usize::from(polling),
                ..Use::default()
            }))
        }
        fn children(&mut self, _: u32) -> Option<Vec<u32>> {
            None
        }
        async fn pause(&mut self, gap: Duration) {
            self.clock += gap;
        }
        fn random(&mut self) -> f64 {
            (self.random)()
        }
        fn sockets(&mut self) -> impl Future<Output = SocketTable> {
            std::future::ready(SocketTable {
                unix: HashMap::new(),
                tcp: HashMap::new(),
                peers: Err(String::new()),
            })
        }
    }

    /// A random source from a seed, the same numbers each run.
    fn seeded(mut state: u64) -> Box<dyn FnMut() -> f64> {
        Box::new(move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            f64::from(u32::try_from(state >> 40).unwrap_or(0)) / f64::from(1_u32 << 24)
        })
    }

    fn least_of_polled(fds: usize, random: Box<dyn FnMut() -> f64>, reads: usize) -> Vec<usize> {
        let mut polled = Polled {
            fds,
            clock: Duration::ZERO,
            random,
        };
        let least = now(least_fds(&[PID], reads, &[], &mut polled));
        least.get(&PID).map_or_else(Vec::new, |l| l.reads.clone())
    }

    #[test]
    fn drops_a_connection_opened_every_second_by_reading_at_random_phases() {
        // The control: gaps of exactly a second read the poll every time.
        assert_eq!(least_of_polled(34, Box::new(|| 0.5), 5), [35; 5]);
        let spread = least_of_polled(34, seeded(1), 200);
        let least = spread.iter().min().copied();
        assert_eq!(least, Some(34), "{spread:?}");
        assert!(spread.contains(&35), "{spread:?}");
    }

    /// One scripted read of a parent: its fds and pidfds, and its children listed before and after.
    #[derive(Clone)]
    struct Read {
        fds: usize,
        pidfds: usize,
        before: Vec<u32>,
        after: Vec<u32>,
        targets: Option<Vec<String>>,
    }

    fn steady(fds: usize, pidfds: usize, children: &[u32]) -> Read {
        Read {
            fds,
            pidfds,
            before: children.to_vec(),
            after: children.to_vec(),
            targets: None,
        }
    }

    /// A parent read as `script` says, one entry a read.
    struct Parent {
        script: Vec<Read>,
        listings: usize,
    }

    impl Parent {
        fn at(&self) -> Read {
            let index = self.listings.saturating_sub(1) / 2;
            let read = self.script.get(index).or(self.script.last());
            read.cloned().unwrap_or_else(|| steady(0, 0, &[]))
        }
    }

    impl Reading for Parent {
        fn use_of(&mut self, _: u32) -> impl Future<Output = Option<Use>> {
            let read = self.at();
            std::future::ready(Some(Use {
                fds: read.fds,
                pidfds: Some(read.pidfds),
                targets: read.targets,
                ..Use::default()
            }))
        }
        fn children(&mut self, _: u32) -> Option<Vec<u32>> {
            self.listings += 1;
            let read = self.at();
            Some(if self.listings % 2 == 1 {
                read.before.clone()
            } else {
                read.after.clone()
            })
        }
        async fn pause(&mut self, _: Duration) {}
        fn random(&mut self) -> f64 {
            0.5
        }
        fn sockets(&mut self) -> impl Future<Output = SocketTable> {
            let index = self.listings.saturating_sub(1) / 2;
            std::future::ready(SocketTable {
                unix: HashMap::new(),
                tcp: HashMap::new(),
                peers: Err(format!("read {index}")),
            })
        }
    }

    fn parent_read(script: &[Read], parents: &[u32]) -> LeastUse {
        let mut parent = Parent {
            script: script.to_vec(),
            listings: 0,
        };
        let mut least = now(least_fds(&[PID], script.len(), parents, &mut parent));
        least.remove(&PID).unwrap_or_default()
    }

    #[test]
    fn takes_a_parents_pidfds_children_targets_and_sockets_from_its_one_best_read() {
        let pick = |script: &[Read]| {
            let least = parent_read(script, &[PID]);
            (least.fds, least.pidfds, least.children)
        };
        // The fewest fds; of two such, the fewer children.
        let script = [
            steady(43, 3, &[1, 2, 3]),
            steady(42, 2, &[1, 2]),
            steady(42, 1, &[1]),
        ];
        assert_eq!(pick(&script), (42, Some(1), Some(vec![1])));
        // A child came or went during the fewest fds' read: a steady read with more fds is better.
        let moving = Read {
            after: vec![1, 2],
            ..steady(42, 2, &[1, 2, 3])
        };
        assert_eq!(
            pick(&[moving.clone(), steady(43, 3, &[1, 2, 3])]),
            (42, Some(3), Some(vec![1, 2, 3]))
        );
        // None steady: the fewest fds, with no children.
        let gone = Read {
            after: vec![1],
            ..steady(43, 1, &[1, 2])
        };
        assert_eq!(pick(&[gone, moving]), (42, Some(2), None));
        let targeted = |fds, names: &[&str]| Read {
            targets: Some(names.iter().map(|n| (*n).to_owned()).collect()),
            ..steady(fds, 0, &[])
        };
        let script = [
            targeted(2, &["pipe:[1]", "pipe:[2]"]),
            targeted(1, &["socket:[3]"]),
            targeted(2, &["pipe:[4]", "pipe:[5]"]),
        ];
        let least = parent_read(&script, &[PID]);
        assert_eq!(least.targets, Some(vec!["socket:[3]".to_owned()]));
        assert_eq!(
            least.sockets.map(|s| s.peers),
            Some(Err("read 1".to_owned()))
        );
        // Not a parent: no pidfds, children or targets.
        let least = parent_read(&[steady(42, 2, &[1, 2])], &[]);
        assert_eq!((least.pidfds, least.children), (None, None));
    }
}
