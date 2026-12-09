mod app_info;
mod backup;
mod error;
mod prereq;
mod restore;
mod scanner;
mod settings;
#[cfg(test)]
mod testutil;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use app_info::AppInfo;
use backup::BackupReport;
use backup::control::{BackupProgress, Control, Phase, Tracker};
use backup::format::{FORMAT, Header};
use backup::verify::VerifyReport;
use error::AppError;
use restore::journal::{JournalSummary, UndoReport};
use restore::mapping::Rule;
use restore::{RestoreOptions, RestorePlan, RestoreReport, RuleSuggestion};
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
    /// The last finished scan; the backup takes its items from here.
    last: Mutex<Option<ScanReport>>,
}

/// Shared state for a running backup or verification.
#[derive(Default)]
struct BackupState {
    running: AtomicBool,
    cancel: Arc<AtomicBool>,
    pause: Arc<AtomicBool>,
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
    let report = tauri::async_runtime::spawn_blocking(move || {
        let mut emit = |s: &scanner::walk::Snapshot<'_>| {
            let _ = on_progress.send(ScanProgress::from(s));
        };
        scanner::scan(&roots, &cancel, &mut emit).map_err(|_| AppError::Cancelled)
    })
    .await
    .map_err(|e| AppError::Message(format!("The scan stopped unexpectedly: {e}")))??;
    if let Ok(mut last) = state.last.lock() {
        *last = Some(report.clone());
    }
    Ok(report)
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

/// Asks where to save the backup. Returns None when the dialog is cancelled.
#[tauri::command]
async fn choose_backup_file(
    app: AppHandle,
    state: State<'_, ScanState>,
) -> Result<Option<String>, AppError> {
    let computer = state
        .last
        .lock()
        .ok()
        .and_then(|l| l.as_ref().map(|r| r.computer_name.clone()))
        .unwrap_or_default();
    let name = format!(
        "Claude-Backup_{}{}.{}",
        if computer.is_empty() {
            String::new()
        } else {
            format!("{computer}_")
        },
        backup::win::local_time().1,
        backup::format::EXTENSION
    );
    let picked = tauri::async_runtime::spawn_blocking(move || {
        app.dialog()
            .file()
            .set_title("Save the backup")
            .set_file_name(&name)
            .add_filter(
                "Claude Migration Utility backup",
                &[backup::format::EXTENSION],
            )
            .blocking_save_file()
    })
    .await
    .map_err(|e| AppError::Message(format!("The file dialog failed: {e}")))?;
    Ok(picked.and_then(|p| p.into_path().ok()).map(|mut p| {
        let has_ext = p
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case(backup::format::EXTENSION));
        if !has_ext {
            let mut s = p.into_os_string();
            s.push(format!(".{}", backup::format::EXTENSION));
            p = PathBuf::from(s);
        }
        p.display().to_string()
    }))
}

/// Asks for an existing backup file to open. Returns None when cancelled.
#[tauri::command]
async fn choose_backup_to_open(app: AppHandle) -> Result<Option<String>, AppError> {
    let picked = tauri::async_runtime::spawn_blocking(move || {
        app.dialog()
            .file()
            .set_title("Choose a backup file")
            .add_filter(
                "Claude Migration Utility backup",
                &[backup::format::EXTENSION],
            )
            .blocking_pick_file()
    })
    .await
    .map_err(|e| AppError::Message(format!("The file dialog failed: {e}")))?;
    Ok(picked
        .and_then(|p| p.into_path().ok())
        .map(|p| p.display().to_string()))
}

/// Asks for a folder (for a restore mapping). Returns None when cancelled.
#[tauri::command]
async fn choose_folder(app: AppHandle, start: Option<String>) -> Result<Option<String>, AppError> {
    let picked = tauri::async_runtime::spawn_blocking(move || {
        let mut d = app
            .dialog()
            .file()
            .set_title("Choose the folder on this PC");
        if let Some(dir) = start.map(PathBuf::from).filter(|p| p.is_dir()) {
            d = d.set_directory(dir);
        }
        d.blocking_pick_folder()
    })
    .await
    .map_err(|e| AppError::Message(format!("The folder dialog failed: {e}")))?;
    Ok(picked
        .and_then(|p| p.into_path().ok())
        .map(|p| p.display().to_string()))
}

