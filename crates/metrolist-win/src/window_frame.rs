use crate::error::Result;
use tokio::sync::mpsc;

pub const THUMB_BTN_PREV_ID: u32 = 1001;
pub const THUMB_BTN_PLAY_PAUSE_ID: u32 = 1002;
pub const THUMB_BTN_NEXT_ID: u32 = 1003;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskbarCommand {
    Previous,
    PlayPause,
    Next,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TaskbarThumbState {
    pub is_playing: bool,
    pub can_previous: bool,
    pub can_next: bool,
    pub progress: Option<f32>,
}

#[derive(Clone)]
pub struct TaskbarIcons {
    pub prev: Vec<u8>,
    pub play: Vec<u8>,
    pub pause: Vec<u8>,
    pub next: Vec<u8>,
}

#[cfg(windows)]
mod imp {
    use super::*;
    use crate::error::WinError;
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::Graphics::Dwm::{
        DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
        DwmExtendFrameIntoClientArea, DwmSetWindowAttribute,
    };
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
        CoUninitialize,
    };
    use windows::Win32::UI::Controls::MARGINS;
    use windows::Win32::UI::Shell::{
        ITaskbarList3, TBPF_NOPROGRESS, TBPF_NORMAL, TBPF_PAUSED, THB_FLAGS, THB_ICON, THB_TOOLTIP,
        THBF_DISABLED, THBF_ENABLED, THUMBBUTTON, TaskbarList,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CallWindowProcW, CreateIconFromResourceEx, DestroyIcon, GWL_EXSTYLE, GWLP_WNDPROC,
        GetWindowLongPtrW, HICON, LR_DEFAULTSIZE, LR_SHARED, RegisterWindowMessageW, SendMessageW,
        SetWindowLongPtrW, WM_COMMAND, WM_SETICON, WNDPROC, WS_EX_LAYERED, WS_EX_TOOLWINDOW,
        WS_EX_TRANSPARENT,
    };
    use windows::core::HSTRING;

    const THBN_CLICKED_HIWORD: u16 = 0x1800;

    /// Applies DWM dark/light frame hint, Windows 11 rounded corners, and 1 px frame extension on window creation.
    pub fn apply_dwm_frame_styling(hwnd_raw: isize, dark: bool) -> Result<()> {
        let hwnd = HWND(hwnd_raw as *mut core::ffi::c_void);
        let dark_val: i32 = if dark { 1 } else { 0 };
        // DWM_WINDOW_CORNER_PREFERENCE::DWMWCP_ROUND = 2
        let corner_round: u32 = 2;
        let margins = MARGINS {
            cxLeftWidth: 0,
            cxRightWidth: 0,
            cyTopHeight: 0,
            cyBottomHeight: 1,
        };
        unsafe {
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                (&dark_val as *const i32).cast(),
                std::mem::size_of::<i32>() as u32,
            );
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                (&corner_round as *const u32).cast(),
                std::mem::size_of::<u32>() as u32,
            );
            let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
        }
        Ok(())
    }

    /// Updates DWM immersive dark mode without re-extending client frame margins (avoids titlebar flicker).
    pub fn update_dwm_dark_mode(hwnd_raw: isize, dark: bool) -> Result<()> {
        let hwnd = HWND(hwnd_raw as *mut core::ffi::c_void);
        let dark_val: i32 = if dark { 1 } else { 0 };
        unsafe {
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                (&dark_val as *const i32).cast(),
                std::mem::size_of::<i32>() as u32,
            );
        }
        Ok(())
    }

    /// Enables or disables WS_EX_TRANSPARENT mouse click-through on an overlay HWND.
    pub fn set_window_click_through(hwnd_raw: isize, click_through: bool) -> Result<()> {
        let hwnd = HWND(hwnd_raw as *mut core::ffi::c_void);
        unsafe {
            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            let next = if click_through {
                ex | (WS_EX_LAYERED.0 as isize) | (WS_EX_TRANSPARENT.0 as isize)
            } else {
                ex & !(WS_EX_TRANSPARENT.0 as isize)
            };
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, next);
        }
        Ok(())
    }

    /// Marks an overlay window as `WS_EX_TOOLWINDOW` so it stays off the Windows taskbar / Alt-Tab.
    pub fn set_window_toolwindow(hwnd_raw: isize, toolwindow: bool) -> Result<()> {
        let hwnd = HWND(hwnd_raw as *mut core::ffi::c_void);
        unsafe {
            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            let next = if toolwindow {
                ex | (WS_EX_TOOLWINDOW.0 as isize)
            } else {
                ex & !(WS_EX_TOOLWINDOW.0 as isize)
            };
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, next);
        }
        Ok(())
    }

    /// Loads an HICON from `.ico` file bytes (picking largest directory entry if valid ICO).
    pub fn hicon_from_ico_bytes(ico_bytes: &[u8], width: i32, height: i32) -> Option<isize> {
        if ico_bytes.len() < 22 {
            return None;
        }
        let count = u16::from_le_bytes([ico_bytes[4], ico_bytes[5]]) as usize;
        if count == 0 {
            return None;
        }
        let mut best_offset = 0usize;
        let mut best_size = 0usize;
        let mut best_dim = 0u32;
        for i in 0..count {
            let off = 6 + i * 16;
            if off + 16 > ico_bytes.len() {
                break;
            }
            let w = if ico_bytes[off] == 0 {
                256
            } else {
                u32::from(ico_bytes[off])
            };
            let h = if ico_bytes[off + 1] == 0 {
                256
            } else {
                u32::from(ico_bytes[off + 1])
            };
            let bytes_in_res =
                u32::from_le_bytes(ico_bytes[off + 8..off + 12].try_into().ok()?) as usize;
            let image_offset =
                u32::from_le_bytes(ico_bytes[off + 12..off + 16].try_into().ok()?) as usize;
            if image_offset + bytes_in_res <= ico_bytes.len() && w * h >= best_dim {
                best_dim = w * h;
                best_offset = image_offset;
                best_size = bytes_in_res;
            }
        }
        if best_size == 0 {
            return None;
        }
        let slice = &ico_bytes[best_offset..best_offset + best_size];
        let hicon = unsafe {
            CreateIconFromResourceEx(
                slice,
                true,
                0x0003_0000,
                width,
                height,
                LR_DEFAULTSIZE | LR_SHARED,
            )
            .ok()?
        };
        Some(hicon.0 as isize)
    }

    pub fn set_window_ico(hwnd_raw: isize, ico_bytes: &[u8]) {
        let hwnd = HWND(hwnd_raw as *mut core::ffi::c_void);
        if let Some(big) = hicon_from_ico_bytes(ico_bytes, 64, 64) {
            unsafe {
                let _ = SendMessageW(hwnd, WM_SETICON, Some(WPARAM(1)), Some(LPARAM(big)));
            }
        }
        if let Some(small) = hicon_from_ico_bytes(ico_bytes, 16, 16) {
            unsafe {
                let _ = SendMessageW(hwnd, WM_SETICON, Some(WPARAM(0)), Some(LPARAM(small)));
            }
        }
    }

    struct HookEntry {
        prev_proc: isize,
        taskbar_created_msg: u32,
        tx: mpsc::UnboundedSender<TaskbarCommand>,
        reinit_tx: std::sync::mpsc::Sender<()>,
    }

    static HOOK_REGISTRY: OnceLock<Mutex<HashMap<isize, HookEntry>>> = OnceLock::new();

    fn registry() -> &'static Mutex<HashMap<isize, HookEntry>> {
        HOOK_REGISTRY.get_or_init(|| Mutex::new(HashMap::new()))
    }

    unsafe extern "system" fn taskbar_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        let key = hwnd.0 as isize;
        let info = {
            let guard = registry().lock().expect("taskbar hook registry");
            guard.get(&key).map(|e| {
                (
                    e.prev_proc,
                    e.taskbar_created_msg,
                    e.tx.clone(),
                    e.reinit_tx.clone(),
                )
            })
        };
        if let Some((prev_proc, created_msg, tx, reinit_tx)) = info {
            if msg == WM_COMMAND {
                let hi = ((wparam.0 >> 16) & 0xffff) as u16;
                let lo = (wparam.0 & 0xffff) as u32;
                if hi == THBN_CLICKED_HIWORD {
                    let cmd = match lo {
                        THUMB_BTN_PREV_ID => Some(TaskbarCommand::Previous),
                        THUMB_BTN_PLAY_PAUSE_ID => Some(TaskbarCommand::PlayPause),
                        THUMB_BTN_NEXT_ID => Some(TaskbarCommand::Next),
                        _ => None,
                    };
                    if let Some(c) = cmd {
                        let _ = tx.send(c);
                        return LRESULT(0);
                    }
                }
            } else if msg == created_msg && created_msg != 0 {
                let _ = reinit_tx.send(());
            }
            let orig: WNDPROC = unsafe { std::mem::transmute(prev_proc) };
            return unsafe { CallWindowProcW(orig, hwnd, msg, wparam, lparam) };
        }
        LRESULT(0)
    }

    enum TaskbarReq {
        Update(TaskbarThumbState),
        Reinit,
        Shutdown,
    }

    /// Manages `ITaskbarList3` thumbnail toolbar buttons and taskbar progress on a dedicated STA thread.
    pub struct WindowsTaskbarController {
        hwnd_raw: isize,
        req_tx: std::sync::mpsc::Sender<TaskbarReq>,
    }

    impl WindowsTaskbarController {
        pub fn attach(
            hwnd_raw: isize,
            icons: TaskbarIcons,
            cmd_tx: mpsc::UnboundedSender<TaskbarCommand>,
        ) -> Result<Self> {
            let (req_tx, req_rx) = std::sync::mpsc::channel::<TaskbarReq>();
            let (reinit_tx, reinit_rx) = std::sync::mpsc::channel::<()>();

            let taskbar_created_msg =
                unsafe { RegisterWindowMessageW(&HSTRING::from("TaskbarButtonCreated")) };
            let hwnd = HWND(hwnd_raw as *mut core::ffi::c_void);
            let prev_proc = unsafe {
                SetWindowLongPtrW(hwnd, GWLP_WNDPROC, taskbar_wnd_proc as *const () as isize)
            };
            if prev_proc == 0 {
                return Err(WinError::Windows(windows::core::Error::from_thread()));
            }
            {
                let mut guard = registry().lock().expect("taskbar hook registry");
                guard.insert(
                    hwnd_raw,
                    HookEntry {
                        prev_proc,
                        taskbar_created_msg,
                        tx: cmd_tx,
                        reinit_tx,
                    },
                );
            }

            let req_fwd = req_tx.clone();
            std::thread::Builder::new()
                .name("WindowsTaskbar-Reinit".into())
                .spawn(move || {
                    while reinit_rx.recv().is_ok() {
                        let _ = req_fwd.send(TaskbarReq::Reinit);
                    }
                })
                .ok();

            std::thread::Builder::new()
                .name("WindowsTaskbar-STA".into())
                .spawn(move || {
                    let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
                    if hr.is_err() {
                        return;
                    }
                    let taskbar: Option<ITaskbarList3> =
                        unsafe { CoCreateInstance(&TaskbarList, None, CLSCTX_INPROC_SERVER).ok() };
                    let Some(tb) = taskbar else {
                        unsafe { CoUninitialize() };
                        return;
                    };
                    if unsafe { tb.HrInit() }.is_err() {
                        unsafe { CoUninitialize() };
                        return;
                    }

                    let prev_hicon = hicon_from_ico_bytes(&icons.prev, 16, 16);
                    let play_hicon = hicon_from_ico_bytes(&icons.play, 16, 16);
                    let pause_hicon = hicon_from_ico_bytes(&icons.pause, 16, 16);
                    let next_hicon = hicon_from_ico_bytes(&icons.next, 16, 16);

                    let hwnd_obj = HWND(hwnd_raw as *mut core::ffi::c_void);
                    let mut added = false;
                    let mut last_state = TaskbarThumbState {
                        is_playing: false,
                        can_previous: false,
                        can_next: false,
                        progress: None,
                    };

                    let apply = |added: &mut bool, st: TaskbarThumbState| {
                        let btns = [
                            make_thumb_btn(
                                THUMB_BTN_PREV_ID,
                                prev_hicon,
                                "Previous",
                                st.can_previous,
                            ),
                            make_thumb_btn(
                                THUMB_BTN_PLAY_PAUSE_ID,
                                if st.is_playing {
                                    pause_hicon
                                } else {
                                    play_hicon
                                },
                                if st.is_playing { "Pause" } else { "Play" },
                                true,
                            ),
                            make_thumb_btn(THUMB_BTN_NEXT_ID, next_hicon, "Next", st.can_next),
                        ];
                        unsafe {
                            if !*added {
                                if tb.ThumbBarAddButtons(hwnd_obj, &btns).is_ok() {
                                    *added = true;
                                }
                            } else {
                                let _ = tb.ThumbBarUpdateButtons(hwnd_obj, &btns);
                            }
                            if let Some(p) = st.progress {
                                let clamped = (p.clamp(0.0, 1.0) * 1000.0).round() as u64;
                                let _ = tb.SetProgressState(
                                    hwnd_obj,
                                    if st.is_playing {
                                        TBPF_NORMAL
                                    } else {
                                        TBPF_PAUSED
                                    },
                                );
                                let _ = tb.SetProgressValue(hwnd_obj, clamped, 1000);
                            } else {
                                let _ = tb.SetProgressState(hwnd_obj, TBPF_NOPROGRESS);
                            }
                        }
                    };

                    apply(&mut added, last_state);

                    while let Ok(req) = req_rx.recv() {
                        match req {
                            TaskbarReq::Update(st) => {
                                last_state = st;
                                apply(&mut added, st);
                            }
                            TaskbarReq::Reinit => {
                                added = false;
                                apply(&mut added, last_state);
                            }
                            TaskbarReq::Shutdown => break,
                        }
                    }

                    for ic in [prev_hicon, play_hicon, pause_hicon, next_hicon]
                        .into_iter()
                        .flatten()
                    {
                        unsafe {
                            let _ = DestroyIcon(HICON(ic as *mut core::ffi::c_void));
                        }
                    }
                    unsafe { CoUninitialize() };
                })?;

            Ok(Self { hwnd_raw, req_tx })
        }

        pub fn update(&self, state: TaskbarThumbState) {
            let _ = self.req_tx.send(TaskbarReq::Update(state));
        }
    }

    impl Drop for WindowsTaskbarController {
        fn drop(&mut self) {
            let _ = self.req_tx.send(TaskbarReq::Shutdown);
            let removed = {
                let mut guard = registry().lock().expect("taskbar hook registry");
                guard.remove(&self.hwnd_raw)
            };
            if let Some(entry) = removed {
                let hwnd = HWND(self.hwnd_raw as *mut core::ffi::c_void);
                unsafe {
                    let _ = SetWindowLongPtrW(hwnd, GWLP_WNDPROC, entry.prev_proc);
                }
            }
        }
    }

    fn make_thumb_btn(id: u32, icon_raw: Option<isize>, tip: &str, enabled: bool) -> THUMBBUTTON {
        let mut btn = THUMBBUTTON {
            dwMask: THB_FLAGS
                | THB_TOOLTIP
                | if icon_raw.is_some() {
                    THB_ICON
                } else {
                    Default::default()
                },
            iId: id,
            iBitmap: 0,
            hIcon: icon_raw
                .map(|p| HICON(p as *mut core::ffi::c_void))
                .unwrap_or_default(),
            szTip: [0u16; 260],
            dwFlags: if enabled { THBF_ENABLED } else { THBF_DISABLED },
        };
        for (idx, code) in tip.encode_utf16().take(259).enumerate() {
            btn.szTip[idx] = code;
        }
        btn
    }
}

