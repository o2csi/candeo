//! The application in front, for the `app` trigger of automations (#476,
//! `docs/design/inputs-and-automations.md` §3.7): its program's file name, and
//! nothing else. No function here gives a window's title.

/// The program whose window is in front, or `None` when there is no such window
/// or its program has no name to read.
pub fn front() -> Option<String> {
    imp::front()
}

/// Whether the trigger can apply here. No window is read to know it.
#[tauri::command]
pub fn front_available() -> bool {
    cfg!(windows)
}

/// The programs that have a window someone can switch to now, Candeo left out,
/// for someone to pick one.
#[tauri::command(async)]
pub fn open_applications() -> Vec<String> {
    once_each(imp::open())
}

/// Each program once, however many windows it has, in order.
fn once_each(mut names: Vec<String>) -> Vec<String> {
    names.sort_by_key(|name| folded(name));
    names.dedup_by_key(|name| folded(name));
    names
}

/// A program's name as two are compared: Windows ignores case in file names.
pub fn folded(name: &str) -> String {
    name.to_uppercase()
}

/// Whether `name` can be a program's file name.
pub fn valid_name(name: &str) -> bool {
    let refused = |c: char| c.is_control() || r#"<>:"/\|?*"#.contains(c);
    !name.is_empty()
        && name.trim() == name
        && name.chars().count() <= 255
        && !name.contains(refused)
}

/// The process a window stands for: the frame Windows puts around a Store
/// application gives the only other one it has inside, any other window its own.
#[cfg_attr(not(windows), allow(dead_code))]
fn owner(own: u32, frame: bool, inside: impl FnOnce() -> Vec<u32>) -> Option<u32> {
    if !frame {
        return Some(own);
    }
    let mut others = inside();
    others.retain(|pid| *pid != own && *pid != 0);
    others.sort_unstable();
    others.dedup();
    match others[..] {
        [only] => Some(only),
        _ => None,
    }
}