fn start_backup_task(state: &BackupState) -> Result<RunningGuard<'_>, AppError> {
    if state.running.swap(true, Ordering::SeqCst) {
        return Err(AppError::Message(
            "A backup or check is already running. Wait for it to finish or cancel it.".into(),
        ));
    }
    state.cancel.store(false, Ordering::SeqCst);
    state.pause.store(false, Ordering::SeqCst);
    Ok(RunningGuard(&state.running))
}

/// Backs up the ticked items (`ids`, from the last scan) into `destination`,
/// then verifies the file. Runs on a background thread.
#[tauri::command]
async fn create_backup(
    app: AppHandle,
    scan: State<'_, ScanState>,
    state: State<'_, BackupState>,
    ids: Vec<String>,
    destination: String,
    on_progress: Channel<BackupProgress>,
) -> Result<BackupReport, AppError> {
    let report = scan
        .last
        .lock()
        .ok()
        .and_then(|l| l.clone())
        .ok_or_else(|| AppError::Message("Scan this PC first.".into()))?;
    let env = scanner::registry::string_values(scanner::registry::HKEY_CURRENT_USER, "Environment");
    let sel = backup::select::select(&report, &ids, &env);
    if sel.sources.is_empty() {
        return Err(AppError::Message(
            "Nothing is ticked for the backup.".into(),
        ));
    }
    let _guard = start_backup_task(&state)?;
    let (created_local, _) = backup::win::local_time();
    let header = Header {
        format: FORMAT,
        app_version: app.package_info().version.to_string(),
        created_ms: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0),
        created_local,
        computer_name: report.computer_name.clone(),
        user_name: report.user_name.clone(),
        home: report.home.clone(),
        sources: sel.sources,
        tools: sel.tools,
        environment: sel.environment,
        planned_files: 0,
        planned_bytes: 0,
    };
    let (cancel, pause) = (Arc::clone(&state.cancel), Arc::clone(&state.pause));
    tauri::async_runtime::spawn_blocking(move || {
        let ctl = Control::new(&cancel, &pause);
        let mut emit = |p: &BackupProgress| {
            let _ = on_progress.send(p.clone());
        };
        backup::create(header, &PathBuf::from(destination), &ctl, &mut emit)
    })
    .await
    .map_err(|e| AppError::Message(format!("The backup stopped unexpectedly: {e}")))?
}

/// Reads a backup file back and checks every file against its hash.
#[tauri::command]
async fn verify_backup(
    state: State<'_, BackupState>,
    path: String,
    on_progress: Channel<BackupProgress>,
) -> Result<VerifyReport, AppError> {
    let _guard = start_backup_task(&state)?;
    let (cancel, pause) = (Arc::clone(&state.cancel), Arc::clone(&state.pause));
    tauri::async_runtime::spawn_blocking(move || {
        let ctl = Control::new(&cancel, &pause);
        let mut emit = |p: &BackupProgress| {
            let _ = on_progress.send(p.clone());
        };
        let mut t = Tracker::new(&mut emit, Phase::Verifying, 0, 0);
        backup::verify::verify(&PathBuf::from(path), &ctl, &mut t)
    })
    .await
    .map_err(|e| AppError::Message(format!("The check stopped unexpectedly: {e}")))?
}

/// Reads the description of a backup file (where and when it was made).
#[tauri::command]
async fn read_backup_info(path: String) -> Result<Header, AppError> {
    tauri::async_runtime::spawn_blocking(move || backup::verify::read_header(&PathBuf::from(path)))
        .await
        .map_err(|e| AppError::Message(format!("Reading the backup failed: {e}")))?
}

/// Pauses or resumes the running backup or check.
#[tauri::command]
fn pause_backup(state: State<'_, BackupState>, paused: bool) {
    state.pause.store(paused, Ordering::SeqCst);
}

/// Cancels the running backup or check. A half-written file is deleted.
#[tauri::command]
fn cancel_backup(state: State<'_, BackupState>) {
    state.cancel.store(true, Ordering::SeqCst);
    state.pause.store(false, Ordering::SeqCst);
}

fn restores_dir(app: &AppHandle) -> Result<PathBuf, AppError> {
    Ok(settings_dir(app)?.join("restores"))
}

fn this_home() -> String {
    std::env::var("USERPROFILE").unwrap_or_default()
}

/// What the restore screen needs first: the backup's sources, suggested
/// path mappings, and running Claude programs.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct RestoreSetup {
    plan: RestorePlan,
    rules: Vec<RuleSuggestion>,
    running: Vec<String>,
}

