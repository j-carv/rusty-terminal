//! `rusty-setup.exe` from the outside. A plain build carries no package, so these check what
//! the installer does then: `/quiet` fails, and the window opens, survives "Install" (which
//! has nothing to install) and closes with Esc.

use std::process::Command;

const EXE: &str = env!("CARGO_BIN_EXE_rusty-setup");

#[test]
fn quiet_without_a_package_fails() {
    let status = Command::new(EXE).arg("/quiet").status().expect("run");
    assert!(!status.success(), "nothing to install is not a success");
}

#[cfg(windows)]
#[allow(dead_code)]
#[path = "../../src/sys/mod.rs"]
mod sys;

#[cfg(windows)]
mod window {
    use super::sys::{to_wide, user32};
    use super::EXE;
    use std::process::{Child, Command};
    use std::ptr::null;
    use std::time::{Duration, Instant};

    const VK_RETURN: usize = 0x0D;
    const VK_ESCAPE: usize = 0x1B;

    fn find() -> Option<user32::Hwnd> {
        let class = to_wide("RustySetup");
        // SAFETY: a NUL-terminated class name; no window name.
        let hwnd = unsafe { user32::FindWindowW(class.as_ptr(), null()) };
        // SAFETY: plain query on a handle the system just gave.
        (!hwnd.is_null() && unsafe { user32::IsWindowVisible(hwnd) } != 0).then_some(hwnd)
    }

    fn wait_for_window() -> user32::Hwnd {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            if let Some(hwnd) = find() {
                return hwnd;
            }
            assert!(
                Instant::now() < deadline,
                "the installer window never showed"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn press(hwnd: user32::Hwnd, vk: usize) {
        // SAFETY: posting a key to a window; nothing is borrowed.
        unsafe { user32::PostMessageW(hwnd, user32::WM_KEYDOWN, vk, 0) };
    }

    fn exits(child: &mut Child, within: Duration) -> bool {
        let deadline = Instant::now() + within;
        while Instant::now() < deadline {
            if child.try_wait().expect("wait").is_some() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        false
    }

    #[test]
    fn the_window_opens_survives_an_install_with_no_package_and_closes_with_esc() {
        let mut child = Command::new(EXE).spawn().expect("run");
        let hwnd = wait_for_window();
        press(hwnd, VK_RETURN);
        assert!(
            !exits(&mut child, Duration::from_millis(700)),
            "a failed install keeps the window, to say what happened"
        );
        press(hwnd, VK_ESCAPE);
        let closed = exits(&mut child, Duration::from_secs(20));
        if !closed {
            let _ = child.kill();
        }
        assert!(closed, "Esc closes the installer");
    }
}