#[cfg(windows)]
mod imp {
    use windows_sys::core::BOOL;
    use windows_sys::Win32::Foundation::{CloseHandle, HWND, LPARAM};
    use windows_sys::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumChildWindows, EnumWindows, GetForegroundWindow, GetWindow, GetWindowLongW,
        GetWindowThreadProcessId, IsWindowVisible, GWL_EXSTYLE, GW_OWNER, WS_EX_APPWINDOW,
        WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    };

    use super::{folded, owner};

    /// Whose windows hold the Store applications.
    const FRAME: &str = "APPLICATIONFRAMEHOST.EXE";

    pub fn front() -> Option<String> {
        // SAFETY: no arguments; it returns null when no window is in front.
        let window = unsafe { GetForegroundWindow() };
        if window.is_null() {
            return None;
        }
        program(window).map(|(_, name)| name)
    }

    pub fn open() -> Vec<String> {
        let mut windows: Vec<HWND> = Vec::new();
        // SAFETY: `collect` reads its argument as the vector passed here, which
        // outlives the call.
        unsafe { EnumWindows(Some(collect), std::ptr::from_mut(&mut windows) as LPARAM) };
        windows
            .into_iter()
            .filter(|&window| switched_to(window))
            .filter_map(program)
            .filter(|(pid, _)| *pid != std::process::id())
            .map(|(_, name)| name)
            .collect()
    }

    /// The program a window stands for, and its process.
    fn program(window: HWND) -> Option<(u32, String)> {
        let own = process(window)?;
        let name = file_name(own)?;
        // The window may have closed meanwhile, and its process's number have
        // gone to another one.
        if process(window) != Some(own) {
            return None;
        }
        let frame = folded(&name) == FRAME;
        let pid = owner(own, frame, || inside(window))?;
        let name = if frame { file_name(pid)? } else { name };
        Some((pid, name))
    }

    fn process(window: HWND) -> Option<u32> {
        let mut pid = 0;
        // SAFETY: `pid` is written by the call, which leaves it alone for a window
        // that is gone.
        unsafe { GetWindowThreadProcessId(window, &mut pid) };
        (pid != 0).then_some(pid)
    }

    /// The processes of the windows inside `window`.
    fn inside(window: HWND) -> Vec<u32> {
        let mut windows: Vec<HWND> = Vec::new();
        // SAFETY: as for `EnumWindows` above.
        unsafe {
            EnumChildWindows(
                window,
                Some(collect),
                std::ptr::from_mut(&mut windows) as LPARAM,
            )
        };
        windows.into_iter().filter_map(process).collect()
    }

    unsafe extern "system" fn collect(window: HWND, into: LPARAM) -> BOOL {
        // SAFETY: both callers pass a `Vec<HWND>` nothing else holds meanwhile.
        unsafe { (*(into as *mut Vec<HWND>)).push(window) };
        1
    }

    /// Whether someone can switch to this window: one they see, of no other window
    /// and taking the focus unless it asks for its own button, and neither a palette nor one Windows
    /// hides, as those of a suspended application. Close to what Alt+Tab shows,
    /// whose own rule Windows does not publish.
    fn switched_to(window: HWND) -> bool {
        let mut cloaked = 0u32;
        // SAFETY: a window that is gone fails each call, which writes nothing;
        // `cloaked` has the size given.
        unsafe {
            let style = GetWindowLongW(window, GWL_EXSTYLE) as u32;
            IsWindowVisible(window) != 0
                && (style & WS_EX_APPWINDOW != 0
                    || (GetWindow(window, GW_OWNER).is_null() && style & WS_EX_NOACTIVATE == 0))
                && style & WS_EX_TOOLWINDOW == 0
                && {
                    let read = DwmGetWindowAttribute(
                        window,
                        DWMWA_CLOAKED as u32,
                        std::ptr::from_mut(&mut cloaked).cast(),
                        std::mem::size_of::<u32>() as u32,
                    );
                    read == 0 && cloaked == 0
                }
        }
    }

    /// The file name of a process's program. Windows gives a program run as
    /// administrator too, and refuses its own services.
    fn file_name(pid: u32) -> Option<String> {
        // SAFETY: the handle is closed below, on every path.
        let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if process.is_null() {
            return None;
        }
        // The longest path Windows has.
        let mut path = vec![0u16; 32_768];
        let mut length = path.len() as u32;
        // SAFETY: `path` has `length` units, and the call writes how many it used.
        let read =
            unsafe { QueryFullProcessImageNameW(process, 0, path.as_mut_ptr(), &mut length) };
        // SAFETY: opened above, and used no more.
        unsafe { CloseHandle(process) };
        if read == 0 {
            return None;
        }
        let path = String::from_utf16(path.get(..length as usize)?).ok()?;
        let name = path.rsplit('\\').next()?;
        (!name.is_empty()).then(|| name.to_owned())
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn front() -> Option<String> {
        None
    }

    pub fn open() -> Vec<String> {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_is_listed_once_whatever_its_case() {
        let names = ["Zed.exe", "code.exe", "Code.exe", "brave.exe", "zed.exe"];
        let listed = once_each(names.map(String::from).to_vec());
        assert_eq!(listed, ["brave.exe", "code.exe", "Zed.exe"]);
    }

    #[test]
    fn a_name_is_one_windows_gives_a_file() {
        for name in ["Code.exe", "é t.exe", "a", &"é".repeat(255)] {
            assert!(valid_name(name), "{name}");
        }
        let long = "é".repeat(256);
        for name in [
            "",
            " ",
            " a.exe",
            "a.exe ",
            "b/a.exe",
            r"b\a.exe",
            "c:a.exe",
            "a?.exe",
            "a*.exe",
            "a\u{7}.exe",
            &long,
        ] {
            assert!(!valid_name(name), "{name:?}");
        }
    }

    /// The frame of a Store application is no application: the one inside is.
    #[test]
    fn a_frame_stands_for_the_one_program_inside() {
        let unread = || unreachable!("not a frame");
        assert_eq!(owner(7, false, unread), Some(7));
        assert_eq!(owner(7, true, || vec![7, 9, 7, 9]), Some(9));
        assert_eq!(owner(7, true, || vec![7]), None);
        assert_eq!(owner(7, true, || vec![7, 9, 12]), None);
    }
}