#[tauri::command]
async fn prepare_restore(path: String) -> Result<RestoreSetup, AppError> {
    tauri::async_runtime::spawn_blocking(move || {
        let header = backup::verify::read_header(&PathBuf::from(&path))?;
        let home = this_home();
        let drives = restore::this_pc_drives();
        let system = std::env::var("SystemDrive")
            .ok()
            .and_then(|s| s.chars().next())
            .unwrap_or('C')
            .to_ascii_uppercase();
        let rules = restore::suggest_rules(&header, &home, &drives, system);
        let plain: Vec<Rule> = rules
            .iter()
            .map(|r| Rule {
                from: r.from.clone(),
                to: r.to.clone(),
            })
            .collect();
        Ok(RestoreSetup {
            plan: restore::plan(header, &plain, &home, &drives),
            rules,
            running: restore::processes::running_claude(),
        })
    })
    .await
    .map_err(|e| AppError::Message(format!("Reading the backup failed: {e}")))?
}

/// Where each source goes with the edited mappings.
#[tauri::command]
async fn preview_restore(path: String, rules: Vec<Rule>) -> Result<RestorePlan, AppError> {
    tauri::async_runtime::spawn_blocking(move || {
        let header = backup::verify::read_header(&PathBuf::from(&path))?;
        Ok(restore::plan(
            header,
            &rules,
            &this_home(),
            &restore::this_pc_drives(),
        ))
    })
    .await
    .map_err(|e| AppError::Message(format!("Reading the backup failed: {e}")))?
}

/// Drives that may be too full for the chosen items.
#[tauri::command]
async fn check_space(
    path: String,
    rules: Vec<Rule>,
    sources: Vec<u32>,
) -> Result<Vec<restore::SpaceIssue>, AppError> {
    tauri::async_runtime::spawn_blocking(move || {
        let header = backup::verify::read_header(&PathBuf::from(&path))?;
        let plan = restore::plan(header, &rules, &this_home(), &restore::this_pc_drives());
        Ok(restore::space_problems(&plan, &sources))
    })
    .await
    .map_err(|e| AppError::Message(format!("Checking free space failed: {e}")))?
}

/// Claude programs that are running now.
#[tauri::command]
async fn running_claude() -> Vec<String> {
    tauri::async_runtime::spawn_blocking(restore::processes::running_claude)
        .await
        .unwrap_or_default()
}

/// Checks the backup, then restores the chosen sources. Replaced files are
/// kept so the restore can be undone.
#[tauri::command]
async fn start_restore(
    app: AppHandle,
    state: State<'_, BackupState>,
    path: String,
    options: RestoreOptions,
    on_progress: Channel<BackupProgress>,
) -> Result<RestoreReport, AppError> {
    if options.sources.is_empty() {
        return Err(AppError::Message("Nothing is ticked to restore.".into()));
    }
    let records = restores_dir(&app)?;
    let _guard = start_backup_task(&state)?;
    let (cancel, pause) = (Arc::clone(&state.cancel), Arc::clone(&state.pause));
    tauri::async_runtime::spawn_blocking(move || {
        let backup = PathBuf::from(&path);
        let header = backup::verify::read_header(&backup)?;
        let plan = restore::plan(
            header,
            &options.rules,
            &this_home(),
            &restore::this_pc_drives(),
        );
        if let Some(p) = plan
            .sources
            .iter()
            .find(|s| options.sources.contains(&s.index) && !s.problem.is_empty())
        {
            return Err(AppError::Message(format!("{}: {}", p.label, p.problem)));
        }
        // Known sizes: refuse. Estimated (older backups): the screen
        // warned and the user chose to go on.
        let space: Vec<String> = restore::space_problems(&plan, &options.sources)
            .into_iter()
            .filter(|i| !i.estimated)
            .map(|i| i.message)
            .collect();
        if !space.is_empty() {
            return Err(AppError::Message(format!(
                "Not enough free space. {}",
                space.join(" ")
            )));
        }
        let ctl = Control::new(&cancel, &pause);
        let mut emit = |p: &BackupProgress| {
            let _ = on_progress.send(p.clone());
        };
        restore::restore(
            &backup,
            &options,
            &records,
            restore::env::USER_ENV_KEY,
            &ctl,
            &mut emit,
        )
    })
    .await
    .map_err(|e| AppError::Message(format!("The restore stopped unexpectedly: {e}")))?
}

