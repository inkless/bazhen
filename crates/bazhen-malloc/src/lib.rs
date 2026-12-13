//! The malloc settings a long-lived Bazhen process makes at start, before it starts a thread or
//! frees a big buffer: the daemon and each terminal's holder. macOS has no glibc and nothing to
//! pin.

#[cfg(target_os = "linux")]
mod glibc;

/// Pins glibc's mmap threshold at its default, 128 KiB. Left to move, glibc raises it to the size
/// of the first mapped block that is freed, and its trim threshold to twice that, so every later
/// buffer up to that size comes from the heap or a thread's arena, which keeps its high-water mark
/// resident: a process that lives for days grows without holding more. Pinned, a block of 128 KiB
/// or more, such as a snapshot of a terminal's history, is mapped on its own and handed back when
/// freed; smaller ones, such as a holder's 64 KiB output frames and history blocks, stay in the
/// heap and are reused. Answers whether glibc took the setting.
///
/// Call it first: pinned after a big free, the trim threshold glibc raised stays raised.
#[cfg(target_os = "linux")]
#[must_use]
pub fn pin_mmap_threshold() -> bool {
    glibc::pin_mmap_threshold()
}

#[cfg(test)]
mod tests {
    #[cfg(target_os = "linux")]
    use super::*;

    // nextest runs each test in a process of its own, so the threshold one pins reaches no other.

    /// Runs `body` on a thread of its own, so its buffers come from a thread's arena, which keeps
    /// its pages mapped when it trims, never from the main heap, which brk can shrink.
    #[cfg(target_os = "linux")]
    fn in_an_arena<T: Send + 'static>(body: impl FnOnce() -> T + Send + 'static) -> T {
        std::thread::spawn(body).join().unwrap()
    }

    /// Whether a line of /proc/self/maps still covers each of `addresses`. `maps` comes allocated,
    /// so reading the file maps nothing new where a freed buffer was.
    #[cfg(target_os = "linux")]
    fn still_mapped(mut maps: String, addresses: &[usize]) -> Vec<bool> {
        use std::io::Read as _;
        std::fs::File::open("/proc/self/maps")
            .unwrap()
            .read_to_string(&mut maps)
            .unwrap();
        let bound = |hex| usize::from_str_radix(hex, 16).unwrap();
        let ranges: Vec<_> = maps
            .lines()
            .map(|line| {
                let range = line.split(' ').next().unwrap();
                let (start, end) = range.split_once('-').unwrap();
                bound(start)..bound(end)
            })
            .collect();
        addresses
            .iter()
            .map(|at| ranges.iter().any(|range| range.contains(at)))
            .collect()
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn hands_a_freed_buffer_back_to_the_kernel_after_a_bigger_one_was_freed() {
        assert!(pin_mmap_threshold());
        let maps = String::with_capacity(1 << 20);
        let kept = in_an_arena(move || {
            // Unpinned, freeing a mapped 4 MiB block raises glibc's threshold past it for good.
            drop(std::hint::black_box(vec![1_u8; 4 << 20]));
            let buffer = std::hint::black_box(vec![1_u8; 256 << 10]);
            let at = buffer.as_ptr() as usize;
            drop(buffer);
            still_mapped(maps, &[at])
        });
        assert_eq!(
            kept,
            [false],
            "the freed 256 KiB buffer's pages are still mapped"
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn keeps_buffers_under_the_threshold_in_the_arena() {
        assert!(pin_mmap_threshold());
        let maps = String::with_capacity(1 << 20);
        let kept = in_an_arena(move || {
            let buffers: Vec<_> = (0..8)
                .map(|_| std::hint::black_box(vec![1_u8; 64 << 10]))
                .collect();
            let at: Vec<_> = buffers
                .iter()
                .map(|buffer| buffer.as_ptr() as usize)
                .collect();
            drop(buffers);
            still_mapped(maps, &at)
        });
        assert_eq!(kept, [true; 8], "a 64 KiB buffer had a mapping of its own");
    }
}
