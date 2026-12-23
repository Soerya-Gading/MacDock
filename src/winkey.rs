//! The Windows key opens Spotlight (Settings › "Windows key opens Spotlight", off by default).
//!
//! A tap of Win on its own, with no other key between its press and release, normally opens Start. A
//! low-level keyboard hook on a thread of its own watches for that tap; on the release it sends the unassigned
//! VK 0xE8 first (as the Alt+Tab switcher does for Alt), so Windows sees a Win shortcut and keeps Start shut,
//! and asks the main thread for Spotlight. Win with any other key (Win+E, Win+Shift+S, Win+L) is left alone.
//! Ctrl+Esc still opens Start.
//!
//! Win+S opens Spotlight instead of Windows Search with a setting of its own: the hook keeps the S from Windows.
//! Win+Shift+S (a screenshot) and any other modifier pass.
//!
//! The hook is installed the first time the setting is on and stays; with the setting off it passes every key
//! straight on.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

static ON: AtomicBool = AtomicBool::new(false);
static WIN_S: AtomicBool = AtomicBool::new(false);
/// the S of a Win+S we took is down: its repeats and its release are ours too
static S_TAKEN: AtomicBool = AtomicBool::new(false);
static INSTALLED: AtomicBool = AtomicBool::new(false);
/// the thread whose message loop turns WM_HOTKEY into Spotlight
static MAIN_THREAD: AtomicU32 = AtomicU32::new(0);
/// a Win key is down
static HELD: AtomicBool = AtomicBool::new(false);
/// another key went down while it was
static COMBO: AtomicBool = AtomicBool::new(false);

/// Call on the main thread, at start and whenever the setting changes.
pub fn set(tap: bool, win_s: bool) {
    ON.store(tap, Ordering::Relaxed);
    WIN_S.store(win_s, Ordering::Relaxed);
    if !(tap || win_s) || INSTALLED.swap(true, Ordering::Relaxed) {
        return;
    }
    MAIN_THREAD.store(unsafe { GetCurrentThreadId() }, Ordering::Relaxed);
    std::thread::spawn(|| unsafe {
        let Ok(hinst) = GetModuleHandleW(None) else { return };
        let Ok(hook) = SetWindowsHookExW(WH_KEYBOARD_LL, Some(kb_proc), hinst, 0) else {
            INSTALLED.store(false, Ordering::Relaxed);
            return;
        };
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        let _ = UnhookWindowsHookEx(hook);
    });
}

/// What a key event means for the Win tap. `win`: the key is a Win key; `down`: pressed (not released).
/// Returns true when this event ends a lone tap of Win.
fn step(win: bool, down: bool) -> bool {
    match (win, down) {
        (true, true) => {
            if !HELD.swap(true, Ordering::Relaxed) {
                COMBO.store(false, Ordering::Relaxed); // a fresh press (auto-repeat keeps HELD)
            }
            false
        }
        (true, false) => HELD.swap(false, Ordering::Relaxed) && !COMBO.load(Ordering::Relaxed),
        (false, true) => {
            if HELD.load(Ordering::Relaxed) {
                COMBO.store(true, Ordering::Relaxed);
            }
            false
        }
        (false, false) => false,
    }
}

/// What to do with an S: (keep it from Windows, open Spotlight). `win` / `other`: a Win key is down / Shift, Ctrl
/// or Alt is.
fn step_s(down: bool, win: bool, other: bool) -> (bool, bool) {
    if !down {
        return (S_TAKEN.swap(false, Ordering::Relaxed), false);
    }
    if S_TAKEN.load(Ordering::Relaxed) {
        return (true, false); // auto-repeat
    }
    let take = win && !other;
    S_TAKEN.store(take, Ordering::Relaxed);
    (take, take)
}

fn open_spotlight() {
    unsafe {
        let _ = PostThreadMessageW(MAIN_THREAD.load(Ordering::Relaxed), WM_HOTKEY, WPARAM(2), LPARAM(0));
    }
}

fn key_input(vk: u16, up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT { wVk: VIRTUAL_KEY(vk), dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) }, ..Default::default() },
        },
    }
}

unsafe extern "system" fn kb_proc(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let (tap, win_s) = (ON.load(Ordering::Relaxed), WIN_S.load(Ordering::Relaxed));
    if code < 0 || !(tap || win_s) {
        return CallNextHookEx(HHOOK::default(), code, wp, lp);
    }
    let k = &*(lp.0 as *const KBDLLHOOKSTRUCT);
    if k.flags.0 & LLKHF_INJECTED.0 != 0 {
        return CallNextHookEx(HHOOK::default(), code, wp, lp); // our own 0xE8, or another tool's keys
    }
    let vk = k.vkCode as u16;
    let win = vk == VK_LWIN.0 || vk == VK_RWIN.0;
    let down = matches!(wp.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
    if vk == VK_S.0 && (win_s || S_TAKEN.load(Ordering::Relaxed)) {
        // the real key state, not HELD: a Win release the hook never saw (Win+L) must not turn a typed S into this
        let held = |k: VIRTUAL_KEY| GetAsyncKeyState(k.0 as i32) < 0;
        let (take, open) = step_s(down, held(VK_LWIN) || held(VK_RWIN), held(VK_SHIFT) || held(VK_CONTROL) || held(VK_MENU));
        if open {
            // Windows sees no S, so without another key the release of Win would open Start
            SendInput(&[key_input(0xE8, false), key_input(0xE8, true)], size_of::<INPUT>() as i32);
            open_spotlight();
        }
        if take {
            step(win, down); // still a shortcut to the lone-tap watch
            return LRESULT(1);
        }
    }
    if step(win, down) && tap {
        // a key between Win's press and release makes it a shortcut, so Start stays shut
        SendInput(&[key_input(0xE8, false), key_input(0xE8, true)], size_of::<INPUT>() as i32);
        open_spotlight();
    }
    CallNextHookEx(HHOOK::default(), code, wp, lp)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn win_s_is_taken_whole_and_other_s_keys_pass() {
        assert_eq!(step_s(true, true, false), (true, true));
        assert_eq!(step_s(true, true, false), (true, false)); // auto-repeat
        assert_eq!(step_s(false, false, false), (true, false)); // Win let go first: the release is still ours
        assert_eq!(step_s(true, false, false), (false, false)); // typing
        assert_eq!(step_s(false, false, false), (false, false));
        assert_eq!(step_s(true, true, true), (false, false)); // Win+Shift+S
        assert_eq!(step_s(false, true, true), (false, false));
    }

    #[test]
    fn only_a_lone_tap_counts() {
        // tap
        assert!(!step(true, true));
        assert!(!step(true, true)); // auto-repeat
        assert!(step(true, false));
        // Win+E
        assert!(!step(true, true));
        assert!(!step(false, true));
        assert!(!step(false, false));
        assert!(!step(true, false));
        // a stray release with nothing held
        assert!(!step(true, false));
        // the next tap after a shortcut counts again
        assert!(!step(true, true));
        assert!(step(true, false));
    }
}
