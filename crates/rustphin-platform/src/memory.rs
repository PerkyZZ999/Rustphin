//! How the C allocator keeps memory (W-115).
//!
//! glibc gives threads their own allocation arenas, up to eight per core.
//! A large listing is built on the listing and CPU threads and freed on
//! another, and the freed space stays in the arena that built it: reloading
//! a 500,000-entry folder grew Rustphin by about 11 MB each time, up to
//! about 175 MB after 20 reloads on 16 cores, although nothing was still in
//! use. With two arenas the same reloads stay at about 42 MB, and listing
//! and sorting are as fast (docs/history/validation.md, W-115).
//!
//! glibc also raises, by itself, the size from which a block gets pages of
//! its own (up to 32 MB) as soon as one such block is freed. A listing's
//! blocks then stay in the arenas once its tab closes: 150 MB of them with
//! 500,000 entries and their details (W-188, R-102). A fixed size keeps
//! them going back to the system.
//!
//! Its small blocks (names, keys) never go back by themselves: about 50 MB
//! of free ones with 500,000 entries, R-102's whole allowance. So
//! [`release_free`] is called once such a tab is closed (W-189d).

/// The arenas the allocator may use.
pub const ARENAS: i32 = 2;

/// Limits the C allocator to [`ARENAS`] arenas. Call it first in `main`,
/// before any thread starts; it does nothing outside glibc. `false` when
/// the allocator refused.
pub fn limit_arenas() -> bool {
    #[cfg(target_env = "gnu")]
    {
        // SAFETY: `mallopt` takes two integers and only changes the
        // allocator's tuning; M_ARENA_MAX is a parameter glibc documents.
        unsafe { libc::mallopt(libc::M_ARENA_MAX, ARENAS) == 1 }
    }
    #[cfg(not(target_env = "gnu"))]
    {
        true
    }
}

/// The size from which a block has pages of its own.
pub const OWN_PAGES_FROM: i32 = 128 * 1024;

/// Fixes [`OWN_PAGES_FROM`], so that freeing a large listing gives its
/// memory back. Call it first in `main`; it does nothing outside glibc.
/// `false` when the allocator refused.
pub fn return_large_blocks() -> bool {
    #[cfg(target_env = "gnu")]
    {
        // SAFETY: `mallopt` takes two integers and only changes the
        // allocator's tuning; M_MMAP_THRESHOLD is a parameter glibc
        // documents, and setting it turns its automatic raising off.
        unsafe { libc::mallopt(libc::M_MMAP_THRESHOLD, OWN_PAGES_FROM) == 1 }
    }
    #[cfg(not(target_env = "gnu"))]
    {
        true
    }
}

/// Gives the allocator's free pages back to the system. Takes milliseconds
/// and holds the allocator meanwhile, so call it off the UI thread and
/// only after much was freed. It does nothing outside glibc.
pub fn release_free() {
    #[cfg(target_env = "gnu")]
    {
        // SAFETY: `malloc_trim` takes a padding, touches only memory the
        // allocator holds free, and may be called from any thread.
        let _ = unsafe { libc::malloc_trim(0) };
    }
}

#[cfg(all(test, target_env = "gnu"))]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::{
        ptr,
        sync::{Arc, Barrier},
        thread,
    };

    use super::*;

    /// The arenas the allocator has made so far, from its own report.
    fn arenas() -> usize {
        let mut buffer: *mut libc::c_char = ptr::null_mut();
        let mut size: libc::size_t = 0;
        // SAFETY: open_memstream writes a buffer pointer and its size into
        // the two locals, which outlive the stream; the stream is closed
        // before the buffer is read and the buffer freed once copied.
        let report = unsafe {
            let stream = libc::open_memstream(&raw mut buffer, &raw mut size);
            assert!(!stream.is_null());
            assert_eq!(libc::malloc_info(0, stream), 0);
            libc::fclose(stream);
            let bytes = std::slice::from_raw_parts(buffer.cast::<u8>(), size).to_vec();
            libc::free(buffer.cast());
            bytes
        };
        String::from_utf8_lossy(&report)
            .matches("<heap nr=")
            .count()
    }

    // nextest runs each test in its own process, so the limit set here
    // reaches no other test.
    #[test]
    fn many_threads_allocating_at_once_share_two_arenas() {
        assert!(limit_arenas());
        let threads = 16;
        let all_allocated = Arc::new(Barrier::new(threads));
        let workers: Vec<_> = (0..threads)
            .map(|_| {
                let all_allocated = Arc::clone(&all_allocated);
                thread::spawn(move || {
                    let held: Vec<Vec<u8>> = (0..256).map(|n| vec![1; 64 + n]).collect();
                    // Every thread holds its memory until all have allocated,
                    // so none can hand its arena to the next.
                    all_allocated.wait();
                    held.len()
                })
            })
            .collect();
        for worker in workers {
            assert_eq!(worker.join().unwrap(), 256);
        }
        assert!(arenas() <= ARENAS as usize, "{} arenas", arenas());
    }

    #[test]
    fn a_large_block_keeps_its_own_pages_after_a_larger_one_was_freed() {
        assert!(return_large_blocks());
        // Left to itself glibc would now keep blocks up to 4 MB in the arena.
        drop(std::hint::black_box(vec![1_u8; 4 * 1024 * 1024]));
        let own_pages = || {
            // SAFETY: mallinfo2 takes nothing and returns counters by value.
            unsafe { libc::mallinfo2() }.hblkhd
        };
        let before = own_pages();
        let block = std::hint::black_box(vec![1_u8; 1024 * 1024]);
        assert!(own_pages() >= before + block.len());
    }

    #[test]
    fn free_small_blocks_go_back_to_the_system_when_released() {
        let own = || crate::process::own_memory().unwrap();
        let small = || vec![1_u8; 1000].into_boxed_slice();
        let many: Vec<Box<[u8]>> = (0..100_000).map(|_| small()).collect();
        // Holds the heap's end, as whatever is allocated later does.
        let held = std::hint::black_box(small());
        drop(std::hint::black_box(many));
        let before = own();
        release_free();
        assert!(own() + 50_000_000 < before, "{before} to {}", own());
        drop(held);
    }
}
