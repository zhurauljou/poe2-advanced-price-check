#[cfg(windows)]
mod imp {
    use crate::files::log_line;
    use crate::hotkeys::parse_win32_hotkey;
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::sync::mpsc::{self, Sender};
    use std::sync::{Arc, OnceLock};
    use std::thread;
    use std::time::Duration;
    use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
    use windows_sys::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData,
    };
    use windows_sys::Win32::System::Memory::{
        GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE,
    };
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER,
        KEY_SET_VALUE, REG_SZ,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    use windows_sys::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        RegisterHotKey, SendInput, UnregisterHotKey, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT,
        KEYEVENTF_KEYUP, VK_CONTROL, VK_ESCAPE, VK_MENU, VK_RETURN,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, GetCursorPos, GetForegroundWindow, GetMessageW, GetWindowTextW,
        PostThreadMessageW, SetForegroundWindow, TranslateMessage, EVENT_SYSTEM_FOREGROUND,
        MSG, WINEVENT_OUTOFCONTEXT, WM_HOTKEY, WM_USER,
    };

    const CF_UNICODETEXT: u32 = 13;
    const ID_MAIN_HOTKEY: i32 = 1;
    const ID_ESC_HOTKEY: i32 = 2;
    const WM_SYNC_STATE: u32 = WM_USER + 42;
    const WM_TEST_HOTKEY: u32 = WM_USER + 43;

    #[derive(Clone, Copy, Debug)]
    pub struct WorkArea {
        pub x: i32,
        pub y: i32,
        pub w: i32,
        pub h: i32,
    }

    pub fn foreground_hwnd() -> isize {
        unsafe { GetForegroundWindow() as isize }
    }

    pub fn focus_window(hwnd: isize) -> bool {
        if hwnd == 0 {
            return false;
        }
        unsafe { SetForegroundWindow(hwnd as HWND) != 0 }
    }

    pub fn show_topmost_noactivate(hwnd: isize) {
        if hwnd == 0 {
            return;
        }
        extern "system" {
            fn SetWindowPos(
                hwnd: HWND,
                hwnd_insert_after: HWND,
                x: i32,
                y: i32,
                cx: i32,
                cy: i32,
                u_flags: u32,
            ) -> i32;
        }
        const HWND_TOPMOST: isize = -1;
        const SWP_NOSIZE: u32 = 0x0001;
        const SWP_NOMOVE: u32 = 0x0002;
        const SWP_NOACTIVATE: u32 = 0x0010;
        const SWP_SHOWWINDOW: u32 = 0x0040;
        unsafe {
            let _ = SetWindowPos(
                hwnd as HWND,
                HWND_TOPMOST as HWND,
                0,
                0,
                0,
                0,
                SWP_SHOWWINDOW | SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
            );
        }
    }

    pub fn hide_hwnd(hwnd: isize) {
        if hwnd == 0 {
            return;
        }
        extern "system" {
            fn ShowWindowAsync(hwnd: HWND, n_cmd_show: i32) -> i32;
        }
        const SW_HIDE: i32 = 0;
        unsafe {
            let _ = ShowWindowAsync(hwnd as HWND, SW_HIDE);
        }
    }

    pub fn window_title(hwnd: isize) -> String {
        if hwnd == 0 {
            return String::new();
        }
        let mut buf = [0u16; 256];
        let n = unsafe { GetWindowTextW(hwnd as HWND, buf.as_mut_ptr(), buf.len() as i32) };
        if n <= 0 {
            String::new()
        } else {
            String::from_utf16_lossy(&buf[..n as usize])
        }
    }

    pub fn cursor_pos() -> (i32, i32) {
        let mut pt = POINT { x: 0, y: 0 };
        unsafe {
            GetCursorPos(&mut pt);
        }
        (pt.x, pt.y)
    }

    pub fn work_area_for_point(x: i32, y: i32) -> WorkArea {
        let pt = POINT { x, y };
        unsafe {
            let mon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                rcMonitor: RECT {
                    left: 0,
                    top: 0,
                    right: 1920,
                    bottom: 1080,
                },
                rcWork: RECT {
                    left: 0,
                    top: 0,
                    right: 1920,
                    bottom: 1040,
                },
                dwFlags: 0,
            };
            GetMonitorInfoW(mon, &mut info);
            let r = info.rcWork;
            WorkArea {
                x: r.left,
                y: r.top,
                w: r.right - r.left,
                h: r.bottom - r.top,
            }
        }
    }

    pub fn trim_working_set() {
        extern "system" {
            fn SetProcessWorkingSetSize(
                h_process: *mut core::ffi::c_void,
                dw_min: usize,
                dw_max: usize,
            ) -> i32;
        }
        unsafe {
            let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
        }
    }

    pub fn is_game_title(title: &str) -> bool {
        title == "Path of Exile 2" || title == "Path of Exile"
    }

    pub fn is_game_running() -> bool {
        extern "system" {
            fn FindWindowW(lp_class_name: *const u16, lp_window_name: *const u16) -> HWND;
        }
        for title in ["Path of Exile 2", "Path of Exile"] {
            let wide: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
            let hwnd = unsafe { FindWindowW(std::ptr::null(), wide.as_ptr()) };
            if !hwnd.is_null() {
                return true;
            }
        }
        false
    }

    fn key_input(vk: u16, up: bool) -> INPUT {
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    wScan: 0,
                    dwFlags: if up { KEYEVENTF_KEYUP } else { 0 },
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }
    }

    fn send_keys(inputs: &[INPUT]) {
        unsafe {
            SendInput(
                inputs.len() as u32,
                inputs.as_ptr(),
                std::mem::size_of::<INPUT>() as i32,
            );
        }
    }

    pub fn read_clipboard_text() -> Option<String> {
        unsafe {
            if OpenClipboard(std::ptr::null_mut()) == 0 {
                return None;
            }
            let h = GetClipboardData(CF_UNICODETEXT);
            if h.is_null() {
                CloseClipboard();
                return None;
            }
            let ptr = GlobalLock(h) as *const u16;
            if ptr.is_null() {
                CloseClipboard();
                return None;
            }
            let mut len = 0usize;
            while *ptr.add(len) != 0 {
                len += 1;
            }
            let s = String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len));
            GlobalUnlock(h);
            CloseClipboard();
            Some(s)
        }
    }

    pub fn write_clipboard_text(text: &str) -> bool {
        let wide: Vec<u16> = OsStr::new(text).encode_wide().chain(Some(0)).collect();
        let bytes = wide.len() * 2;
        unsafe {
            if OpenClipboard(std::ptr::null_mut()) == 0 {
                return false;
            }
            EmptyClipboard();
            let h = GlobalAlloc(GMEM_MOVEABLE, bytes);
            if h.is_null() {
                CloseClipboard();
                return false;
            }
            let dst = GlobalLock(h) as *mut u16;
            if dst.is_null() {
                CloseClipboard();
                return false;
            }
            std::ptr::copy_nonoverlapping(wide.as_ptr(), dst, wide.len());
            GlobalUnlock(h);
            let ok = !SetClipboardData(CF_UNICODETEXT, h).is_null();
            CloseClipboard();
            ok
        }
    }

    pub fn press_copy() {
        send_keys(&[key_input(VK_CONTROL, false)]);
        thread::sleep(Duration::from_millis(15));
        send_keys(&[key_input(b'C' as u16, false)]);
        thread::sleep(Duration::from_millis(30));
        send_keys(&[key_input(b'C' as u16, true)]);
        thread::sleep(Duration::from_millis(10));
        send_keys(&[key_input(VK_CONTROL, true)]);
    }

    pub fn copy_item() -> String {
        thread::sleep(Duration::from_millis(35));
        let prev = read_clipboard_text();
        write_clipboard_text("");
        let mut text = String::new();
        for attempt in 0..2 {
            if !text.is_empty() {
                break;
            }
            press_copy();
            for _ in 0..20 {
                thread::sleep(Duration::from_millis(20));
                if let Some(s) = read_clipboard_text() {
                    if !s.is_empty() {
                        text = s;
                        break;
                    }
                }
            }
            if text.is_empty() {
                log_line(&format!("copy: clipboard empty after attempt {}", attempt + 1));
            }
        }
        if let Some(p) = prev {
            thread::spawn(move || {
                thread::sleep(Duration::from_millis(50));
                write_clipboard_text(&p);
            });
        }
        text
    }

    pub fn whisper_in_game(text: &str, game_hwnd: isize) -> bool {
        let prev = read_clipboard_text();
        write_clipboard_text(text);
        if game_hwnd == 0 {
            log_line("whisper: no game window (press the hotkey in the game first)");
            return false;
        }
        let mut focused = false;
        for i in 0..10 {
            if i > 0 {
                send_keys(&[key_input(VK_MENU, false)]);
            }
            focus_window(game_hwnd);
            if i > 0 {
                send_keys(&[key_input(VK_MENU, true)]);
            }
            thread::sleep(Duration::from_millis(100));
            if foreground_hwnd() == game_hwnd {
                focused = true;
                break;
            }
        }
        if !focused {
            log_line("whisper: could not focus the game window");
            return false;
        }
        thread::sleep(Duration::from_millis(200));
        send_keys(&[key_input(VK_RETURN, false)]);
        thread::sleep(Duration::from_millis(30));
        send_keys(&[key_input(VK_RETURN, true)]);
        thread::sleep(Duration::from_millis(150));
        send_keys(&[key_input(VK_CONTROL, false)]);
        thread::sleep(Duration::from_millis(15));
        send_keys(&[key_input(b'V' as u16, false)]);
        thread::sleep(Duration::from_millis(30));
        send_keys(&[key_input(b'V' as u16, true)]);
        thread::sleep(Duration::from_millis(10));
        send_keys(&[key_input(VK_CONTROL, true)]);
        log_line(&format!("whisper: pasted ({} chars)", text.len()));
        if let Some(p) = prev {
            thread::spawn(move || {
                thread::sleep(Duration::from_millis(1500));
                write_clipboard_text(&p);
            });
        }
        true
    }

    pub fn set_autostart(enabled: bool) {
        let subkey: Vec<u16> = OsStr::new("Software\\Microsoft\\Windows\\CurrentVersion\\Run")
            .encode_wide()
            .chain(Some(0))
            .collect();
        let name: Vec<u16> = OsStr::new("PoE 2 Price Checker")
            .encode_wide()
            .chain(Some(0))
            .collect();
        unsafe {
            let mut hkey: HKEY = std::ptr::null_mut();
            if RegOpenKeyExW(
                HKEY_CURRENT_USER,
                subkey.as_ptr(),
                0,
                KEY_SET_VALUE,
                &mut hkey,
            ) != 0
            {
                return;
            }
            if enabled {
                if let Ok(exe) = std::env::current_exe() {
                    let val: Vec<u16> = OsStr::new(&format!("\"{}\"", exe.display()))
                        .encode_wide()
                        .chain(Some(0))
                        .collect();
                    let _ = RegSetValueExW(
                        hkey,
                        name.as_ptr(),
                        0,
                        REG_SZ,
                        val.as_ptr() as *const u8,
                        (val.len() * 2) as u32,
                    );
                }
            } else {
                let _ = RegDeleteValueW(hkey, name.as_ptr());
            }
            RegCloseKey(hkey);
        }
    }

    // Event-driven hotkey controller (SetWinEventHook + RegisterHotKey — zero polling).
    struct HookState {
        hotkey: String,
        game_only: bool,
        capturing: bool,
        esc_wanted: bool,
        overlay_hwnd: isize,
        compare_hwnd: isize,
    }

    static HOOK_STATE: OnceLock<std::sync::Mutex<HookState>> = OnceLock::new();
    static HOOK_THREAD_ID: OnceLock<u32> = OnceLock::new();

    enum HookCmd {
        Sync,
        TestHotkey(String, Sender<bool>),
    }

    static HOOK_CMD_TX: OnceLock<std::sync::Mutex<Sender<HookCmd>>> = OnceLock::new();

    extern "system" fn win_event_proc(
        _hook: HWINEVENTHOOK,
        _event: u32,
        _hwnd: HWND,
        _id_object: i32,
        _id_child: i32,
        _id_event_thread: u32,
        _dwms_event_time: u32,
    ) {
        if let Some(tid) = HOOK_THREAD_ID.get() {
            unsafe {
                PostThreadMessageW(*tid, WM_SYNC_STATE, 0, 0);
            }
        }
    }

    pub struct HotkeyHandle;

    impl HotkeyHandle {
        pub fn start(
            hotkey: String,
            game_only: bool,
            on_hotkey: Arc<dyn Fn() + Send + Sync>,
            on_esc: Arc<dyn Fn() + Send + Sync>,
            on_game_focus: Arc<dyn Fn(bool) + Send + Sync>,
        ) -> Self {
            let _ = HOOK_STATE.set(std::sync::Mutex::new(HookState {
                hotkey,
                game_only,
                capturing: false,
                esc_wanted: false,
                overlay_hwnd: 0,
                compare_hwnd: 0,
            }));
            let (tx, rx) = mpsc::channel::<HookCmd>();
            let _ = HOOK_CMD_TX.set(std::sync::Mutex::new(tx));

            thread::spawn(move || unsafe {
                extern "system" {
                    fn GetCurrentThreadId() -> u32;
                }
                let tid = GetCurrentThreadId();
                let _ = HOOK_THREAD_ID.set(tid);

                let hook = SetWinEventHook(
                    EVENT_SYSTEM_FOREGROUND,
                    EVENT_SYSTEM_FOREGROUND,
                    std::ptr::null_mut(),
                    Some(win_event_proc),
                    0,
                    0,
                    WINEVENT_OUTOFCONTEXT,
                );

                let mut bound_hk: Option<String> = None;
                let mut esc_bound = false;

                let sync = |bound_hk: &mut Option<String>, esc_bound: &mut bool| {
                    let st = {
                        let g = HOOK_STATE.get().unwrap().lock().unwrap();
                        (
                            g.hotkey.clone(),
                            g.game_only,
                            g.capturing,
                            g.esc_wanted,
                            g.overlay_hwnd,
                            g.compare_hwnd,
                        )
                    };
                    let (hk, game_only, capturing, esc_wanted, overlay_hwnd, compare_hwnd) = st;
                    let fg = foreground_hwnd();
                    let title = window_title(fg);
                    let in_app_or_game = is_game_title(&title)
                        || (overlay_hwnd != 0 && fg == overlay_hwnd)
                        || (compare_hwnd != 0 && fg == compare_hwnd);
                    if fg != 0 && !in_app_or_game {
                        let cb = on_game_focus.clone();
                        thread::spawn(move || cb(false));
                    } else if is_game_title(&title) {
                        let cb = on_game_focus.clone();
                        thread::spawn(move || cb(true));
                    }
                    let want_main = if capturing {
                        false
                    } else if game_only {
                        in_app_or_game
                    } else {
                        true
                    };

                    if want_main {
                        if bound_hk.as_deref() != Some(hk.as_str()) {
                            if bound_hk.is_some() {
                                UnregisterHotKey(std::ptr::null_mut(), ID_MAIN_HOTKEY);
                                *bound_hk = None;
                            }
                            if let Some((mods, vk)) = parse_win32_hotkey(&hk) {
                                if RegisterHotKey(std::ptr::null_mut(), ID_MAIN_HOTKEY, mods, vk)
                                    != 0
                                {
                                    *bound_hk = Some(hk);
                                } else {
                                    log_line(&format!("Failed to register hotkey {hk}"));
                                }
                            }
                        }
                    } else if bound_hk.is_some() {
                        UnregisterHotKey(std::ptr::null_mut(), ID_MAIN_HOTKEY);
                        *bound_hk = None;
                    }

                    if esc_wanted && !*esc_bound {
                        *esc_bound = RegisterHotKey(
                            std::ptr::null_mut(),
                            ID_ESC_HOTKEY,
                            0,
                            VK_ESCAPE as u32,
                        ) != 0;
                    } else if !esc_wanted && *esc_bound {
                        UnregisterHotKey(std::ptr::null_mut(), ID_ESC_HOTKEY);
                        *esc_bound = false;
                    }
                };

                sync(&mut bound_hk, &mut esc_bound);

                let mut msg: MSG = std::mem::zeroed();
                while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                    match msg.message {
                        WM_HOTKEY => {
                            if msg.wParam as i32 == ID_MAIN_HOTKEY {
                                let cb = on_hotkey.clone();
                                thread::spawn(move || cb());
                            } else if msg.wParam as i32 == ID_ESC_HOTKEY {
                                let cb = on_esc.clone();
                                thread::spawn(move || cb());
                            }
                        }
                        WM_SYNC_STATE => {
                            while let Ok(cmd) = rx.try_recv() {
                                match cmd {
                                    HookCmd::Sync => {}
                                    HookCmd::TestHotkey(cand, reply) => {
                                        let was = bound_hk.take();
                                        if was.is_some() {
                                            UnregisterHotKey(std::ptr::null_mut(), ID_MAIN_HOTKEY);
                                        }
                                        let ok = if let Some((mods, vk)) = parse_win32_hotkey(&cand)
                                        {
                                            let r = RegisterHotKey(
                                                std::ptr::null_mut(),
                                                ID_MAIN_HOTKEY,
                                                mods,
                                                vk,
                                            ) != 0;
                                            if r {
                                                UnregisterHotKey(
                                                    std::ptr::null_mut(),
                                                    ID_MAIN_HOTKEY,
                                                );
                                            }
                                            r
                                        } else {
                                            false
                                        };
                                        let _ = reply.send(ok);
                                    }
                                }
                            }
                            sync(&mut bound_hk, &mut esc_bound);
                        }
                        WM_TEST_HOTKEY => {
                            sync(&mut bound_hk, &mut esc_bound);
                        }
                        _ => {
                            TranslateMessage(&msg);
                            DispatchMessageW(&msg);
                        }
                    }
                }
                if bound_hk.is_some() {
                    UnregisterHotKey(std::ptr::null_mut(), ID_MAIN_HOTKEY);
                }
                if esc_bound {
                    UnregisterHotKey(std::ptr::null_mut(), ID_ESC_HOTKEY);
                }
                if !hook.is_null() {
                    UnhookWinEvent(hook);
                }
            });

            Self
        }

        pub fn update(
            &self,
            hotkey: Option<String>,
            game_only: Option<bool>,
            capturing: Option<bool>,
            esc_wanted: Option<bool>,
            overlay_hwnd: Option<isize>,
            compare_hwnd: Option<isize>,
        ) {
            if let Some(m) = HOOK_STATE.get() {
                let mut g = m.lock().unwrap();
                if let Some(hk) = hotkey {
                    g.hotkey = hk;
                }
                if let Some(go) = game_only {
                    g.game_only = go;
                }
                if let Some(cap) = capturing {
                    g.capturing = cap;
                }
                if let Some(esc) = esc_wanted {
                    g.esc_wanted = esc;
                }
                if let Some(h) = overlay_hwnd {
                    g.overlay_hwnd = h;
                }
                if let Some(ch) = compare_hwnd {
                    g.compare_hwnd = ch;
                }
            }
            if let Some(tx) = HOOK_CMD_TX.get() {
                let _ = tx.lock().unwrap().send(HookCmd::Sync);
            }
            if let Some(tid) = HOOK_THREAD_ID.get() {
                unsafe {
                    PostThreadMessageW(*tid, WM_SYNC_STATE, 0, 0);
                }
            }
        }

        pub fn test_register(&self, hk: &str) -> bool {
            let (rtx, rrx) = mpsc::channel();
            if let Some(tx) = HOOK_CMD_TX.get() {
                if tx
                    .lock()
                    .unwrap()
                    .send(HookCmd::TestHotkey(hk.to_string(), rtx))
                    .is_err()
                {
                    return false;
                }
            } else {
                return false;
            }
            if let Some(tid) = HOOK_THREAD_ID.get() {
                unsafe {
                    PostThreadMessageW(*tid, WM_SYNC_STATE, 0, 0);
                }
            }
            rrx.recv_timeout(Duration::from_secs(1)).unwrap_or(false)
        }
    }
}

