use std::path::PathBuf;

#[cfg(windows)]
mod imp {
    use super::*;
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
        CoTaskMemFree, CoUninitialize,
    };
    use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
    use windows::Win32::UI::Shell::{
        FOS_FORCEFILESYSTEM, FOS_OVERWRITEPROMPT, FOS_PATHMUSTEXIST, FOS_PICKFOLDERS,
        FileOpenDialog, FileSaveDialog, IFileOpenDialog, IFileSaveDialog, SIGDN_FILESYSPATH,
    };
    use windows::core::{HSTRING, PCWSTR};

    struct ComStaGuard(bool);
    impl ComStaGuard {
        fn init() -> Self {
            let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            Self(hr.is_ok())
        }
    }
    impl Drop for ComStaGuard {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() };
            }
        }
    }

    /// Opens a native Windows file-open dialog on an STA thread.
    pub fn pick_open_file(title: &str, filters: &[(&str, &str)]) -> Option<PathBuf> {
        let title = title.to_string();
        let filters: Vec<(String, String)> = filters
            .iter()
            .map(|(n, p)| ((*n).to_string(), (*p).to_string()))
            .collect();
        std::thread::spawn(move || {
            let _com = ComStaGuard::init();
            unsafe {
                let dialog: IFileOpenDialog =
                    CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
                let _ = dialog.SetTitle(&HSTRING::from(&title));
                let opts = dialog.GetOptions().ok()?;
                let _ = dialog.SetOptions(opts | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST);

                let owned: Vec<(Vec<u16>, Vec<u16>)> = filters
                    .iter()
                    .map(|(n, p)| {
                        (
                            n.encode_utf16().chain(Some(0)).collect(),
                            p.encode_utf16().chain(Some(0)).collect(),
                        )
                    })
                    .collect();
                let specs: Vec<COMDLG_FILTERSPEC> = owned
                    .iter()
                    .map(|(n, p)| COMDLG_FILTERSPEC {
                        pszName: PCWSTR(n.as_ptr()),
                        pszSpec: PCWSTR(p.as_ptr()),
                    })
                    .collect();
                if !specs.is_empty() {
                    let _ = dialog.SetFileTypes(&specs);
                }
                if dialog.Show(None).is_err() {
                    return None;
                }
                let item = dialog.GetResult().ok()?;
                let pwstr = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
                let path_str = pwstr.to_string().ok();
                CoTaskMemFree(Some(pwstr.as_ptr().cast()));
                path_str.map(PathBuf::from)
            }
        })
        .join()
        .ok()
        .flatten()
    }

    /// Opens a native Windows folder-picker dialog on an STA thread.
    pub fn pick_folder(title: &str) -> Option<PathBuf> {
        let title = title.to_string();
        std::thread::spawn(move || {
            let _com = ComStaGuard::init();
            unsafe {
                let dialog: IFileOpenDialog =
                    CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
                let _ = dialog.SetTitle(&HSTRING::from(&title));
                let opts = dialog.GetOptions().ok()?;
                let _ = dialog
                    .SetOptions(opts | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST);
                if dialog.Show(None).is_err() {
                    return None;
                }
                let item = dialog.GetResult().ok()?;
                let pwstr = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
                let path_str = pwstr.to_string().ok();
                CoTaskMemFree(Some(pwstr.as_ptr().cast()));
                path_str.map(PathBuf::from)
            }
        })
        .join()
        .ok()
        .flatten()
    }

    /// Opens a native Windows file-save dialog on an STA thread.
    pub fn pick_save_file(
        title: &str,
        default_name: &str,
        filters: &[(&str, &str)],
    ) -> Option<PathBuf> {
        let title = title.to_string();
        let default_name = default_name.to_string();
        let filters: Vec<(String, String)> = filters
            .iter()
            .map(|(n, p)| ((*n).to_string(), (*p).to_string()))
            .collect();
        std::thread::spawn(move || {
            let _com = ComStaGuard::init();
            unsafe {
                let dialog: IFileSaveDialog =
                    CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).ok()?;
                let _ = dialog.SetTitle(&HSTRING::from(&title));
                if !default_name.is_empty() {
                    let _ = dialog.SetFileName(&HSTRING::from(&default_name));
                }
                let opts = dialog.GetOptions().ok()?;
                let _ = dialog.SetOptions(opts | FOS_FORCEFILESYSTEM | FOS_OVERWRITEPROMPT);
                let owned: Vec<(Vec<u16>, Vec<u16>)> = filters
                    .iter()
                    .map(|(n, p)| {
                        (
                            n.encode_utf16().chain(Some(0)).collect(),
                            p.encode_utf16().chain(Some(0)).collect(),
                        )
                    })
                    .collect();
                let specs: Vec<COMDLG_FILTERSPEC> = owned
                    .iter()
                    .map(|(n, p)| COMDLG_FILTERSPEC {
                        pszName: PCWSTR(n.as_ptr()),
                        pszSpec: PCWSTR(p.as_ptr()),
                    })
                    .collect();
                if !specs.is_empty() {
                    let _ = dialog.SetFileTypes(&specs);
                }
                if dialog.Show(None).is_err() {
                    return None;
                }
                let item = dialog.GetResult().ok()?;
                let pwstr = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
                let path_str = pwstr.to_string().ok();
                CoTaskMemFree(Some(pwstr.as_ptr().cast()));
                path_str.map(PathBuf::from)
            }
        })
        .join()
        .ok()
        .flatten()
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use super::*;
    use gtk::prelude::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    fn add_filters(dialog: &gtk::FileChooserNative, filters: &[(String, String)]) {
        for (name, spec) in filters {
            let filter = gtk::FileFilter::new();
            filter.set_name(Some(name));
            for pat in spec.split(';') {
                let p = pat.trim();
                if !p.is_empty() {
                    filter.add_pattern(p);
                }
            }
            dialog.add_filter(filter);
        }
    }

    fn run_file_dialog(
        title: String,
        action: gtk::FileChooserAction,
        accept_label: &'static str,
        default_name: Option<String>,
        filters: Vec<(String, String)>,
    ) -> Option<PathBuf> {
        crate::linux_gtk::run_gtk_async(move |tx| {
            let dialog = gtk::FileChooserNative::new(
                Some(&title),
                gtk::Window::NONE,
                action,
                Some(accept_label),
                Some("Cancel"),
            );
            if matches!(action, gtk::FileChooserAction::Save) {
                dialog.set_do_overwrite_confirmation(true);
                if let Some(name) = default_name
                    && !name.is_empty()
                {
                    dialog.set_current_name(&name);
                }
            }
            add_filters(&dialog, &filters);

            let holder = Rc::new(RefCell::new(Some(dialog.clone())));
            let tx_cell = RefCell::new(Some(tx));
            let holder_cb = Rc::clone(&holder);
            dialog.connect_response(move |dlg, resp| {
                let chosen = if resp == gtk::ResponseType::Accept {
                    dlg.file().and_then(|f| f.path())
                } else {
                    None
                };
                if let Some(sender) = tx_cell.borrow_mut().take() {
                    let _ = sender.send(chosen);
                }
                dlg.destroy();
                *holder_cb.borrow_mut() = None;
            });
            dialog.show();
        })
        .ok()
        .flatten()
    }

    /// Opens a native Linux GTK/XDG Portal file-open dialog.
    pub fn pick_open_file(title: &str, filters: &[(&str, &str)]) -> Option<PathBuf> {
        let owned = filters
            .iter()
            .map(|(n, p)| ((*n).to_string(), (*p).to_string()))
            .collect();
        run_file_dialog(
            title.to_string(),
            gtk::FileChooserAction::Open,
            "Open",
            None,
            owned,
        )
    }

    /// Opens a native Linux GTK/XDG Portal folder-picker dialog.
    pub fn pick_folder(title: &str) -> Option<PathBuf> {
        run_file_dialog(
            title.to_string(),
            gtk::FileChooserAction::SelectFolder,
            "Select",
            None,
            Vec::new(),
        )
    }

    /// Opens a native Linux GTK/XDG Portal file-save dialog.
    pub fn pick_save_file(
        title: &str,
        default_name: &str,
        filters: &[(&str, &str)],
    ) -> Option<PathBuf> {
        let owned = filters
            .iter()
            .map(|(n, p)| ((*n).to_string(), (*p).to_string()))
            .collect();
        run_file_dialog(
            title.to_string(),
            gtk::FileChooserAction::Save,
            "Save",
            Some(default_name.to_string()),
            owned,
        )
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use super::*;

    fn apply_filters(mut dialog: rfd::FileDialog, filters: &[(&str, &str)]) -> rfd::FileDialog {
        for (name, spec) in filters {
            let exts: Vec<&str> = spec
                .split(';')
                .map(|p| p.trim().trim_start_matches('*').trim_start_matches('.'))
                .filter(|ext| !ext.is_empty() && *ext != "*")
                .collect();
            if !exts.is_empty() {
                dialog = dialog.add_filter(*name, &exts);
            }
        }
        dialog
    }

    pub fn pick_open_file(title: &str, filters: &[(&str, &str)]) -> Option<PathBuf> {
        let dialog = apply_filters(rfd::FileDialog::new().set_title(title), filters);
        dialog.pick_file()
    }

    pub fn pick_folder(title: &str) -> Option<PathBuf> {
        rfd::FileDialog::new().set_title(title).pick_folder()
    }

    pub fn pick_save_file(
        title: &str,
        default_name: &str,
        filters: &[(&str, &str)],
    ) -> Option<PathBuf> {
        let mut dialog = apply_filters(rfd::FileDialog::new().set_title(title), filters);
        if !default_name.is_empty() {
            dialog = dialog.set_file_name(default_name);
        }
        dialog.save_file()
    }
}

#[cfg(target_os = "android")]
mod imp {
    use super::*;

    pub fn pick_open_file(_title: &str, _filters: &[(&str, &str)]) -> Option<PathBuf> {
        None
    }

    pub fn pick_folder(_title: &str) -> Option<PathBuf> {
        None
    }

    pub fn pick_save_file(
        _title: &str,
        _default_name: &str,
        _filters: &[(&str, &str)],
    ) -> Option<PathBuf> {
        None
    }
}

pub use imp::{pick_folder, pick_open_file, pick_save_file};
