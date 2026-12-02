use crate::error::{Result, WinError};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CW_USEDEFAULT, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetClientRect,
    GetMessageW, MSG, PostMessageW, PostQuitMessage, RegisterClassExW, SW_SHOW, ShowWindow,
    TranslateMessage, WM_APP, WM_CLOSE, WM_DESTROY, WM_SIZE, WNDCLASSEXW, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_OVERLAPPEDWINDOW, WS_VISIBLE,
};
use windows::core::{HSTRING, PCWSTR};
use wry::dpi::{LogicalPosition, LogicalSize};
use wry::raw_window_handle::{HasWindowHandle, RawWindowHandle, Win32WindowHandle, WindowHandle};
use wry::{PageLoadEvent, Rect, WebContext, WebViewBuilder};

const WM_FINISH_WEBVIEW: u32 = WM_APP + 42;
const WM_BOTGUARD_WAKE: u32 = WM_APP + 43;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WebLoginTarget {
    YouTubeMusic,
    Spotify,
    Deezer,
    Tidal,
    AppleMusic,
    AmazonMusic { marketplace_host: String },
}

impl WebLoginTarget {
    pub fn title(&self) -> String {
        match self {
            Self::YouTubeMusic => "Sign in to YouTube Music".into(),
            Self::Spotify => "Sign in to Spotify".into(),
            Self::Deezer => "Sign in to Deezer".into(),
            Self::Tidal => "Sign in to Tidal".into(),
            Self::AppleMusic => "Sign in to Apple Music".into(),
            Self::AmazonMusic { .. } => "Sign in to Amazon Music".into(),
        }
    }

    pub fn initial_url(&self) -> String {
        match self {
            Self::YouTubeMusic => "https://accounts.google.com/ServiceLogin?service=youtube&continue=https%3A%2F%2Fmusic.youtube.com%2F".into(),
            Self::Spotify => "https://accounts.spotify.com/en/login?continue=https%3A%2F%2Fopen.spotify.com%2F".into(),
            Self::Deezer => "https://www.deezer.com/login".into(),
            Self::Tidal => "https://login.tidal.com/".into(),
            Self::AppleMusic => "https://music.apple.com/".into(),
            Self::AmazonMusic { marketplace_host } => format!("https://{marketplace_host}/"),
        }
    }

    pub fn cookie_origin(&self) -> String {
        match self {
            Self::YouTubeMusic => "https://music.youtube.com/".into(),
            Self::Spotify => "https://open.spotify.com/".into(),
            Self::Deezer => "https://www.deezer.com/".into(),
            Self::Tidal => "https://listen.tidal.com/".into(),
            Self::AppleMusic => "https://music.apple.com/".into(),
            Self::AmazonMusic { marketplace_host } => format!("https://{marketplace_host}/"),
        }
    }

