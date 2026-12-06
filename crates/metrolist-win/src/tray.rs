use crate::error::Result;
#[cfg(not(target_os = "android"))]
use crate::error::WinError;
use tokio::sync::mpsc;
#[cfg(not(target_os = "android"))]
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
#[cfg(not(target_os = "android"))]
use tray_icon::{Icon, MouseButton, TrayIcon, TrayIconBuilder, TrayIconEvent};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayCommand {
    ShowHide,
    PlayPause,
    Previous,
    Next,
    ToggleMiniplayer,
    Quit,
}

#[cfg(not(target_os = "android"))]
fn build_tray_inner(
    icon_rgba: Vec<u8>,
    icon_w: u32,
    icon_h: u32,
    tooltip: &str,
    tx: mpsc::UnboundedSender<TrayCommand>,
) -> Result<(TrayIcon, MenuItem, MenuItem)> {
    let icon =
        Icon::from_rgba(icon_rgba, icon_w, icon_h).map_err(|e| WinError::Tray(e.to_string()))?;

    let show_hide_item = MenuItem::new("Show / Hide Metrowave", true, None);
    let prev_item = MenuItem::new("Previous", true, None);
    let play_pause_item = MenuItem::new("Play / Pause", true, None);
    let next_item = MenuItem::new("Next", true, None);
    let mini_item = MenuItem::new("Miniplayer", true, None);
    let quit_item = MenuItem::new("Quit", true, None);

    let show_id = show_hide_item.id().clone();
    let prev_id = prev_item.id().clone();
    let pp_id = play_pause_item.id().clone();
    let next_id = next_item.id().clone();
    let mini_id = mini_item.id().clone();
    let quit_id = quit_item.id().clone();

    let menu = Menu::new();
    let _ = menu.append_items(&[
        &show_hide_item,
        &PredefinedMenuItem::separator(),
        &prev_item,
        &play_pause_item,
        &next_item,
        &PredefinedMenuItem::separator(),
        &mini_item,
        &PredefinedMenuItem::separator(),
        &quit_item,
    ]);

    let menu_tx = tx.clone();
    MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |ev: MenuEvent| {
        let cmd = if ev.id == show_id {
            Some(TrayCommand::ShowHide)
        } else if ev.id == prev_id {
            Some(TrayCommand::Previous)
        } else if ev.id == pp_id {
            Some(TrayCommand::PlayPause)
        } else if ev.id == next_id {
            Some(TrayCommand::Next)
        } else if ev.id == mini_id {
            Some(TrayCommand::ToggleMiniplayer)
        } else if ev.id == quit_id {
            Some(TrayCommand::Quit)
        } else {
            None
        };
        if let Some(c) = cmd {
            let _ = menu_tx.send(c);
        }
    })));

    TrayIconEvent::set_event_handler(Some(move |ev: TrayIconEvent| {
        if let TrayIconEvent::Click {
            button: MouseButton::Left,
            ..
        } = ev
        {
            let _ = tx.send(TrayCommand::ShowHide);
        }
    }));

    let tray_icon = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip(tooltip)
        .with_icon(icon)
        .build()
        .map_err(|e| WinError::Tray(e.to_string()))?;

    Ok((tray_icon, play_pause_item, show_hide_item))
}

#[cfg(windows)]
mod imp {
    use super::*;

    /// Manages the Windows system tray icon and context menu cleanly.
    pub struct AppTray {
        tray_icon: TrayIcon,
        play_pause_item: MenuItem,
        show_hide_item: MenuItem,
    }

    impl AppTray {
        pub fn create(
            icon_rgba: Vec<u8>,
            icon_w: u32,
            icon_h: u32,
            tooltip: &str,
            tx: mpsc::UnboundedSender<TrayCommand>,
        ) -> Result<Self> {
            let (tray_icon, play_pause_item, show_hide_item) =
                build_tray_inner(icon_rgba, icon_w, icon_h, tooltip, tx)?;
            Ok(Self {
                tray_icon,
                play_pause_item,
                show_hide_item,
            })
        }

