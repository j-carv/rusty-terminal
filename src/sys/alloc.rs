//! The global allocator: the process heap, like the std default, but with the free path kept
//! out of line.
//!
//! The std Windows allocator inlines `HeapFree(GetProcessHeap(), 0, ptr)` into every place a
//! `Vec`, `String` or `Box` is dropped (more than a thousand in `rterm.exe`, ~20 bytes each).
//! Here `dealloc` of an ordinary block (alignment up to 16, which is what `HeapAlloc`
//! guarantees on x86-64) is a call to one small function, so each drop site is a plain call.
//! The behaviour is the std one: blocks come from `HeapAlloc`/`HeapReAlloc`, memory is
//! returned with `HeapFree`, and over-aligned layouts (no type of ours has one; the std
//! channels padded to a cache line did) get a header holding the original pointer.

use std::alloc::{GlobalAlloc, Layout};
use std::ffi::c_void;

/// `HEAP_ZERO_MEMORY`.
const HEAP_ZERO_MEMORY: u32 = 0x8;
/// Alignment `HeapAlloc` returns on x86-64 (`MEMORY_ALLOCATION_ALIGNMENT`).
const MIN_ALIGN: usize = 16;

#[link(name = "kernel32")]
extern "system" {
    fn GetProcessHeap() -> *mut c_void;
    fn HeapAlloc(heap: *mut c_void, flags: u32, bytes: usize) -> *mut c_void;
    fn HeapReAlloc(heap: *mut c_void, flags: u32, ptr: *mut c_void, bytes: usize) -> *mut c_void;
    fn HeapFree(heap: *mut c_void, flags: u32, ptr: *mut c_void) -> i32;
}

/// The process heap.
pub struct ProcessHeap;

#[global_allocator]
static ALLOCATOR: ProcessHeap = ProcessHeap;

/// Allocates `layout` with the heap `flags`; over-aligned layouts store the block's real start
/// in the pointer-sized slot just before the returned address.
#[inline(never)]
fn allocate(layout: Layout, flags: u32) -> *mut u8 {
    // SAFETY: `GetProcessHeap` has no preconditions; `HeapAlloc` is given that heap, valid
    // flags and a size that (for over-aligned layouts) covers the padding and the header slot.
    unsafe {
        let heap = GetProcessHeap();
        if layout.align() <= MIN_ALIGN {
            return HeapAlloc(heap, flags, layout.size()).cast();
        }
        let block = HeapAlloc(heap, flags, layout.size() + layout.align()).cast::<u8>();
        if block.is_null() {
            return block;
        }
        // `align` > 16 >= 8, so `aligned - 8` is inside the block and `aligned` is in bounds.
        let aligned = block.add(layout.align() - (block as usize & (layout.align() - 1)));
        aligned.cast::<*mut u8>().sub(1).write(block);
        aligned
    }
}

/// `HeapFree` for a block of an ordinary layout (the only kind inlined at drop sites).
/// # Safety
/// `ptr` is a live block from `allocate`/`reallocate` whose layout alignment is at most 16.
#[inline(never)]
unsafe fn free_plain(ptr: *mut u8) {
    // SAFETY: such a block is the start of its heap block.
    unsafe { HeapFree(GetProcessHeap(), 0, ptr.cast()) };
}

/// # Safety
/// `ptr` is a live block from `allocate`/`reallocate` whose layout alignment is above 16.
#[inline(never)]
unsafe fn free_aligned(ptr: *mut u8) {
    // SAFETY: over-aligned blocks keep the real start in the slot before `ptr` (`allocate`).
    unsafe { free_plain(ptr.cast::<*mut u8>().sub(1).read()) };
}

/// # Safety
/// `ptr` is a live block of `layout` from this allocator.
#[inline(never)]
unsafe fn reallocate(ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
    // SAFETY: for ordinary layouts the block is the heap block itself, so `HeapReAlloc` may
    // move it; over-aligned ones are copied by hand.
    unsafe {
        if layout.align() <= MIN_ALIGN {
            return HeapReAlloc(GetProcessHeap(), 0, ptr.cast(), new_size).cast();
        }
        let new_layout = Layout::from_size_align_unchecked(new_size, layout.align());
        let new = allocate(new_layout, 0);
        if !new.is_null() {
            std::ptr::copy_nonoverlapping(ptr, new, layout.size().min(new_size));
            free_aligned(ptr);
        }
        new
    }
}

// SAFETY: every method upholds the `GlobalAlloc` contract: blocks come from the process heap
// (thread-safe), are aligned as asked and are returned to the heap that made them.
unsafe impl GlobalAlloc for ProcessHeap {
    #[inline]
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        allocate(layout, 0)
    }

    #[inline]
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        allocate(layout, HEAP_ZERO_MEMORY)
    }

    // Inlined at every drop site so that the (constant) alignment test disappears and what
    // is left is one call.
    #[inline(always)]
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: the caller passes a live block of `layout`, which picks the right function.
        unsafe {
            if layout.align() <= MIN_ALIGN {
                free_plain(ptr);
            } else {
                free_aligned(ptr);
            }
        }
    }

    #[inline]
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        // SAFETY: forwarded from the caller, who owns a live block of `layout`.
        unsafe { reallocate(ptr, layout, new_size) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout(size: usize, align: usize) -> Layout {
        Layout::from_size_align(size, align).unwrap()
    }

    #[test]
    fn blocks_have_the_alignment_asked_and_survive_a_realloc() {
        for align in [1, 8, 16, 32, 64, 128, 4096] {
            let l = layout(100, align);
            // SAFETY: `l` is a valid non-zero layout; the block is written within its size
            // and freed once with the layout it was allocated or reallocated with.
            unsafe {
                let p = ProcessHeap.alloc(l);
                assert!(
                    !p.is_null() && (p as usize).is_multiple_of(align),
                    "align {align}"
                );
                for i in 0..100 {
                    p.add(i).write(i as u8);
                }
                let q = ProcessHeap.realloc(p, l, 5000);
                assert!(
                    !q.is_null() && (q as usize).is_multiple_of(align),
                    "align {align}"
                );
                assert!((0..100).all(|i| q.add(i).read() == i as u8));
                let r = ProcessHeap.realloc(q, layout(5000, align), 10);
                assert!(!r.is_null() && (0..10).all(|i| r.add(i).read() == i as u8));
                ProcessHeap.dealloc(r, layout(10, align));
            }
        }
    }

    #[test]
    fn zeroed_blocks_are_zero() {
        for align in [8, 64] {
            let l = layout(777, align);
            // SAFETY: as above.
            unsafe {
                let p = ProcessHeap.alloc_zeroed(l);
                assert!(!p.is_null() && (0..777).all(|i| p.add(i).read() == 0));
                ProcessHeap.dealloc(p, l);
            }
        }
    }
}
