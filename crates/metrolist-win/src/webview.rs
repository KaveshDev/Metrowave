use crate::error::{Result, WinError};
#[cfg(not(target_os = "android"))]
use std::collections::VecDeque;
use std::path::PathBuf;
#[cfg(not(target_os = "android"))]
use std::sync::atomic::Ordering;
#[cfg(not(target_os = "android"))]
use std::sync::{Arc, Mutex, mpsc};
#[cfg(not(target_os = "android"))]
use wry::{PageLoadEvent, WebContext, WebViewBuilder};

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
    #[cfg(target_os = "linux")]
    {
        crate::linux_gtk::is_gtk_available() && wry::webview_version().is_ok()
    }
    #[cfg(target_os = "android")]
    {
        ANDROID_BOTGUARD_EVAL.get().is_some()
    }
    #[cfg(all(not(target_os = "linux"), not(target_os = "android")))]
    {
        wry::webview_version().is_ok()
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn extract_login_result(target: &WebLoginTarget, webview: &wry::WebView) -> Option<WebLoginResult> {
    let origin = target.cookie_origin();
    let cookies = webview.cookies_for_url(&origin).ok()?;
    let pairs: Vec<(String, String)> = cookies
        .into_iter()
        .map(|c| (c.name().to_string(), c.value().to_string()))
        .collect();
    if !target.required_cookie_found(&pairs) {
        return None;
    }
    let cookie_header = pairs
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("; ");
    let target_val = match target {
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
    Some(WebLoginResult {
        cookies: pairs,
        cookie_header,
        target_cookie_value: target_val,
    })
}

#[cfg(windows)]
mod imp {
    use super::*;
    use std::sync::atomic::AtomicBool;
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{
        CW_USEDEFAULT, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
        GetClientRect, GetMessageW, MSG, PostMessageW, PostQuitMessage, RegisterClassExW, SW_SHOW,
        ShowWindow, TranslateMessage, WM_APP, WM_CLOSE, WM_DESTROY, WM_SIZE, WNDCLASSEXW,
        WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_OVERLAPPEDWINDOW, WS_VISIBLE,
    };
    use windows::core::{HSTRING, PCWSTR};
    use wry::Rect;
    use wry::dpi::{LogicalPosition, LogicalSize};
    use wry::raw_window_handle::{
        HasWindowHandle, RawWindowHandle, Win32WindowHandle, WindowHandle,
    };

    const WM_FINISH_WEBVIEW: u32 = WM_APP + 42;
    const WM_BOTGUARD_WAKE: u32 = WM_APP + 43;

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
                        if let Err(_err) =
                            webview.evaluate_script_with_callback(&script, move |val| {
                                let _ = reply.send(Ok(val));
                            })
                        {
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
}

#[cfg(target_os = "linux")]
mod imp {
    use super::*;
    use gtk::glib;
    use gtk::prelude::*;
    use std::cell::{Cell, RefCell};
    use std::collections::HashMap;
    use std::rc::Rc;
    use std::sync::atomic::AtomicUsize;
    use wry::{WebView, WebViewBuilderExtUnix};

    struct LoginWindowHolder {
        window: gtk::Window,
        webview: WebView,
        _web_ctx: WebContext,
    }

    /// Opens a clean WebKitGTK login popup on an isolated `user_data_dir`, waits for login completion or close, and captures cookies.
    pub fn open_login_dialog(
        target: WebLoginTarget,
        user_data_dir: PathBuf,
    ) -> Result<Option<WebLoginResult>> {
        if !webview2_available() {
            return Err(WinError::WebView(
                "WebKitGTK runtime or graphical display is not available".into(),
            ));
        }
        let _ = std::fs::create_dir_all(&user_data_dir);
        let result_slot: Arc<Mutex<Option<WebLoginResult>>> = Arc::new(Mutex::new(None));
        let slot_bg = Arc::clone(&result_slot);

        let done_rx = crate::linux_gtk::run_gtk_sync(move || -> Result<mpsc::Receiver<()>> {
            let (done_tx, done_rx) = mpsc::channel::<()>();
            let win = gtk::Window::new(gtk::WindowType::Toplevel);
            win.set_title(&target.title());
            win.set_default_size(980, 720);
            let container = gtk::Box::new(gtk::Orientation::Vertical, 0);
            win.add(&container);

            let mut web_ctx = WebContext::new(Some(user_data_dir));
            let webview = WebViewBuilder::new_with_web_context(&mut web_ctx)
                .with_url(target.initial_url())
                .build_gtk(&container)
                .map_err(|e| WinError::WebView(e.to_string()))?;

            win.show_all();

            let holder = Rc::new(RefCell::new(Some(LoginWindowHolder {
                window: win.clone(),
                webview,
                _web_ctx: web_ctx,
            })));
            let closed = Rc::new(Cell::new(false));
            let done_tx_cell = Rc::new(RefCell::new(Some(done_tx)));

            {
                let closed_cb = Rc::clone(&closed);
                let holder_cb = Rc::clone(&holder);
                let tx_cb = Rc::clone(&done_tx_cell);
                win.connect_delete_event(move |_, _| {
                    closed_cb.set(true);
                    *holder_cb.borrow_mut() = None;
                    if let Some(tx) = tx_cb.borrow_mut().take() {
                        let _ = tx.send(());
                    }
                    glib::Propagation::Proceed
                });
            }

            {
                let closed_tm = Rc::clone(&closed);
                let holder_tm = Rc::clone(&holder);
                let tx_tm = Rc::clone(&done_tx_cell);
                glib::timeout_add_local(std::time::Duration::from_millis(250), move || {
                    if closed_tm.get() {
                        return glib::ControlFlow::Break;
                    }
                    let maybe_found = holder_tm
                        .borrow()
                        .as_ref()
                        .and_then(|h| extract_login_result(&target, &h.webview));
                    if let Some(res) = maybe_found {
                        if let Ok(mut out) = slot_bg.lock() {
                            *out = Some(res);
                        }
                        closed_tm.set(true);
                        if let Some(h) = holder_tm.borrow_mut().take() {
                            h.window.close();
                        }
                        if let Some(tx) = tx_tm.borrow_mut().take() {
                            let _ = tx.send(());
                        }
                        return glib::ControlFlow::Break;
                    }
                    glib::ControlFlow::Continue
                });
            }

            Ok(done_rx)
        })??;

        let _ = done_rx.recv();
        Ok(result_slot.lock().ok().and_then(|g| g.clone()))
    }

    type PendingEvalQueue = Rc<RefCell<VecDeque<(String, mpsc::Sender<Result<String>>)>>>;

    struct LinuxBotGuardEntry {
        window: gtk::Window,
        webview: WebView,
        _web_ctx: WebContext,
        page_loaded: Rc<Cell<bool>>,
        pending_evals: PendingEvalQueue,
    }

    thread_local! {
        static BOTGUARD_INSTANCES: RefCell<HashMap<usize, LinuxBotGuardEntry>> = RefCell::new(HashMap::new());
    }

    static NEXT_BG_ID: AtomicUsize = AtomicUsize::new(1);

    /// Hidden WebKitGTK host for executing YouTube's BotGuard WebPO JavaScript on Linux.
    pub struct BotGuardWebViewHost {
        user_data_dir: PathBuf,
        origin_url: String,
        user_agent: String,
        init_script: String,
        worker_id: Mutex<Option<usize>>,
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
                worker_id: Mutex::new(None),
            }
        }

        pub fn is_available(&self) -> bool {
            webview2_available()
        }

        pub fn evaluate(&self, script: &str) -> Result<String> {
            if !webview2_available() {
                return Err(WinError::WebView(
                    "WebKitGTK runtime or graphical display is not available".into(),
                ));
            }
            let id = self.ensure_worker()?;
            let (reply_tx, reply_rx) = mpsc::channel();
            let script = script.to_string();

            crate::linux_gtk::post_gtk(move || {
                BOTGUARD_INSTANCES.with(|map| {
                    if let Some(entry) = map.borrow().get(&id) {
                        if entry.page_loaded.get() {
                            if entry
                                .webview
                                .evaluate_script_with_callback(&script, move |val| {
                                    let _ = reply_tx.send(Ok(val));
                                })
                                .is_err()
                            {
                                // Dropping reply_tx notifies caller immediately.
                            }
                        } else {
                            entry
                                .pending_evals
                                .borrow_mut()
                                .push_back((script, reply_tx));
                        }
                    }
                });
            })?;

            match reply_rx.recv_timeout(std::time::Duration::from_secs(15)) {
                Ok(res) => res,
                Err(_) => {
                    self.reset();
                    Err(WinError::WebView(
                        "Timed out waiting for BotGuard WebKitGTK script evaluation".into(),
                    ))
                }
            }
        }

        pub fn reset(&self) {
            if let Ok(mut guard) = self.worker_id.lock()
                && let Some(id) = guard.take()
            {
                let _ = crate::linux_gtk::post_gtk(move || {
                    BOTGUARD_INSTANCES.with(|map| {
                        if let Some(entry) = map.borrow_mut().remove(&id) {
                            entry.window.close();
                        }
                    });
                });
            }
        }

        fn ensure_worker(&self) -> Result<usize> {
            let mut guard = self.worker_id.lock().expect("botguard lock");
            if let Some(id) = *guard {
                return Ok(id);
            }
            let _ = std::fs::create_dir_all(&self.user_data_dir);
            let user_data_dir = self.user_data_dir.clone();
            let origin_url = self.origin_url.clone();
            let user_agent = self.user_agent.clone();
            let init_script = self.init_script.clone();

            let id = crate::linux_gtk::run_gtk_sync(move || -> Result<usize> {
                let win = gtk::Window::new(gtk::WindowType::Toplevel);
                win.set_default_size(64, 64);
                win.set_skip_taskbar_hint(true);
                win.set_skip_pager_hint(true);
                let container = gtk::Box::new(gtk::Orientation::Vertical, 0);
                win.add(&container);
                win.realize();

                let id = NEXT_BG_ID.fetch_add(1, Ordering::Relaxed);
                let page_loaded = Rc::new(Cell::new(false));
                let page_loaded_cb = Rc::clone(&page_loaded);
                let pending_evals: PendingEvalQueue = Rc::new(RefCell::new(VecDeque::new()));
                let pending_cb = Rc::clone(&pending_evals);

                let mut web_ctx = WebContext::new(Some(user_data_dir));
                let webview = WebViewBuilder::new_with_web_context(&mut web_ctx)
                    .with_url(origin_url)
                    .with_user_agent(user_agent)
                    .with_initialization_script(init_script)
                    .with_on_page_load_handler(move |event, _url| {
                        if matches!(event, PageLoadEvent::Finished) {
                            page_loaded_cb.set(true);
                            let mut drained = pending_cb.borrow_mut();
                            let items: Vec<_> = drained.drain(..).collect();
                            drop(drained);
                            BOTGUARD_INSTANCES.with(|map| {
                                if let Some(entry) = map.borrow().get(&id) {
                                    for (script, reply) in items {
                                        let _ = entry.webview.evaluate_script_with_callback(
                                            &script,
                                            move |val| {
                                                let _ = reply.send(Ok(val));
                                            },
                                        );
                                    }
                                }
                            });
                        }
                    })
                    .build_gtk(&container)
                    .map_err(|e| WinError::WebView(e.to_string()))?;

                BOTGUARD_INSTANCES.with(|map| {
                    map.borrow_mut().insert(
                        id,
                        LinuxBotGuardEntry {
                            window: win,
                            webview,
                            _web_ctx: web_ctx,
                            page_loaded,
                            pending_evals,
                        },
                    );
                });
                Ok(id)
            })??;

            *guard = Some(id);
            Ok(id)
        }
    }

    impl Drop for BotGuardWebViewHost {
        fn drop(&mut self) {
            self.reset();
        }
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use super::*;
    use dispatch2::DispatchQueue;
    use objc2::MainThreadOnly;
    use objc2::rc::Retained;
    use objc2_app_kit::{NSBackingStoreType, NSWindow, NSWindowStyleMask};
    use objc2_foundation::{MainThreadMarker, NSPoint, NSRect, NSSize, NSString};
    use std::cell::{Cell, RefCell};
    use std::collections::HashMap;
    use std::ptr::NonNull;
    use std::rc::Rc;
    use std::sync::atomic::AtomicUsize;
    use wry::WebView;
    use wry::raw_window_handle::{
        AppKitWindowHandle, HandleError, HasWindowHandle, RawWindowHandle, WindowHandle,
    };

    struct MacViewHandle(*mut core::ffi::c_void);

    impl HasWindowHandle for MacViewHandle {
        fn window_handle(&self) -> std::result::Result<WindowHandle<'_>, HandleError> {
            let ptr = NonNull::new(self.0).ok_or(HandleError::Unavailable)?;
            let handle = AppKitWindowHandle::new(ptr);
            Ok(unsafe { WindowHandle::borrow_raw(RawWindowHandle::AppKit(handle)) })
        }
    }

    fn run_on_main_sync<T, F>(f: F) -> Result<T>
    where
        T: Send + 'static,
        F: FnOnce(MainThreadMarker) -> Result<T> + Send + 'static,
    {
        if let Some(mtm) = MainThreadMarker::new() {
            f(mtm)
        } else {
            let (tx, rx) = mpsc::channel();
            DispatchQueue::main().exec_async(move || {
                let res = MainThreadMarker::new()
                    .ok_or_else(|| WinError::WebView("Not on macOS main thread".into()))
                    .and_then(f);
                let _ = tx.send(res);
            });
            rx.recv()
                .map_err(|_| WinError::WebView("macOS main queue closed".into()))?
        }
    }

    fn post_on_main<F>(f: F)
    where
        F: FnOnce() + Send + 'static,
    {
        if MainThreadMarker::new().is_some() {
            f();
        } else {
            DispatchQueue::main().exec_async(f);
        }
    }

    struct MacLoginHolder {
        window: Retained<NSWindow>,
        webview: WebView,
        _web_ctx: WebContext,
    }

    thread_local! {
        static LOGIN_HOLDERS: RefCell<HashMap<usize, MacLoginHolder>> =
            RefCell::new(HashMap::new());
    }

    static NEXT_MAC_LOGIN_ID: AtomicUsize = AtomicUsize::new(1);

    /// Opens a WKWebView login popup on an isolated `user_data_dir` on macOS,
    /// waits for login completion or window close, and captures cookies.
    pub fn open_login_dialog(
        target: WebLoginTarget,
        user_data_dir: PathBuf,
    ) -> Result<Option<WebLoginResult>> {
        if !webview2_available() {
            return Err(WinError::WebView(
                "WKWebView runtime is not available".into(),
            ));
        }
        let _ = std::fs::create_dir_all(&user_data_dir);
        let result_slot: Arc<Mutex<Option<WebLoginResult>>> = Arc::new(Mutex::new(None));
        let title = target.title();
        let initial_url = target.initial_url();

        let id = run_on_main_sync(move |mtm| {
            let rect = NSRect::new(NSPoint::new(120.0, 120.0), NSSize::new(980.0, 720.0));
            let style = NSWindowStyleMask::Titled
                | NSWindowStyleMask::Closable
                | NSWindowStyleMask::Miniaturizable
                | NSWindowStyleMask::Resizable;
            let win = unsafe {
                NSWindow::initWithContentRect_styleMask_backing_defer(
                    NSWindow::alloc(mtm),
                    rect,
                    style,
                    NSBackingStoreType::Buffered,
                    false,
                )
            };
            unsafe { win.setReleasedWhenClosed(false) };
            win.setTitle(&NSString::from_str(&title));
            win.makeKeyAndOrderFront(None);

            let content_view = win
                .contentView()
                .ok_or_else(|| WinError::WebView("Missing NSWindow contentView".into()))?;
            let view_handle =
                MacViewHandle(Retained::as_ptr(&content_view) as *mut core::ffi::c_void);

            let mut web_ctx = WebContext::new(Some(user_data_dir));
            let webview = WebViewBuilder::new_with_web_context(&mut web_ctx)
                .with_url(initial_url)
                .build(&view_handle)
                .map_err(|e| WinError::WebView(e.to_string()))?;

            let id = NEXT_MAC_LOGIN_ID.fetch_add(1, Ordering::Relaxed);
            LOGIN_HOLDERS.with(|map| {
                map.borrow_mut().insert(
                    id,
                    MacLoginHolder {
                        window: win,
                        webview,
                        _web_ctx: web_ctx,
                    },
                );
            });
            Ok(id)
        })?;

        loop {
            let target_poll = target.clone();
            let check = run_on_main_sync(move |_mtm| {
                LOGIN_HOLDERS.with(|map| {
                    let mut guard = map.borrow_mut();
                    let Some(holder) = guard.get(&id) else {
                        return Ok((true, None));
                    };
                    if let Some(found) = extract_login_result(&target_poll, &holder.webview) {
                        if let Some(h) = guard.remove(&id) {
                            h.window.close();
                        }
                        return Ok((true, Some(found)));
                    }
                    if !holder.window.isVisible() {
                        guard.remove(&id);
                        return Ok((true, None));
                    }
                    Ok((false, None))
                })
            })?;

            if let Some(found) = check.1 {
                if let Ok(mut out) = result_slot.lock() {
                    *out = Some(found);
                }
                break;
            }
            if check.0 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(250));
        }

        Ok(result_slot.lock().ok().and_then(|g| g.clone()))
    }

    type PendingEvalQueue = Rc<RefCell<VecDeque<(String, mpsc::Sender<Result<String>>)>>>;

    struct MacBotGuardEntry {
        window: Retained<NSWindow>,
        webview: WebView,
        _web_ctx: WebContext,
        page_loaded: Rc<Cell<bool>>,
        pending_evals: PendingEvalQueue,
    }

    thread_local! {
        static BOTGUARD_INSTANCES: RefCell<HashMap<usize, MacBotGuardEntry>> =
            RefCell::new(HashMap::new());
    }

    static NEXT_MAC_BG_ID: AtomicUsize = AtomicUsize::new(1);

    /// Hidden WKWebView host for executing YouTube's BotGuard WebPO JavaScript on macOS.
    pub struct BotGuardWebViewHost {
        user_data_dir: PathBuf,
        origin_url: String,
        user_agent: String,
        init_script: String,
        worker_id: Mutex<Option<usize>>,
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
                worker_id: Mutex::new(None),
            }
        }

        pub fn is_available(&self) -> bool {
            webview2_available()
        }

        pub fn evaluate(&self, script: &str) -> Result<String> {
            if !webview2_available() {
                return Err(WinError::WebView(
                    "WKWebView runtime is not available".into(),
                ));
            }
            let id = self.ensure_worker()?;
            let (reply_tx, reply_rx) = mpsc::channel();
            let script = script.to_string();

            post_on_main(move || {
                BOTGUARD_INSTANCES.with(|map| {
                    if let Some(entry) = map.borrow().get(&id) {
                        if entry.page_loaded.get() {
                            let _ =
                                entry
                                    .webview
                                    .evaluate_script_with_callback(&script, move |val| {
                                        let _ = reply_tx.send(Ok(val));
                                    });
                        } else {
                            entry
                                .pending_evals
                                .borrow_mut()
                                .push_back((script, reply_tx));
                        }
                    }
                });
            });

            match reply_rx.recv_timeout(std::time::Duration::from_secs(15)) {
                Ok(res) => res,
                Err(_) => {
                    self.reset();
                    Err(WinError::WebView(
                        "Timed out waiting for BotGuard WKWebView script evaluation".into(),
                    ))
                }
            }
        }

        pub fn reset(&self) {
            if let Ok(mut guard) = self.worker_id.lock()
                && let Some(id) = guard.take()
            {
                post_on_main(move || {
                    BOTGUARD_INSTANCES.with(|map| {
                        if let Some(entry) = map.borrow_mut().remove(&id) {
                            entry.window.close();
                        }
                    });
                });
            }
        }

        fn ensure_worker(&self) -> Result<usize> {
            let mut guard = self.worker_id.lock().expect("botguard lock");
            if let Some(id) = *guard {
                return Ok(id);
            }
            let _ = std::fs::create_dir_all(&self.user_data_dir);
            let user_data_dir = self.user_data_dir.clone();
            let origin_url = self.origin_url.clone();
            let user_agent = self.user_agent.clone();
            let init_script = self.init_script.clone();

            let id = run_on_main_sync(move |mtm| {
                let rect = NSRect::new(NSPoint::new(-32000.0, -32000.0), NSSize::new(64.0, 64.0));
                let win = unsafe {
                    NSWindow::initWithContentRect_styleMask_backing_defer(
                        NSWindow::alloc(mtm),
                        rect,
                        NSWindowStyleMask::Borderless,
                        NSBackingStoreType::Buffered,
                        false,
                    )
                };
                unsafe { win.setReleasedWhenClosed(false) };
                let content_view = win
                    .contentView()
                    .ok_or_else(|| WinError::WebView("Missing NSWindow contentView".into()))?;
                let view_handle =
                    MacViewHandle(Retained::as_ptr(&content_view) as *mut core::ffi::c_void);

                let id = NEXT_MAC_BG_ID.fetch_add(1, Ordering::Relaxed);
                let page_loaded = Rc::new(Cell::new(false));
                let page_loaded_cb = Rc::clone(&page_loaded);
                let pending_evals: PendingEvalQueue = Rc::new(RefCell::new(VecDeque::new()));
                let pending_cb = Rc::clone(&pending_evals);

                let mut web_ctx = WebContext::new(Some(user_data_dir));
                let webview = WebViewBuilder::new_with_web_context(&mut web_ctx)
                    .with_url(origin_url)
                    .with_user_agent(user_agent)
                    .with_initialization_script(init_script)
                    .with_on_page_load_handler(move |event, _url| {
                        if matches!(event, PageLoadEvent::Finished) {
                            page_loaded_cb.set(true);
                            let mut drained = pending_cb.borrow_mut();
                            let items: Vec<_> = drained.drain(..).collect();
                            drop(drained);
                            BOTGUARD_INSTANCES.with(|map| {
                                if let Some(entry) = map.borrow().get(&id) {
                                    for (script, reply) in items {
                                        let _ = entry.webview.evaluate_script_with_callback(
                                            &script,
                                            move |val| {
                                                let _ = reply.send(Ok(val));
                                            },
                                        );
                                    }
                                }
                            });
                        }
                    })
                    .build(&view_handle)
                    .map_err(|e| WinError::WebView(e.to_string()))?;

                BOTGUARD_INSTANCES.with(|map| {
                    map.borrow_mut().insert(
                        id,
                        MacBotGuardEntry {
                            window: win,
                            webview,
                            _web_ctx: web_ctx,
                            page_loaded,
                            pending_evals,
                        },
                    );
                });
                Ok(id)
            })?;

            *guard = Some(id);
            Ok(id)
        }
    }

    impl Drop for BotGuardWebViewHost {
        fn drop(&mut self) {
            self.reset();
        }
    }
}