        pub fn update_tooltip(&self, tooltip: &str) {
            let _ = self.tray_icon.set_tooltip(Some(tooltip));
        }

        pub fn update_playing(&self, is_playing: bool) {
            self.play_pause_item
                .set_text(if is_playing { "Pause" } else { "Play" });
        }

        pub fn update_window_visible(&self, visible: bool) {
            self.show_hide_item.set_text(if visible {
                "Hide Metrowave"
            } else {
                "Show Metrowave"
            });
        }
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use super::*;
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct LinuxTrayEntry {
        tray_icon: TrayIcon,
        play_pause_item: MenuItem,
        show_hide_item: MenuItem,
    }

    thread_local! {
        static TRAY_INSTANCES: RefCell<HashMap<usize, LinuxTrayEntry>> = RefCell::new(HashMap::new());
    }

    static NEXT_TRAY_ID: AtomicUsize = AtomicUsize::new(1);

    /// Manages the Linux system tray / AppIndicator icon on the shared GTK thread.
    pub struct AppTray {
        id: usize,
    }

    impl AppTray {
        pub fn create(
            icon_rgba: Vec<u8>,
            icon_w: u32,
            icon_h: u32,
            tooltip: &str,
            tx: mpsc::UnboundedSender<TrayCommand>,
        ) -> Result<Self> {
            let tip = tooltip.to_string();
            let id = crate::linux_gtk::run_gtk_sync(move || {
                let (tray_icon, play_pause_item, show_hide_item) =
                    build_tray_inner(icon_rgba, icon_w, icon_h, &tip, tx)?;
                let id = NEXT_TRAY_ID.fetch_add(1, Ordering::Relaxed);
                TRAY_INSTANCES.with(|map| {
                    map.borrow_mut().insert(
                        id,
                        LinuxTrayEntry {
                            tray_icon,
                            play_pause_item,
                            show_hide_item,
                        },
                    );
                });
                Ok::<usize, WinError>(id)
            })??;
            Ok(Self { id })
        }

        pub fn update_tooltip(&self, tooltip: &str) {
            let id = self.id;
            let tip = tooltip.to_string();
            let _ = crate::linux_gtk::post_gtk(move || {
                TRAY_INSTANCES.with(|map| {
                    if let Some(entry) = map.borrow().get(&id) {
                        let _ = entry.tray_icon.set_tooltip(Some(&tip));
                    }
                });
            });
        }

        pub fn update_playing(&self, is_playing: bool) {
            let id = self.id;
            let label = if is_playing { "Pause" } else { "Play" };
            let _ = crate::linux_gtk::post_gtk(move || {
                TRAY_INSTANCES.with(|map| {
                    if let Some(entry) = map.borrow().get(&id) {
                        entry.play_pause_item.set_text(label);
                    }
                });
            });
        }

        pub fn update_window_visible(&self, visible: bool) {
            let id = self.id;
            let label = if visible {
                "Hide Metrowave"
            } else {
                "Show Metrowave"
            };
            let _ = crate::linux_gtk::post_gtk(move || {
                TRAY_INSTANCES.with(|map| {
                    if let Some(entry) = map.borrow().get(&id) {
                        entry.show_hide_item.set_text(label);
                    }
                });
            });
        }
    }

    impl Drop for AppTray {
        fn drop(&mut self) {
            let id = self.id;
            let _ = crate::linux_gtk::post_gtk(move || {
                TRAY_INSTANCES.with(|map| {
                    map.borrow_mut().remove(&id);
                });
            });
        }
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use super::*;
    use dispatch2::DispatchQueue;
    use objc2_foundation::MainThreadMarker;
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct MacTrayEntry {
        tray_icon: TrayIcon,
        play_pause_item: MenuItem,
        show_hide_item: MenuItem,
    }

