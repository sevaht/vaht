//! How the C library's allocator treats vaht's large buffers.

/// The size from which a buffer is given back to the system once it is freed:
/// 1 MiB, less than one output's picture and more than any titlebar's.
const LARGE_BUFFER_BYTES: nix::libc::c_int = 1024 * 1024;

/// Has large buffers given back to the system as they are freed.
///
/// glibc does so at first, but raises its limit to the size of each buffer it
/// has given back, up to 32 MiB. From then on, wallpapers and screenshots
/// stay with vaht once freed: over 100 MiB with three outputs.
///
/// Call it before threads start.
#[expect(unsafe_code, reason = "the C library's setting is an unsafe function")]
pub fn give_back_large_buffers() {
    // An environment variable (`GLIBC_TUNABLES`) would do it without unsafe
    // code, but for every program vaht starts as well.
    // SAFETY: mallopt takes two numbers and no pointers, and may be called at
    // any time; a value it refuses changes nothing.
    let is_taken = unsafe { nix::libc::mallopt(nix::libc::M_MMAP_THRESHOLD, LARGE_BUFFER_BYTES) };
    debug_assert_eq!(is_taken, 1, "glibc takes a limit of up to 32 MiB");
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How large the buffers of the test are.
    const BUFFER_BYTES: usize = 16 * 1024 * 1024;

    /// Returns how much memory this process has in use.
    fn bytes_in_use() -> usize {
        let status = std::fs::read_to_string("/proc/self/status").expect("Linux has it");
        let kibibytes: usize = status
            .lines()
            .find_map(|line| line.strip_prefix("VmRSS:")?.strip_suffix("kB"))
            .and_then(|number| number.trim().parse().ok())
            .expect("the kernel says how much is resident");
        kibibytes * 1024
    }

    #[test]
    fn a_large_buffer_is_given_back_each_time() {
        give_back_large_buffers();
        let before = bytes_in_use();
        // The first one freed is what raises glibc's own limit.
        for _ in 0..2 {
            let buffer = std::hint::black_box(vec![1_u8; BUFFER_BYTES]);
            assert!(bytes_in_use() >= before + BUFFER_BYTES / 2);
            drop(buffer);
        }
        assert!(bytes_in_use() < before + BUFFER_BYTES / 2);
    }
}
