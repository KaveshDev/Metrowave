use std::path::PathBuf;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoTaskMemFree, CoUninitialize,
};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FOS_FORCEFILESYSTEM, FOS_OVERWRITEPROMPT, FOS_PATHMUSTEXIST, FOS_PICKFOLDERS, FileOpenDialog,
    FileSaveDialog, IFileOpenDialog, IFileSaveDialog, SIGDN_FILESYSPATH,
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
            let _ =
                dialog.SetOptions(opts | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST);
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
