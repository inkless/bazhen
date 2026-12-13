#![expect(
    unsafe_code,
    reason = "glibc's mallopt, the one call that pins malloc's mmap threshold for this process \
              alone; neither std nor rustix covers it"
)]

/// The size from which glibc maps a block of its own, which free hands back to the kernel: glibc's
/// own default, which it would otherwise raise for good the first time a bigger block is freed.
const MMAP_THRESHOLD: libc::c_int = 128 * 1024;

pub(crate) fn pin_mmap_threshold() -> bool {
    // SAFETY: mallopt takes two plain ints and changes only malloc's own parameters, under
    // malloc's own lock; it reads no pointer, and no allocation made before it is changed.
    let took = unsafe { libc::mallopt(libc::M_MMAP_THRESHOLD, MMAP_THRESHOLD) };
    took == 1
}
