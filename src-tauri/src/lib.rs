mod app_info;
mod error;

use app_info::AppInfo;
use error::AppError;
use tauri_plugin_opener::OpenerExt;

/// Product name, version and developer details for the About box and status bar.
#[tauri::command]
fn get_app_info(app: tauri::AppHandle) -> Result<AppInfo, AppError> {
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
fn open_website(app: tauri::AppHandle) -> Result<(), AppError> {
    app.opener()
        .open_url(app_info::WEBSITE, None::<&str>)
        .map_err(|e| AppError::Open {
            target: "the website".into(),
            reason: e.to_string(),
        })
}

/// Opens a new e-mail to the academy in the default mail program.
#[tauri::command]
fn open_email(app: tauri::AppHandle) -> Result<(), AppError> {
    let url = format!("mailto:{}", app_info::EMAIL);
    app.opener()
        .open_url(url, None::<&str>)
        .map_err(|e| AppError::Open {
            target: "the e-mail program".into(),
            reason: e.to_string(),
        })
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let result = tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![
            get_app_info,
            open_website,
            open_email
        ])
        .run(tauri::generate_context!());
    if let Err(e) = result {
        eprintln!("Claude Migration Utility could not start: {e}");
        std::process::exit(1);
    }
}
