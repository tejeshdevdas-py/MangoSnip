//! Own plain Print Screen even when Windows has reserved the normal hotkey.
use std::{cell::Cell, io, ptr, sync::mpsc, thread};
use windows_sys::Win32::{
    Foundation::{LPARAM, LRESULT, WPARAM},
    System::{LibraryLoader::GetModuleHandleW, Threading::GetCurrentThreadId},
    UI::{
        Input::KeyboardAndMouse::{
            GetAsyncKeyState, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT, VK_SNAPSHOT,
        },
        WindowsAndMessaging::{
            CallNextHookEx, GetMessageW, HC_ACTION, KBDLLHOOKSTRUCT, LLKHF_ALTDOWN, MSG,
            PM_NOREMOVE, PeekMessageW, PostThreadMessageW, SetWindowsHookExW, UnhookWindowsHookEx,
            WH_KEYBOARD_LL, WM_APP, WM_KEYDOWN, WM_KEYUP, WM_QUIT, WM_SYSKEYDOWN, WM_SYSKEYUP,
        },
    },
};

/// Keep each press, repeats and release together even if modifiers change mid-press.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Press {
    #[default]
    Up,
    Capture,
    Pass,
}

impl Press {
    fn consume(&mut self, message: u32, start: impl FnOnce() -> bool) -> bool {
        match message {
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                if *self == Self::Up {
                    *self = if message == WM_KEYDOWN && start() {
                        Self::Capture
                    } else {
                        Self::Pass
                    };
                }
                *self == Self::Capture
            }
            WM_KEYUP | WM_SYSKEYUP => std::mem::take(self) == Self::Capture,
            _ => false,
        }
    }
}

thread_local! {
    static PRINT_SCREEN: Cell<Press> = const { Cell::new(Press::Up) };
}

fn modified(flags: u32, down: impl FnMut(u16) -> bool) -> bool {
    flags & LLKHF_ALTDOWN != 0
        || [VK_SHIFT, VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN]
            .into_iter()
            .any(down)
}

unsafe extern "system" fn filter(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    // Windows supplies a KBDLLHOOKSTRUCT for HC_ACTION only. Ignore all other keys.
    if code == HC_ACTION as i32 {
        let key = unsafe { &*(l as *const KBDLLHOOKSTRUCT) };
        if key.vkCode == u32::from(VK_SNAPSHOT) {
            let mut press = PRINT_SCREEN.get();
            let consume = press.consume(w as u32, || {
                // Return promptly to Windows. Wake the app outside the callback.
                !modified(key.flags, |vk| unsafe {
                    GetAsyncKeyState(i32::from(vk)) < 0
                }) && unsafe { PostThreadMessageW(GetCurrentThreadId(), WM_APP, 0, 0) != 0 }
            });
            PRINT_SCREEN.set(press);
            if consume {
                return 1;
            }
        }
    }
    unsafe { CallNextHookEx(ptr::null_mut(), code, w, l) }
}

/// Windows dispatches low-level hooks on the installing thread. Use a dedicated
/// message loop so file dialogs and rendering cannot stall keyboard input.
pub struct Listener {
    id: u32,
    worker: Option<thread::JoinHandle<()>>,
}

impl Listener {
    pub fn install(capture: impl Fn() + Send + 'static) -> io::Result<Self> {
        let (ready, installed) = mpsc::sync_channel(1);
        let worker = thread::Builder::new()
            .name("print-screen".into())
            .spawn(move || {
                let mut message = MSG::default();
                // Create the message queue before publishing the thread ID to Drop.
                unsafe { PeekMessageW(&mut message, ptr::null_mut(), 0, 0, PM_NOREMOVE) };
                let hook = unsafe {
                    SetWindowsHookExW(
                        WH_KEYBOARD_LL,
                        Some(filter),
                        GetModuleHandleW(ptr::null()),
                        0,
                    )
                };
                if hook.is_null() {
                    let _ = ready.send(Err(io::Error::last_os_error()));
                    return;
                }
                if ready.send(Ok(unsafe { GetCurrentThreadId() })).is_ok() {
                    while unsafe { GetMessageW(&mut message, ptr::null_mut(), 0, 0) } > 0 {
                        if message.message == WM_APP {
                            capture();
                        }
                    }
                }
                unsafe { UnhookWindowsHookEx(hook) };
            })?;
        let id = installed.recv().map_err(io::Error::other)??;
        Ok(Self {
            id,
            worker: Some(worker),
        })
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        if let Some(worker) = self.worker.take()
            && !worker.is_finished()
            && unsafe { PostThreadMessageW(self.id, WM_QUIT, 0, 0) } != 0
        {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leave_system_and_modified_shortcuts_alone() {
        assert!(!modified(0, |_| false));
        assert!(modified(LLKHF_ALTDOWN, |_| false));
        for held in [VK_SHIFT, VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN] {
            assert!(modified(0, |key| key == held));
        }
    }

    #[test]
    fn one_capture_per_press_with_repeats_and_release_suppressed() {
        let mut press = Press::Up;
        assert!(press.consume(WM_KEYDOWN, || true));
        assert!(press.consume(WM_KEYDOWN, || unreachable!()));
        assert!(press.consume(WM_SYSKEYDOWN, || unreachable!()));
        assert!(press.consume(WM_SYSKEYUP, || unreachable!()));
        assert!(press.consume(WM_KEYDOWN, || true));
        assert!(press.consume(WM_KEYUP, || unreachable!()));
        assert!(!press.consume(WM_KEYUP, || unreachable!()));
    }

    #[test]
    fn modified_or_undeliverable_presses_belong_to_windows_until_release() {
        let mut press = Press::Up;
        assert!(!press.consume(WM_SYSKEYDOWN, || unreachable!()));
        assert!(!press.consume(WM_KEYDOWN, || unreachable!()));
        assert!(!press.consume(WM_KEYUP, || unreachable!()));
        assert!(!press.consume(WM_KEYDOWN, || false));
        assert!(!press.consume(WM_KEYDOWN, || unreachable!()));
        assert!(!press.consume(WM_SYSKEYUP, || unreachable!()));
        assert!(press.consume(WM_KEYDOWN, || true));
    }
}