#[cfg(not(windows))]
mod imp {
    use super::*;

    pub fn apply_dwm_frame_styling(_hwnd_raw: isize, _dark: bool) -> Result<()> {
        Ok(())
    }

    pub fn update_dwm_dark_mode(_hwnd_raw: isize, _dark: bool) -> Result<()> {
        Ok(())
    }

    pub fn set_window_ico(_hwnd_raw: isize, _ico_bytes: &[u8]) {}

    pub fn set_window_click_through(_hwnd_raw: isize, _click_through: bool) -> Result<()> {
        Ok(())
    }

    pub fn set_window_toolwindow(_hwnd_raw: isize, _toolwindow: bool) -> Result<()> {
        Ok(())
    }

    pub struct WindowsTaskbarController;

    impl WindowsTaskbarController {
        pub fn attach(
            _hwnd_raw: isize,
            _icons: TaskbarIcons,
            _cmd_tx: mpsc::UnboundedSender<TaskbarCommand>,
        ) -> Result<Self> {
            Ok(Self)
        }

        pub fn update(&self, _state: TaskbarThumbState) {}
    }
}

#[cfg(windows)]
pub use imp::hicon_from_ico_bytes;
pub use imp::{
    WindowsTaskbarController, apply_dwm_frame_styling, set_window_click_through, set_window_ico,
    set_window_toolwindow, update_dwm_dark_mode,
};
