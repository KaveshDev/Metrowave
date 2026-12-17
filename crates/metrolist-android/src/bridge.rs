use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

use jni::JNIEnv;
use jni::JavaVM;
#[cfg(target_os = "android")]
use jni::objects::JValue;
use jni::objects::{GlobalRef, JObject, JString};
use metrolist_core::AppController;
use metrolist_integrations::listen_together::{ListenTogetherClient, RoomState};
use metrolist_settings::AppPaths;
use tokio::runtime::{Builder, Runtime};

pub struct AndroidEngine {
    pub rt: Runtime,
    pub ctrl: Arc<AppController>,
    pub lt_client: Mutex<Option<Arc<ListenTogetherClient>>>,
    pub lt_room: Mutex<Option<RoomState>>,
    pub lt_events: Arc<Mutex<VecDeque<String>>>,
}

static ENGINE: OnceLock<AndroidEngine> = OnceLock::new();
static BOTGUARD_BRIDGE: OnceLock<(JavaVM, GlobalRef)> = OnceLock::new();

pub fn engine() -> Result<&'static AndroidEngine, String> {
    ENGINE
        .get()
        .ok_or_else(|| "NativeEngine not initialized".to_string())
}

pub fn init_engine(
    env: &mut JNIEnv<'_>,
    context: JObject<'_>,
    files_dir: &str,
    cache_dir: &str,
    bridge_obj: JObject<'_>,
) -> Result<&'static AndroidEngine, String> {
    if let Some(existing) = ENGINE.get() {
        return Ok(existing);
    }

    #[cfg(target_os = "android")]
    {
        let _ = rustls::crypto::ring::default_provider().install_default();
        let ctx_dup = env
            .new_local_ref(&context)
            .map_err(|e| format!("JNI local ref failed: {e}"))?;
        let raw_env = env.get_raw().cast::<jni_rpv::sys::JNIEnv>();
        let raw_ctx = ctx_dup.into_raw().cast::<jni_rpv::sys::_jobject>();
        let mut rpv_unowned = unsafe { jni_rpv::EnvUnowned::from_raw(raw_env) };
        match rpv_unowned
            .with_env(|rpv_env| {
                let rpv_ctx = unsafe { jni_rpv::objects::JObject::from_raw(rpv_env, raw_ctx) };
                rustls_platform_verifier::android::init_with_env(rpv_env, rpv_ctx)
            })
            .into_outcome()
        {
            jni_rpv::Outcome::Ok(()) => {}
            jni_rpv::Outcome::Err(e) => {
                tracing::warn!(
                    "TLS platform verifier init failed; continuing with webpki-roots: {e:?}"
                );
            }
            jni_rpv::Outcome::Panic(_) => {
                tracing::warn!("TLS platform verifier init panicked; continuing with webpki-roots");
            }
        }
    }
    #[cfg(not(target_os = "android"))]
    let _ = (&*env, context);

    let root = PathBuf::from(files_dir);
    let mut paths = AppPaths::from_isolated_root(root.clone());
    if !cache_dir.trim().is_empty() {
        paths.cache_dir = PathBuf::from(cache_dir);
    }
    metrolist_settings::dpapi::set_android_vault_dir(paths.state_dir.clone());

    if !bridge_obj.is_null()
        && let Ok(vm) = env.get_java_vm()
        && let Ok(gref) = env.new_global_ref(bridge_obj)
    {
        let _ = BOTGUARD_BRIDGE.set((vm, gref));
        #[cfg(target_os = "android")]
        metrolist_win::register_android_botguard_evaluator(evaluate_botguard_via_jvm);
    }

    // Compact multi-thread runtime (2 worker threads, 1 MiB stack) to keep RAM & CPU modest on mobile.
    let rt = Builder::new_multi_thread()
        .worker_threads(2)
        .thread_stack_size(1024 * 1024)
        .thread_name("metrowave-rt")
        .enable_all()
        .build()
        .map_err(|e| format!("Tokio runtime init failed: {e}"))?;

    let ctrl = Arc::new(
        AppController::initialize(paths).map_err(|e| format!("Controller init failed: {e}"))?,
    );

    let instance = AndroidEngine {
        rt,
        ctrl,
        lt_client: Mutex::new(None),
        lt_room: Mutex::new(None),
        lt_events: Arc::new(Mutex::new(VecDeque::with_capacity(32))),
    };
    let _ = ENGINE.set(instance);
    engine()
}

#[cfg(target_os = "android")]
fn evaluate_botguard_via_jvm(
    origin_url: &str,
    user_agent: &str,
    init_script: &str,
    script: &str,
) -> std::result::Result<String, String> {
    let (vm, bridge_ref) = BOTGUARD_BRIDGE
        .get()
        .ok_or_else(|| "BotGuard bridge unavailable".to_string())?;
    let mut env = vm
        .attach_current_thread()
        .map_err(|e| format!("JNI attach failed: {e}"))?;
    let j_origin = env
        .new_string(origin_url)
        .map_err(|e| format!("JNI string err: {e}"))?;
    let j_ua = env
        .new_string(user_agent)
        .map_err(|e| format!("JNI string err: {e}"))?;
    let j_init = env
        .new_string(init_script)
        .map_err(|e| format!("JNI string err: {e}"))?;
    let j_script = env
        .new_string(script)
        .map_err(|e| format!("JNI string err: {e}"))?;

    let result = env
        .call_method(
            bridge_ref.as_obj(),
            "evaluateBotGuard",
            "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
            &[
                JValue::Object(&j_origin),
                JValue::Object(&j_ua),
                JValue::Object(&j_init),
                JValue::Object(&j_script),
            ],
        )
        .map_err(|e| format!("Kotlin evaluateBotGuard call failed: {e}"))?;

    let obj = result
        .l()
        .map_err(|e| format!("JNI return type error: {e}"))?;
    if obj.is_null() {
        return Err("BotGuard returned null".into());
    }
    let jstr = JString::from(obj);
    let out: String = env
        .get_string(&jstr)
        .map_err(|e| format!("JNI get_string failed: {e}"))?
        .into();
    if let Some(err_msg) = out.strip_prefix("__BOTGUARD_ERR__:") {
        Err(err_msg.to_string())
    } else {
        Ok(out)
    }
}

pub fn get_string(env: &mut JNIEnv<'_>, s: JString<'_>) -> Result<String, String> {
    if s.is_null() {
        return Err("Unexpected null string argument".into());
    }
    env.get_string(&s)
        .map(Into::into)
        .map_err(|e| format!("Invalid JNI UTF-8 string: {e}"))
}

pub fn opt_string(env: &mut JNIEnv<'_>, s: JString<'_>) -> Option<String> {
    if s.is_null() {
        return None;
    }
    env.get_string(&s)
        .ok()
        .map(String::from)
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

pub fn return_jstring<'local>(env: &mut JNIEnv<'local>, json: String) -> JString<'local> {
    env.new_string(&json)
        .unwrap_or_else(|_| env.new_string(r#"{"ok":false,"error":"OOM"}"#).unwrap())
}