/// Programs from the backup and whether this PC has them.
#[tauri::command]
async fn check_prerequisites(path: String) -> Result<Vec<prereq::Prerequisite>, AppError> {
    tauri::async_runtime::spawn_blocking(move || {
        let header = backup::verify::read_header(&PathBuf::from(&path))?;
        let home = PathBuf::from(this_home());
        let local = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(r"AppData\Local"));
        Ok(prereq::check(&header.tools, &home, &local))
    })
    .await
    .map_err(|e| AppError::Message(format!("Checking the programs failed: {e}")))?
}

/// Installs one program with winget; each output line is sent to `on_output`.
#[tauri::command]
async fn install_prerequisite(
    state: State<'_, BackupState>,
    id: String,
    old_version: Option<String>,
    on_output: Channel<String>,
) -> Result<prereq::InstallReport, AppError> {
    let _guard = start_backup_task(&state)?;
    let (cancel, pause) = (Arc::clone(&state.cancel), Arc::clone(&state.pause));
    tauri::async_runtime::spawn_blocking(move || {
        let ctl = Control::new(&cancel, &pause);
        let mut send = |l: &str| {
            let _ = on_output.send(l.to_string());
        };
        prereq::install(&id, old_version.as_deref(), &ctl, &mut send)
    })
    .await
    .map_err(|e| AppError::Message(format!("The installation stopped unexpectedly: {e}")))?
}

/// How the backup's user variables would be set on this PC.
#[tauri::command]
async fn plan_environment(
    path: String,
    rules: Vec<Rule>,
) -> Result<Vec<restore::env::EnvPlan>, AppError> {
    tauri::async_runtime::spawn_blocking(move || {
        let header = backup::verify::read_header(&PathBuf::from(&path))?;
        let m = restore::mapping::Mapper::new(&rules);
        Ok(restore::env::plan_for_user(&header.environment, &m))
    })
    .await
    .map_err(|e| AppError::Message(format!("Reading the backup failed: {e}")))?
}

/// Earlier restores, newest first.
#[tauri::command]
fn list_restores(app: AppHandle) -> Result<Vec<JournalSummary>, AppError> {
    Ok(restore::journal::list(&restores_dir(&app)?))
}

/// Undoes an earlier restore (`id` from list_restores).
#[tauri::command]
async fn undo_restore(app: AppHandle, id: String) -> Result<UndoReport, AppError> {
    let dir = record_dir(&app, &id)?;
    tauri::async_runtime::spawn_blocking(move || restore::journal::undo(&dir))
        .await
        .map_err(|e| AppError::Message(format!("The undo stopped unexpectedly: {e}")))?
}

/// The folder of an earlier restore; `id` must be a plain folder name.
fn record_dir(app: &AppHandle, id: &str) -> Result<PathBuf, AppError> {
    if id.is_empty() || id.contains(['\\', '/', ':']) || id.contains("..") {
        return Err(AppError::Message("Unknown restore.".into()));
    }
    Ok(restores_dir(app)?.join(id))
}

/// Moves the record of an earlier restore to the Recycle Bin. That restore
/// can then no longer be undone.
#[tauri::command]
async fn remove_restore_record(
    app: AppHandle,
    state: State<'_, BackupState>,
    id: String,
) -> Result<(), AppError> {
    let dir = record_dir(&app, &id)?;
    let _guard = start_backup_task(&state)?;
    tauri::async_runtime::spawn_blocking(move || restore::journal::remove(&dir))
        .await
        .map_err(|e| AppError::Message(format!("Removing the record failed: {e}")))?
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let result = tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .manage(ScanState::default())
        .manage(BackupState::default())
        .invoke_handler(tauri::generate_handler![
            get_app_info,
            open_website,
            open_email,
            scan_environment,
            cancel_scan,
            get_settings,
            add_extra_paths,
            remove_extra_path,
            reveal_path,
            choose_backup_file,
            choose_backup_to_open,
            create_backup,
            verify_backup,
            read_backup_info,
            pause_backup,
            cancel_backup,
            choose_folder,
            prepare_restore,
            preview_restore,
            running_claude,
            check_space,
            start_restore,
            list_restores,
            check_prerequisites,
            install_prerequisite,
            plan_environment,
            undo_restore,
            remove_restore_record
        ])
        .run(tauri::generate_context!());
    if let Err(e) = result {
        eprintln!("Claude Migration Utility could not start: {e}");
        std::process::exit(1);
    }
}