#[cfg(target_os = "android")]
type AndroidBotGuardFn =
    Box<dyn Fn(&str, &str, &str, &str) -> std::result::Result<String, String> + Send + Sync>;

#[cfg(target_os = "android")]
static ANDROID_BOTGUARD_EVAL: std::sync::OnceLock<AndroidBotGuardFn> = std::sync::OnceLock::new();

#[cfg(target_os = "android")]
pub fn register_android_botguard_evaluator<F>(evaluator: F)
where
    F: Fn(&str, &str, &str, &str) -> std::result::Result<String, String> + Send + Sync + 'static,
{
    let _ = ANDROID_BOTGUARD_EVAL.set(Box::new(evaluator));
}

#[cfg(target_os = "android")]
mod imp {
    use super::*;

    pub fn open_login_dialog(
        _target: WebLoginTarget,
        _user_data_dir: PathBuf,
    ) -> Result<Option<WebLoginResult>> {
        Err(WinError::WebView(
            "Use native Android WebView login flow".into(),
        ))
    }

    pub struct BotGuardWebViewHost {
        origin_url: String,
        user_agent: String,
        init_script: String,
    }

    impl BotGuardWebViewHost {
        pub fn new(
            _user_data_dir: PathBuf,
            origin_url: impl Into<String>,
            user_agent: impl Into<String>,
            init_script: impl Into<String>,
        ) -> Self {
            Self {
                origin_url: origin_url.into(),
                user_agent: user_agent.into(),
                init_script: init_script.into(),
            }
        }

        pub fn is_available(&self) -> bool {
            webview2_available()
        }

        pub fn evaluate(&self, script: &str) -> Result<String> {
            let func = ANDROID_BOTGUARD_EVAL.get().ok_or_else(|| {
                WinError::WebView("Android BotGuard WebView evaluator not registered".into())
            })?;
            func(
                &self.origin_url,
                &self.user_agent,
                &self.init_script,
                script,
            )
            .map_err(WinError::WebView)
        }

        pub fn reset(&self) {}
    }
}

pub use imp::{BotGuardWebViewHost, open_login_dialog};
