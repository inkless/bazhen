#![expect(
    unsafe_code,
    reason = "glibc's mallopt, the one call that pins malloc's mmap threshold for this process \
              alone; neither std nor rustix covers it"
)]

//! The daemon's malloc settings, made before it starts a thread.

/// The size from which glibc maps a block of its own, which free hands back to the kernel: glibc's
/// own default, which it would otherwise raise for good the first time a bigger block is freed.
#[cfg(target_os = "linux")]
const MMAP_THRESHOLD: libc::c_int = 128 * 1024;

/// Pins glibc's mmap threshold at its default. Left to move, glibc raises it to the size of the
/// first mapped block that is freed, and its trim threshold to twice that, so every later buffer
/// up to that size comes from a thread's arena and the arena keeps its high-water mark resident:
/// a daemon that lives for days grows without holding more. Answers whether glibc took the
/// setting; macOS has no glibc and nothing to pin.
pub(crate) fn pin_mmap_threshold() -> bool {
    #[cfg(target_os = "linux")]
    {
        // SAFETY: mallopt takes two plain ints and changes only malloc's own parameters, under
        // malloc's own lock; it reads no pointer, and no allocation made before it is changed.
        let took = unsafe { libc::mallopt(libc::M_MMAP_THRESHOLD, MMAP_THRESHOLD) };
        took == 1
    }
    #[cfg(target_os = "macos")]
    {
        true
    }
}
