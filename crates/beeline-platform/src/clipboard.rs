//! Putting text on the Windows clipboard.

use std::time::Duration;

use windows::Win32::Foundation::{GlobalFree, HANDLE, HWND};
use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};

/// `CF_UNICODETEXT`: UTF-16 text ending in a 0.
const CF_UNICODETEXT: u32 = 13;

/// Replaces the clipboard contents with `text`, owned by `owner`.
/// Another app may hold the clipboard for a moment, so this tries three times
/// over ~20 ms. Returns `false` if it couldn't.
pub(crate) fn set_text(owner: HWND, text: &str) -> bool {
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    for attempt in 0..3 {
        if attempt > 0 {
            std::thread::sleep(Duration::from_millis(10));
        }
        // SAFETY: `owner` is a window of this process; a successful open is
        // paired with the CloseClipboard below.
        if unsafe { OpenClipboard(Some(owner)) }.is_ok() {
            let copied = put(&wide);
            // SAFETY: this thread opened the clipboard just above.
            let _ = unsafe { CloseClipboard() };
            return copied;
        }
    }
    false
}

/// Fills the open clipboard. Call only between OpenClipboard and CloseClipboard.
fn put(wide: &[u16]) -> bool {
    // SAFETY: the caller has the clipboard open on this thread.
    if unsafe { EmptyClipboard() }.is_err() {
        return false;
    }
    // SAFETY: allocates a movable global block of the given size; no pointers involved.
    let Ok(memory) = (unsafe { GlobalAlloc(GMEM_MOVEABLE, std::mem::size_of_val(wide)) }) else {
        return false;
    };
    // SAFETY: `memory` is the valid block allocated above.
    let target = unsafe { GlobalLock(memory) }.cast::<u16>();
    if target.is_null() {
        // SAFETY: `memory` is ours and not handed to the clipboard.
        let _ = unsafe { GlobalFree(Some(memory)) };
        return false;
    }
    // SAFETY: `target` points to the locked block of exactly `wide.len()` u16s
    // (GlobalAlloc returns memory aligned for any type), and the two regions are
    // distinct allocations. The block is unlocked right after the copy.
    unsafe {
        std::ptr::copy_nonoverlapping(wide.as_ptr(), target, wide.len());
        let _ = GlobalUnlock(memory);
    }
    // SAFETY: on success the system owns `memory`; on failure it is still ours to free.
    if unsafe { SetClipboardData(CF_UNICODETEXT, Some(HANDLE(memory.0))) }.is_ok() {
        return true;
    }
    // SAFETY: the clipboard refused the block, so it is still ours.
    let _ = unsafe { GlobalFree(Some(memory)) };
    false
}
