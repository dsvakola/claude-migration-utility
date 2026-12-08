mod app_info;
mod error;
mod scanner;
mod settings;
#[cfg(test)]
mod testutil;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use app_info::AppInfo;
use error::AppError;
use scanner::{Roots, ScanProgress, ScanReport};
use settings::AppSettings;
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager, State};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;

/// Shared state for the long-running scan.
#[derive(Default)]
struct ScanState {
    running: AtomicBool,
    cancel: Arc<AtomicBool>,
}

/// Clears the "running" flag even if the scan ends early.
struct RunningGuard<'a>(&'a AtomicBool);

impl Drop for RunningGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

fn settings_dir(app: &AppHandle) -> Result<PathBuf, AppError> {
    app.path()
        .app_data_dir()
        .map_err(|e| AppError::Message(format!("Could not find the application data folder: {e}")))
}

/// Product name, version and developer details for the About box and status bar.
#[tauri::command]
fn get_app_info(app: AppHandle) -> Result<AppInfo, AppError> {
    let pkg = app.package_info();
    Ok(AppInfo::new(
        &pkg.name,
        &pkg.version.to_string(),
        app_info::current_year(),
    ))
}

/// Opens the academy website in the default browser. The URL is fixed in Rust,
/// so the UI cannot open arbitrary addresses.
#[tauri::command]
fn open_website(app: AppHandle) -> Result<(), AppError> {
    app.opener()
        .open_url(app_info::WEBSITE, None::<&str>)
        .map_err(|e| AppError::Open {
            target: "the website".into(),
            reason: e.to_string(),
        })
}

/// Opens a new e-mail to the academy in the default mail program.
#[tauri::command]
fn open_email(app: AppHandle) -> Result<(), AppError> {
    let url = format!("mailto:{}", app_info::EMAIL);
    app.opener()
        .open_url(url, None::<&str>)
        .map_err(|e| AppError::Open {
            target: "the e-mail program".into(),
            reason: e.to_string(),
        })
}

/// Scans this PC on a background thread, sending progress through `on_progress`.
#[tauri::command]
async fn scan_environment(
    app: AppHandle,
    state: State<'_, ScanState>,
    on_progress: Channel<ScanProgress>,
) -> Result<ScanReport, AppError> {
    if state.running.swap(true, Ordering::SeqCst) {
        return Err(AppError::Busy);
    }
    let _guard = RunningGuard(&state.running);
    state.cancel.store(false, Ordering::SeqCst);

    let extra = settings::load(&settings_dir(&app)?)?.extra_paths;
    let roots = Roots::from_env(extra).ok_or_else(|| {
        AppError::Message("Could not find the user profile folders (USERPROFILE, APPDATA).".into())
    })?;
    let cancel = Arc::clone(&state.cancel);
    tauri::async_runtime::spawn_blocking(move || {
        let mut emit = |s: &scanner::walk::Snapshot<'_>| {
            let _ = on_progress.send(ScanProgress::from(s));
        };
        scanner::scan(&roots, &cancel, &mut emit).map_err(|_| AppError::Cancelled)
    })
    .await
    .map_err(|e| AppError::Message(format!("The scan stopped unexpectedly: {e}")))?
}

/// Asks a running scan to stop. It ends within a moment.
#[tauri::command]
fn cancel_scan(state: State<'_, ScanState>) {
    state.cancel.store(true, Ordering::SeqCst);
}

#[tauri::command]
fn get_settings(app: AppHandle) -> Result<AppSettings, AppError> {
    settings::load(&settings_dir(&app)?)
}

/// Lets the user pick folders (`folders = true`) or files to add to the backup.
/// Returns the updated settings, or None when the dialog was cancelled.
#[tauri::command]
async fn add_extra_paths(app: AppHandle, folders: bool) -> Result<Option<AppSettings>, AppError> {
    let dialog_app = app.clone();
    let picked = tauri::async_runtime::spawn_blocking(move || {
        let dialog = dialog_app.dialog().file();
        if folders {
            dialog
                .set_title("Add folders to the backup")
                .blocking_pick_folders()
        } else {
            dialog
                .set_title("Add files to the backup")
                .blocking_pick_files()
        }
    })
    .await
    .map_err(|e| AppError::Message(format!("The file dialog failed: {e}")))?;

    let Some(picked) = picked else {
        return Ok(None);
    };
    let paths: Vec<String> = picked
        .into_iter()
        .filter_map(|p| p.into_path().ok())
        .map(|p| p.display().to_string())
        .collect();
    let dir = settings_dir(&app)?;
    let mut s = settings::load(&dir)?;
    s.add_paths(paths);
    settings::save(&dir, &s)?;
    Ok(Some(s))
}

/// Removes a path the user added earlier. Nothing on disk is touched.
#[tauri::command]
fn remove_extra_path(app: AppHandle, path: String) -> Result<AppSettings, AppError> {
    let dir = settings_dir(&app)?;
    let mut s = settings::load(&dir)?;
    if s.remove_path(&path) {
        settings::save(&dir, &s)?;
    }
    Ok(s)
}

/// Shows a file or folder in File Explorer.
#[tauri::command]
fn reveal_path(app: AppHandle, path: String) -> Result<(), AppError> {
    let p = PathBuf::from(&path);
    if !p.exists() {
        return Err(AppError::Message(format!("\"{path}\" no longer exists.")));
    }
    app.opener()
        .reveal_item_in_dir(&p)
        .map_err(|e| AppError::Open {
            target: format!("\"{path}\" in File Explorer"),
            reason: e.to_string(),
        })
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let result = tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .manage(ScanState::default())
        .invoke_handler(tauri::generate_handler![
            get_app_info,
            open_website,
            open_email,
            scan_environment,
            cancel_scan,
            get_settings,
            add_extra_paths,
            remove_extra_path,
            reveal_path
        ])
        .run(tauri::generate_context!());
    if let Err(e) = result {
        eprintln!("Claude Migration Utility could not start: {e}");
        std::process::exit(1);
    }
}
