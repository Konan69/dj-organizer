//! Shared ONNX Runtime environment & cached session pool (CUDA -> DirectML -> CPU).
//!
//! Caches loaded sessions by canonical file path so batch library analysis pays model load cost
//! once per app lifetime instead of once per track.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use ort::{environment::Environment, ep, session::Session};

pub(crate) fn environment() -> Option<&'static Environment> {
    static ENVIRONMENT: OnceLock<Option<Environment>> = OnceLock::new();
    ENVIRONMENT
        .get_or_init(|| {
            let lib_name = format!(
                "{}onnxruntime{}",
                std::env::consts::DLL_PREFIX,
                std::env::consts::DLL_SUFFIX
            );
            let library = std::env::var_os("ORT_DYLIB_PATH")
                .filter(|path| !path.is_empty())
                .or_else(|| {
                    // Prefer a bundled DirectML/CUDA onnxruntime next to Headroom.exe over older System32 DLLs
                    std::env::current_exe()
                        .ok()?
                        .parent()?
                        .join(&lib_name)
                        .is_file()
                        .then(|| {
                            std::env::current_exe()
                                .unwrap()
                                .parent()
                                .unwrap()
                                .join(&lib_name)
                                .into_os_string()
                        })
                })
                .unwrap_or_else(|| lib_name.into());
            let config = ort::init_from(library).ok()?;
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                config.with_telemetry(false).build().ok()
            }))
            .ok()
            .flatten()
        })
        .as_ref()
}

pub(crate) fn load_cached_session(model_path: &Path) -> Option<Arc<Mutex<Session>>> {
    if !model_path.is_file() {
        return None;
    }
    static POOL: OnceLock<Mutex<HashMap<PathBuf, Arc<Mutex<Session>>>>> = OnceLock::new();
    let pool = POOL.get_or_init(|| Mutex::new(HashMap::new()));
    let key = model_path
        .canonicalize()
        .unwrap_or_else(|_| model_path.to_path_buf());
    if let Some(existing) = pool.lock().unwrap().get(&key).cloned() {
        return Some(existing);
    }

    let env = environment()?;
    let log_ep = std::env::var_os("HEADROOM_ORT_LOG").is_some();
    let names = ["CUDA", "DirectML", "CPU"];
    let providers = [
        ep::CUDA::default().build(),
        ep::DirectML::default().build(),
        ep::CPU::default().build(),
    ];
    for (index, provider) in providers.into_iter().enumerate() {
        let built = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<Session, String> {
            let builder = Session::builder(env)
                .map_err(|e| e.to_string())?
                .with_execution_providers([provider.error_on_failure()])
                .map_err(|e| e.to_string())?;
            let mut builder = if index == 1 {
                builder
                    .with_memory_pattern(false)
                    .map_err(|e| e.to_string())?
                    .with_parallel_execution(false)
                    .map_err(|e| e.to_string())?
            } else {
                builder
            };
            builder.commit_from_file(&key).map_err(|e| e.to_string())
        }));
        match built {
            Ok(Ok(session)) => {
                if log_ep {
                    eprintln!("[ort_env] Loaded {} on {}", key.display(), names[index]);
                }
                let arc = Arc::new(Mutex::new(session));
                pool.lock().unwrap().insert(key, Arc::clone(&arc));
                return Some(arc);
            }
            Ok(Err(err)) if log_ep => {
                eprintln!("[ort_env] {} unavailable for {}: {err}", names[index], key.display());
            }
            _ => {}
        }
    }
    None
}
