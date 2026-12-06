use crate::error::{Result, WinError};
use gtk::glib;
use std::sync::{OnceLock, mpsc};

struct GtkRuntime {
    main_context: glib::MainContext,
}

static GTK_RUNTIME: OnceLock<std::result::Result<GtkRuntime, String>> = OnceLock::new();

pub fn is_gtk_available() -> bool {
    ensure_runtime().is_ok()
}

fn ensure_runtime() -> Result<&'static GtkRuntime> {
    let res = GTK_RUNTIME.get_or_init(|| {
        let (ready_tx, ready_rx) =
            mpsc::channel::<std::result::Result<glib::MainContext, String>>();
        let spawn_res = std::thread::Builder::new()
            .name("Metrowave-GTK".into())
            .spawn(move || {
                if let Err(e) = gtk::init() {
                    let _ = ready_tx.send(Err(format!("GTK initialization failed: {e}")));
                    return;
                }
                let ctx = glib::MainContext::default();
                let main_loop = glib::MainLoop::new(Some(&ctx), false);
                let _ = ready_tx.send(Ok(ctx));
                main_loop.run();
            });
        if let Err(e) = spawn_res {
            return Err(format!("Failed to spawn GTK thread: {e}"));
        }
        match ready_rx.recv_timeout(std::time::Duration::from_secs(10)) {
            Ok(Ok(main_context)) => Ok(GtkRuntime { main_context }),
            Ok(Err(e)) => Err(e),
            Err(_) => Err("Timed out initializing GTK main loop".into()),
        }
    });
    res.as_ref().map_err(|e| WinError::Platform(e.clone()))
}

pub fn post_gtk<F>(f: F) -> Result<()>
where
    F: FnOnce() + Send + 'static,
{
    let rt = ensure_runtime()?;
    rt.main_context.invoke(f);
    Ok(())
}

pub fn run_gtk_sync<T, F>(f: F) -> Result<T>
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
{
    let rt = ensure_runtime()?;
    if gtk::is_initialized_main_thread() {
        return Ok(f());
    }
    let (tx, rx) = mpsc::channel::<T>();
    rt.main_context.invoke(move || {
        let _ = tx.send(f());
    });
    rx.recv()
        .map_err(|_| WinError::Platform("GTK worker channel closed".into()))
}

pub fn run_gtk_async<T, F>(f: F) -> Result<T>
where
    T: Send + 'static,
    F: FnOnce(mpsc::Sender<T>) + Send + 'static,
{
    let rt = ensure_runtime()?;
    let (tx, rx) = mpsc::channel::<T>();
    rt.main_context.invoke(move || {
        f(tx);
    });
    rx.recv()
        .map_err(|_| WinError::Platform("GTK async response cancelled".into()))
}
