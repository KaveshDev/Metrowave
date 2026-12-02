use crate::error::{Result, WinError};
use tokio::sync::mpsc;
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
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
        let icon = Icon::from_rgba(icon_rgba, icon_w, icon_h)
            .map_err(|e| WinError::Tray(e.to_string()))?;

        let show_hide_item = MenuItem::new("Show / Hide Metrolist", true, None);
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
            "Hide Metrolist"
        } else {
            "Show Metrolist"
        });
    }
}
