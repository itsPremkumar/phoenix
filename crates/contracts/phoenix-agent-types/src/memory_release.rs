//! Allocator release helpers for long-running terminal processes.
//!
//! glibc arena count is configured at process start with `MALLOC_ARENA_MAX`;
//! Phoenix does not tune it at runtime.

pub fn trim_freed_heap() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: `malloc_trim` walks glibc's own allocator metadata under its internal
    // locks; it takes only an integer padding argument and has no caller-side
    // memory-safety preconditions.
    unsafe {
        libc::malloc_trim(0);
    }
}

pub fn trim_freed_heap_if_large(bytes: usize) {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    if bytes >= (1 << 20) {
        trim_freed_heap();
    }
    #[cfg(not(all(target_os = "linux", target_env = "gnu")))]
    let _ = bytes;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_sizes_do_not_reach_the_trimming_threshold() {
        trim_freed_heap_if_large(0);
        trim_freed_heap_if_large((1 << 20) - 1);
    }

    #[test]
    fn extreme_sizes_remain_safe() {
        trim_freed_heap_if_large(usize::MAX);
    }

    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    #[test]
    fn trimming_the_heap_is_safe_at_and_above_the_threshold() {
        trim_freed_heap();
        trim_freed_heap_if_large(1 << 20);
    }
}