#[cfg(windows)]
pub use imp::*;

#[cfg(not(windows))]
mod stub {
    use std::sync::Arc;
    #[derive(Clone, Copy, Debug)]
    pub struct WorkArea {
        pub x: i32,
        pub y: i32,
        pub w: i32,
        pub h: i32,
    }
    pub fn foreground_hwnd() -> isize { 0 }
    pub fn focus_window(_hwnd: isize) -> bool { false }
    pub fn show_topmost_noactivate(_hwnd: isize) {}
    pub fn hide_hwnd(_hwnd: isize) {}
    pub fn window_title(_hwnd: isize) -> String { String::new() }
    pub fn is_game_running() -> bool { false }
    pub fn cursor_pos() -> (i32, i32) { (400, 300) }
    pub fn work_area_for_point(_x: i32, _y: i32) -> WorkArea { WorkArea { x: 0, y: 0, w: 1920, h: 1080 } }
    pub fn trim_working_set() {}
    pub fn write_clipboard_text(_text: &str) -> bool { false }
    pub fn copy_item() -> String { String::new() }
    pub fn whisper_in_game(_text: &str, _game_hwnd: isize) -> bool { false }
    pub fn set_autostart(_enabled: bool) {}
    pub struct HotkeyHandle;
    impl HotkeyHandle {
        pub fn start(_hk: String, _go: bool, _on_hk: Arc<dyn Fn() + Send + Sync>, _on_esc: Arc<dyn Fn() + Send + Sync>, _on_game_focus: Arc<dyn Fn(bool) + Send + Sync>) -> Self { Self }
        pub fn update(&self, _hk: Option<String>, _go: Option<bool>, _cap: Option<bool>, _esc: Option<bool>, _ow: Option<isize>, _cw: Option<isize>) {}
        pub fn test_register(&self, _hk: &str) -> bool { false }
    }
}

#[cfg(not(windows))]
pub use stub::*;