    thread_local! {
        static MACOS_TRAY_INSTANCES: RefCell<HashMap<usize, MacTrayEntry>> =
            RefCell::new(HashMap::new());
    }

    static NEXT_MAC_TRAY_ID: AtomicUsize = AtomicUsize::new(1);

    fn run_on_main_sync<T, F>(f: F) -> T
    where
        T: Send + 'static,
        F: FnOnce() -> T + Send + 'static,
    {
        if MainThreadMarker::new().is_some() {
            f()
        } else {
            let (tx, rx) = std::sync::mpsc::channel();
            DispatchQueue::main().exec_async(move || {
                let _ = tx.send(f());
            });
            rx.recv().expect("macOS main queue closed")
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

    /// Manages the macOS menu bar status icon on AppKit's main thread.
    pub struct AppTray {
        id: usize,
    }

    impl AppTray {
        pub fn create(
            icon_rgba: Vec<u8>,
            icon_w: u32,
            icon_h: u32,
            tooltip: &str,
            tx: mpsc::UnboundedSender<TrayCommand>,
        ) -> Result<Self> {
            let tip = tooltip.to_string();
            let id = run_on_main_sync(move || {
                let (tray_icon, play_pause_item, show_hide_item) =
                    build_tray_inner(icon_rgba, icon_w, icon_h, &tip, tx)?;
                let id = NEXT_MAC_TRAY_ID.fetch_add(1, Ordering::Relaxed);
                MACOS_TRAY_INSTANCES.with(|map| {
                    map.borrow_mut().insert(
                        id,
                        MacTrayEntry {
                            tray_icon,
                            play_pause_item,
                            show_hide_item,
                        },
                    );
                });
                Ok::<usize, WinError>(id)
            })?;
            Ok(Self { id })
        }

        pub fn update_tooltip(&self, tooltip: &str) {
            let id = self.id;
            let tip = tooltip.to_string();
            post_on_main(move || {
                MACOS_TRAY_INSTANCES.with(|map| {
                    if let Some(entry) = map.borrow().get(&id) {
                        let _ = entry.tray_icon.set_tooltip(Some(&tip));
                    }
                });
            });
        }

        pub fn update_playing(&self, is_playing: bool) {
            let id = self.id;
            let label = if is_playing { "Pause" } else { "Play" };
            post_on_main(move || {
                MACOS_TRAY_INSTANCES.with(|map| {
                    if let Some(entry) = map.borrow().get(&id) {
                        entry.play_pause_item.set_text(label);
                    }
                });
            });
        }

        pub fn update_window_visible(&self, visible: bool) {
            let id = self.id;
            let label = if visible {
                "Hide Metrowave"
            } else {
                "Show Metrowave"
            };
            post_on_main(move || {
                MACOS_TRAY_INSTANCES.with(|map| {
                    if let Some(entry) = map.borrow().get(&id) {
                        entry.show_hide_item.set_text(label);
                    }
                });
            });
        }
    }

    impl Drop for AppTray {
        fn drop(&mut self) {
            let id = self.id;
            post_on_main(move || {
                MACOS_TRAY_INSTANCES.with(|map| {
                    map.borrow_mut().remove(&id);
                });
            });
        }
    }
}

#[cfg(target_os = "android")]
mod imp {
    use super::*;

    pub struct AppTray;

    impl AppTray {
        pub fn start(
            _icon_rgba: Vec<u8>,
            _icon_w: u32,
            _icon_h: u32,
            _tooltip: &str,
            _tx: mpsc::UnboundedSender<TrayCommand>,
        ) -> Result<Self> {
            Ok(Self)
        }

        pub fn update_tooltip(&self, _tooltip: &str) {}

        pub fn update_playing(&self, _is_playing: bool) {}

        pub fn update_window_visible(&self, _visible: bool) {}
    }
}

pub use imp::AppTray;