    pub fn required_cookie_found(&self, cookies: &[(String, String)]) -> bool {
        match self {
            Self::YouTubeMusic => cookies
                .iter()
                .any(|(k, v)| (k == "SAPISID" || k == "__Secure-3PAPISID") && !v.is_empty()),
            Self::Spotify => cookies.iter().any(|(k, v)| k == "sp_dc" && !v.is_empty()),
            Self::Deezer => cookies.iter().any(|(k, v)| k == "arl" && !v.is_empty()),
            Self::Tidal => cookies.iter().any(|(k, v)| k == "token" && !v.is_empty()),
            Self::AppleMusic => cookies
                .iter()
                .any(|(k, v)| k == "media-user-token" && !v.is_empty()),
            Self::AmazonMusic { .. } => cookies
                .iter()
                .any(|(k, v)| (k == "at-main" || k == "session-id") && !v.is_empty()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebLoginResult {
    pub cookies: Vec<(String, String)>,
    pub cookie_header: String,
    pub target_cookie_value: Option<String>,
}

pub fn webview2_available() -> bool {
    wry::webview_version().is_ok()
}

struct HwndHandleWrapper(isize);

impl HasWindowHandle for HwndHandleWrapper {
    fn window_handle(
        &self,
    ) -> std::result::Result<WindowHandle<'_>, wry::raw_window_handle::HandleError> {
        let nz = std::num::NonZeroIsize::new(self.0)
            .ok_or(wry::raw_window_handle::HandleError::Unavailable)?;
        let handle = Win32WindowHandle::new(nz);
        Ok(unsafe { WindowHandle::borrow_raw(RawWindowHandle::Win32(handle)) })
    }
}

unsafe extern "system" fn login_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_CLOSE => {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_FINISH_WEBVIEW | WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

/// Opens a clean Edge WebView2 popup window on an isolated `user_data_dir`, waits for login completion or user close, and captures cookies.
pub fn open_login_dialog(
    target: WebLoginTarget,
    user_data_dir: PathBuf,
) -> Result<Option<WebLoginResult>> {
    if !webview2_available() {
        return Err(WinError::WebView(
            "Microsoft Edge WebView2 Runtime is not installed".into(),
        ));
    }
    let _ = std::fs::create_dir_all(&user_data_dir);
    let result_slot: Arc<Mutex<Option<WebLoginResult>>> = Arc::new(Mutex::new(None));
    let slot_bg = Arc::clone(&result_slot);

    let handle = std::thread::Builder::new()
        .name("Metrolist-WebView2-Login".into())
        .spawn(move || -> Result<()> {
            let class_name = HSTRING::from("MetrolistWebViewLoginClass");
            let hinstance = unsafe { GetModuleHandleW(None)? };
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(login_wnd_proc),
                hInstance: hinstance.into(),
                lpszClassName: PCWSTR(class_name.as_ptr()),
                ..Default::default()
            };
            unsafe { RegisterClassExW(&wc) };

            let title_w = HSTRING::from(&target.title());
            let hwnd = unsafe {
                CreateWindowExW(
                    Default::default(),
                    &class_name,
                    &title_w,
                    WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                    CW_USEDEFAULT,
                    CW_USEDEFAULT,
                    980,
                    720,
                    None,
                    None,
                    Some(hinstance.into()),
                    None,
                )?
            };
            let _ = unsafe { ShowWindow(hwnd, SW_SHOW) };

            let mut client = RECT::default();
            unsafe {
                let _ = GetClientRect(hwnd, &mut client);
            }
            let width = (client.right - client.left).max(400) as f64;
            let height = (client.bottom - client.top).max(300) as f64;

            let mut web_ctx = WebContext::new(Some(user_data_dir));
            let nav_flag = Arc::new(Mutex::new(false));
            let nav_flag_cb = Arc::clone(&nav_flag);
            let hwnd_isize = hwnd.0 as isize;
            let wrapper = HwndHandleWrapper(hwnd_isize);

            let webview = WebViewBuilder::new_with_web_context(&mut web_ctx)
                .with_url(target.initial_url())
                .with_bounds(Rect {
                    position: LogicalPosition::new(0.0, 0.0).into(),
                    size: LogicalSize::new(width, height).into(),
                })
                .with_navigation_handler(move |_| {
                    if let Ok(mut f) = nav_flag_cb.lock() {
                        *f = true;
                    }
                    true
                })
                .build_as_child(&wrapper)
                .map_err(|e| WinError::WebView(e.to_string()))?;

            let origin = target.cookie_origin();
            let mut msg = MSG::default();
            loop {
                while unsafe {
                    windows::Win32::UI::WindowsAndMessaging::PeekMessageW(
                        &mut msg,
                        None,
                        0,
                        0,
                        windows::Win32::UI::WindowsAndMessaging::PM_REMOVE,
                    )
                    .as_bool()
                } {
                    if msg.message == windows::Win32::UI::WindowsAndMessaging::WM_QUIT {
                        return Ok(());
                    }
                    if msg.message == WM_SIZE {
                        let mut rc = RECT::default();
                        unsafe {
                            let _ = GetClientRect(hwnd, &mut rc);
                        }
                        let _ = webview.set_bounds(Rect {
                            position: LogicalPosition::new(0.0, 0.0).into(),
                            size: LogicalSize::new(
                                (rc.right - rc.left).max(100) as f64,
                                (rc.bottom - rc.top).max(100) as f64,
                            )
                            .into(),
                        });
                    }
                    unsafe {
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                }

                if let Ok(cookies) = webview.cookies_for_url(&origin) {
                    let pairs: Vec<(String, String)> = cookies
                        .into_iter()
                        .map(|c| (c.name().to_string(), c.value().to_string()))
                        .collect();
                    if target.required_cookie_found(&pairs) {
                        let cookie_header = pairs
                            .iter()
                            .map(|(k, v)| format!("{k}={v}"))
                            .collect::<Vec<_>>()
                            .join("; ");
                        let target_val = match &target {
                            WebLoginTarget::Spotify => pairs
                                .iter()
                                .find(|(k, _)| k == "sp_dc")
                                .map(|(_, v)| v.clone()),
                            WebLoginTarget::Deezer => pairs
                                .iter()
                                .find(|(k, _)| k == "arl")
                                .map(|(_, v)| v.clone()),
                            _ => None,
                        };
                        if let Ok(mut out) = slot_bg.lock() {
                            *out = Some(WebLoginResult {
                                cookies: pairs,
                                cookie_header,
                                target_cookie_value: target_val,
                            });
                        }
                        unsafe {
                            let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                        }
                    }
                }

                std::thread::sleep(std::time::Duration::from_millis(250));
            }
        })?;

    let _ = handle.join();
    Ok(result_slot.lock().ok().and_then(|g| g.clone()))
}

enum BotGuardCommand {
    Eval {
        script: String,
        reply: mpsc::Sender<Result<String>>,
    },
    Shutdown,
}

struct BotGuardWorker {
    tx: mpsc::Sender<BotGuardCommand>,
    hwnd_isize: isize,
    thread: Option<std::thread::JoinHandle<()>>,
}

/// Hidden, non-activating WebView2 host for executing YouTube's BotGuard WebPO JavaScript.
pub struct BotGuardWebViewHost {
    user_data_dir: PathBuf,
    origin_url: String,
    user_agent: String,
    init_script: String,
    worker: Mutex<Option<BotGuardWorker>>,
}

impl BotGuardWebViewHost {
    pub fn new(
        user_data_dir: PathBuf,
        origin_url: impl Into<String>,
        user_agent: impl Into<String>,
        init_script: impl Into<String>,
    ) -> Self {
        Self {
            user_data_dir,
            origin_url: origin_url.into(),
            user_agent: user_agent.into(),
            init_script: init_script.into(),
            worker: Mutex::new(None),
        }
    }

    pub fn is_available(&self) -> bool {
        webview2_available()
    }

    pub fn evaluate(&self, script: &str) -> Result<String> {
        if !webview2_available() {
            return Err(WinError::WebView(
                "Microsoft Edge WebView2 Runtime is not installed".into(),
            ));
        }

        let (tx, hwnd_isize) = self.ensure_worker()?;
        let (reply_tx, reply_rx) = mpsc::channel();
        if tx
            .send(BotGuardCommand::Eval {
                script: script.to_string(),
                reply: reply_tx,
            })
            .is_err()
        {
            self.reset();
            return Err(WinError::WebView(
                "BotGuard WebView2 worker stopped unexpectedly".into(),
            ));
        }
        unsafe {
            let _ = PostMessageW(
                Some(HWND(hwnd_isize as _)),
                WM_BOTGUARD_WAKE,
                WPARAM(0),
                LPARAM(0),
            );
        }

        match reply_rx.recv_timeout(std::time::Duration::from_secs(15)) {
            Ok(res) => res,
            Err(_) => {
                self.reset();
                Err(WinError::WebView(
                    "Timed out waiting for BotGuard WebView2 script evaluation".into(),
                ))
            }
        }
    }

    pub fn reset(&self) {
        let existing = self.worker.lock().expect("botguard lock").take();
        if let Some(mut worker) = existing {
            let _ = worker.tx.send(BotGuardCommand::Shutdown);
            unsafe {
                let _ = PostMessageW(
                    Some(HWND(worker.hwnd_isize as _)),
                    WM_CLOSE,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
            if let Some(handle) = worker.thread.take() {
                let _ = handle.join();
            }
        }
    }

    fn ensure_worker(&self) -> Result<(mpsc::Sender<BotGuardCommand>, isize)> {
        let mut guard = self.worker.lock().expect("botguard lock");
        if let Some(ref existing) = *guard {
            return Ok((existing.tx.clone(), existing.hwnd_isize));
        }

        let _ = std::fs::create_dir_all(&self.user_data_dir);
        let (cmd_tx, cmd_rx) = mpsc::channel::<BotGuardCommand>();
        let (ready_tx, ready_rx) = mpsc::channel::<Result<isize>>();

        let user_data_dir = self.user_data_dir.clone();
        let origin_url = self.origin_url.clone();
        let user_agent = self.user_agent.clone();
        let init_script = self.init_script.clone();

        let thread = std::thread::Builder::new()
            .name("Metrolist-BotGuard-WebView2".into())
            .spawn(move || {
                run_botguard_worker(
                    user_data_dir,
                    origin_url,
                    user_agent,
                    init_script,
                    cmd_rx,
                    ready_tx,
                );
            })
            .map_err(|e| WinError::WebView(e.to_string()))?;

        let hwnd_isize = match ready_rx.recv_timeout(std::time::Duration::from_secs(20)) {
            Ok(Ok(id)) => id,
            Ok(Err(e)) => return Err(e),
            Err(_) => {
                return Err(WinError::WebView(
                    "Timed out initializing BotGuard WebView2 worker".into(),
                ));
            }
        };

        *guard = Some(BotGuardWorker {
            tx: cmd_tx.clone(),
            hwnd_isize,
            thread: Some(thread),
        });
        Ok((cmd_tx, hwnd_isize))
    }
}

impl Drop for BotGuardWebViewHost {
    fn drop(&mut self) {
        self.reset();
    }
}

fn run_botguard_worker(
    user_data_dir: PathBuf,
    origin_url: String,
    user_agent: String,
    init_script: String,
    cmd_rx: mpsc::Receiver<BotGuardCommand>,
    ready_tx: mpsc::Sender<Result<isize>>,
) {
    let class_name = HSTRING::from("MetrolistBotGuardWebViewClass");
    let hinstance = match unsafe { GetModuleHandleW(None) } {
        Ok(h) => h,
        Err(e) => {
            let _ = ready_tx.send(Err(WinError::WebView(e.to_string())));
            return;
        }
    };

    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(login_wnd_proc),
        hInstance: hinstance.into(),
        lpszClassName: PCWSTR(class_name.as_ptr()),
        ..Default::default()
    };
    unsafe { RegisterClassExW(&wc) };

    let title_w = HSTRING::from("Metrolist BotGuard Host");
    let hwnd = match unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            &class_name,
            &title_w,
            WS_OVERLAPPEDWINDOW,
            -32000,
            -32000,
            64,
            64,
            None,
            None,
            Some(hinstance.into()),
            None,
        )
    } {
        Ok(h) => h,
        Err(e) => {
            let _ = ready_tx.send(Err(WinError::WebView(e.to_string())));
            return;
        }
    };

    let hwnd_isize = hwnd.0 as isize;
    let wrapper = HwndHandleWrapper(hwnd_isize);
    let page_loaded = Arc::new(AtomicBool::new(false));
    let page_loaded_cb = Arc::clone(&page_loaded);

    let mut web_ctx = WebContext::new(Some(user_data_dir));
    let webview = match WebViewBuilder::new_with_web_context(&mut web_ctx)
        .with_url(origin_url)
        .with_user_agent(user_agent)
        .with_initialization_script(init_script)
        .with_visible(false)
        .with_bounds(Rect {
            position: LogicalPosition::new(0.0, 0.0).into(),
            size: LogicalSize::new(64.0, 64.0).into(),
        })
        .with_on_page_load_handler(move |event, _url| {
            if matches!(event, PageLoadEvent::Finished) {
                page_loaded_cb.store(true, Ordering::SeqCst);
                unsafe {
                    let _ = PostMessageW(
                        Some(HWND(hwnd_isize as _)),
                        WM_BOTGUARD_WAKE,
                        WPARAM(0),
                        LPARAM(0),
                    );
                }
            }
        })
        .build_as_child(&wrapper)
    {
        Ok(wv) => wv,
        Err(e) => {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            let _ = ready_tx.send(Err(WinError::WebView(e.to_string())));
            return;
        }
    };

    let _ = ready_tx.send(Ok(hwnd_isize));

    let mut pending_evals: VecDeque<(String, mpsc::Sender<Result<String>>)> = VecDeque::new();
    let mut msg = MSG::default();
    loop {
        let ret = unsafe { GetMessageW(&mut msg, None, 0, 0) };
        if ret.0 <= 0 {
            break;
        }

        if msg.message == WM_BOTGUARD_WAKE {
            while let Ok(cmd) = cmd_rx.try_recv() {
                match cmd {
                    BotGuardCommand::Eval { script, reply } => {
                        pending_evals.push_back((script, reply));
                    }
                    BotGuardCommand::Shutdown => {
                        unsafe {
                            let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                        }
                        break;
                    }
                }
            }

            if page_loaded.load(Ordering::SeqCst) {
                while let Some((script, reply)) = pending_evals.pop_front() {
                    if let Err(_err) = webview.evaluate_script_with_callback(&script, move |val| {
                        let _ = reply.send(Ok(val));
                    }) {
                        // Channel sender drops on failure, unblocking the caller immediately.
                    }
                }
            }
            continue;
        }

        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
