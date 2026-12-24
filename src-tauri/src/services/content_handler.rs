// Content handler module for opening various content types.
use crate::database::DbState;
use crate::error::AppError;
use crate::infrastructure::repository::clipboard_repo::ClipboardRepository;
use crate::infrastructure::repository::settings_repo::SettingsRepository;
#[cfg(target_os = "windows")]
use crate::infrastructure::windows_api::apps::launch_uwp_with_file;
use base64::{engine::general_purpose, Engine as _};
use std::collections::HashMap;
use std::io::Read;
#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Condvar, LazyLock, Mutex};
use std::time::{Duration, Instant, SystemTime};
use tauri::{Emitter, Manager, State};

const MAX_WATCHED_PREVIEW_ENTRIES: usize = 32;
const WATCH_IDLE_TIMEOUT_SECS: u64 = 3600;

struct WatchedEntryInfo {
    app_handle: tauri::AppHandle,
    path: std::path::PathBuf,
    content_type: String,
    keep_path_on_change: bool,
    last_mtime: Option<SystemTime>,
    last_activity: Instant,
}

static WATCHED_PREVIEW_ENTRIES: LazyLock<(Mutex<HashMap<i64, WatchedEntryInfo>>, Condvar)> =
    LazyLock::new(|| (Mutex::new(HashMap::new()), Condvar::new()));
static WATCHER_THREAD_STARTED: AtomicBool = AtomicBool::new(false);

#[tauri::command]
pub async fn open_content(
    app_handle: tauri::AppHandle,
    state: State<'_, DbState>,
    id: i64,
    mut content: String,
    content_type: String,
) -> Result<(), AppError> {
    let mut html_content = None;
    // 0. Resolve full content if ID is provided and content is placeholder/truncated
    if id != 0 {
        if id > 0 {
            // Fetch from Database
            if let Ok(Some((full_content, _, full_html))) =
                state.repo.get_entry_content_with_html(id)
            {
                content = full_content;
                html_content = full_html;
            }
        } else {
            // Fetch from Session
            let session = app_handle.state::<crate::app_state::SessionHistory>();
            let session_items = session.0.lock().unwrap();
            if let Some(item) = session_items.iter().find(|i| i.id == id) {
                content = item.content.clone();
                html_content = item.html_content.clone();
            }
        }
    }

    // Increment use count if ID is provided
    if id > 0 {
        let _ = state.repo.increment_use_count(id);
    }

    let app_path = get_app_path_for_content_type(&state, &content_type)?;
    let filename = if id != 0 {
        if id > 0 {
            format!("TieZ_Clip_entry_{}", id)
        } else {
            format!("TieZ_Clip_session_{}", id.abs())
        }
    } else {
        static TEMP_FILE_COUNTER: AtomicU64 = AtomicU64::new(1);
        let count = TEMP_FILE_COUNTER.fetch_add(1, Ordering::Relaxed);
        format!(
            "TieZ_Clip_temp_{}_{:x}",
            chrono::Utc::now().format("%Y%m%d-%H%M%S"),
            count
        )
    };

    // Handle links/URLs
    if content_type == "link" || content_type == "url" {
        return handle_url_content(&app_path, &content).await;
    }

    // Several copied files open together, as a Finder or Explorer selection does.
    // Only the first one used to open.
    if content_type == "file" {
        let paths = existing_file_paths(&content);
        if paths.len() > 1 {
            launch_files_with_app(&app_path, &paths).await?;
            return Ok(());
        }
    }

    // Check if content points to existing file(s)
    let mut entry_file = None;
    if is_file_type(&content_type) && !content.starts_with("data:image") {
        if let Some(path) = entry_file_path(&app_handle, &content) {
            let data_dir = app_data_dir(&app_handle);
            entry_file = Some(file_to_open(&content_type, path, data_dir.as_deref()));
        } else if names_missing_file(&content_type, &content) {
            return Err(AppError::Validation(FILE_MISSING.into()));
        }
    }

    // Otherwise write the entry's content to a temp file.
    let (temp_path, use_direct_path) = match entry_file {
        Some(file) => (file.path, file.is_original),
        None => (
            create_temp_file(
                &content,
                &html_content,
                &content_type,
                &filename,
                std::env::temp_dir(),
            )?,
            false,
        ),
    };

    let path_str = temp_path.to_str().unwrap().to_string();
    let file_path_clone = temp_path.clone();

    // Launch the file with appropriate application
    launch_file_with_app(
        &app_path,
        &temp_path,
        &path_str,
        &content_type,
        use_direct_path,
    )
    .await?;

    // Watch temp files and external originals so list previews stay in sync (#117).
    if id != 0 && content_type != "rich_text" {
        register_file_preview_watch(
            app_handle,
            id,
            file_path_clone,
            content_type,
            use_direct_path,
        );
    }

    Ok(())
}

/// Watch an on-disk file and refresh list previews when it changes.
/// Uses a single bounded multiplexed watcher thread (parked when empty) instead
/// of spawning one OS thread per copied file.
pub fn register_file_preview_watch(
    app_handle: tauri::AppHandle,
    id: i64,
    file_path: std::path::PathBuf,
    content_type: String,
    keep_path_on_change: bool,
) {
    if id == 0 {
        return;
    }

    let initial_mtime = std::fs::metadata(&file_path)
        .ok()
        .and_then(|m| m.modified().ok());

    let (lock, cvar) = &*WATCHED_PREVIEW_ENTRIES;
    {
        let mut watched = lock.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(existing) = watched.get_mut(&id) {
            if existing.path == file_path {
                existing.last_activity = Instant::now();
                return;
            }
        }
        while watched.len() >= MAX_WATCHED_PREVIEW_ENTRIES {
            let Some(oldest_id) = watched
                .iter()
                .min_by_key(|(_, info)| info.last_activity)
                .map(|(k, _)| *k)
            else {
                break;
            };
            watched.remove(&oldest_id);
        }
        watched.insert(
            id,
            WatchedEntryInfo {
                app_handle,
                path: file_path,
                content_type,
                keep_path_on_change,
                last_mtime: initial_mtime,
                last_activity: Instant::now(),
            },
        );
        cvar.notify_one();
    }

    if !WATCHER_THREAD_STARTED.swap(true, Ordering::SeqCst) {
        std::thread::spawn(run_file_preview_watcher_loop);
    }
}

fn run_file_preview_watcher_loop() {
    let (lock, cvar) = &*WATCHED_PREVIEW_ENTRIES;
    loop {
        let targets: Vec<(i64, std::path::PathBuf, Option<SystemTime>)> = {
            let mut watched = lock.lock().unwrap_or_else(|e| e.into_inner());
            while watched.is_empty() {
                watched = cvar.wait(watched).unwrap_or_else(|e| e.into_inner());
            }
            // Wait 2s between sweeps while allowing immediate wake on shutdown/update.
            let (guard, _) = cvar
                .wait_timeout(watched, Duration::from_secs(2))
                .unwrap_or_else(|e| e.into_inner());
            watched = guard;
            watched.retain(|_, info| info.last_activity.elapsed().as_secs() < WATCH_IDLE_TIMEOUT_SECS);
            watched
                .iter()
                .map(|(&id, info)| (id, info.path.clone(), info.last_mtime))
                .collect()
        };

        let mut expired: Vec<(i64, std::path::PathBuf)> = Vec::new();
        let mut changed: Vec<(i64, std::path::PathBuf, Option<SystemTime>)> = Vec::new();
        for (id, path, last_mtime) in targets {
            match std::fs::metadata(&path) {
                Ok(meta) => {
                    let current_mtime = meta.modified().ok();
                    if current_mtime != last_mtime {
                        changed.push((id, path, current_mtime));
                    }
                }
                Err(_) => {
                    expired.push((id, path));
                }
            }
        }

        if !expired.is_empty() {
            let mut watched = lock.lock().unwrap_or_else(|e| e.into_inner());
            for (id, path) in expired {
                if watched.get(&id).is_some_and(|info| info.path == path) {
                    watched.remove(&id);
                }
            }
        }

        for (id, path, new_mtime) in changed {
            let action = {
                let mut watched = lock.lock().unwrap_or_else(|e| e.into_inner());
                watched.get_mut(&id).and_then(|info| {
                    if info.path != path {
                        return None;
                    }
                    info.last_mtime = new_mtime;
                    Some((
                        info.app_handle.clone(),
                        info.content_type.clone(),
                        info.keep_path_on_change,
                    ))
                })
            };
            if let Some((app_handle, content_type, keep_path_on_change)) = action {
                if keep_path_on_change {
                    touch_external_file_preview(&app_handle, id);
                } else if let Some((new_content, preview)) =
                    read_changed_file(&path, &content_type)
                {
                    let new_content =
                        store_edited_image(&app_handle, id, &content_type, new_content);
                    update_database_with_changes(&app_handle, id, &new_content, &preview);
                }
            }
        }
    }
}

fn get_app_path_for_content_type(
    state: &State<'_, DbState>,
    content_type: &str,
) -> Result<Option<String>, AppError> {
    let setting_key = format!("app.{}", content_type);
    let mut val = state
        .settings_repo
        .get(&setting_key)
        .map_err(AppError::from)?
        .filter(|s| !s.trim().is_empty());

    // Fallback: If 'code' app is not set, use 'text' app
    if val.is_none() && content_type == "code" {
        val = state
            .settings_repo
            .get("app.text")
            .map_err(AppError::from)?
            .filter(|s| !s.trim().is_empty());
    }
    Ok(val)
}

async fn handle_url_content(app_path: &Option<String>, content: &str) -> Result<(), AppError> {
    if let Some(app) = app_path {
        #[cfg(target_os = "windows")]
        {
            return launch_windows_url_with_app(app, content);
        }

        #[cfg(not(target_os = "windows"))]
        {
            launch_target_with_app(app, content).await?;
        }
    } else {
        launch_with_default_app(content, "url", false)?;
    }
    Ok(())
}

#[cfg(target_os = "windows")]
fn launch_windows_url_with_app(app: &str, content: &str) -> Result<(), AppError> {
    let app_path = std::path::Path::new(app);
    if app_path.exists() {
        let mut command = Command::new(app);
        command.arg(content).creation_flags(0x08000000);
        command
            .spawn()
            .map_err(|e| AppError::Internal(format!("无法打开应用。\n详情：{}", e)))?;
        return Ok(());
    }

    // A macOS application choice can arrive through synced settings. It is not a
    // valid Windows application identifier, so use the system handler instead.
    if app.starts_with("/Applications/") || app.to_ascii_lowercase().contains(".app") {
        return launch_with_default_app(content, "url", false);
    }

    let escaped_app = app.replace('\'', "''");
    let escaped_content = content.replace('\'', "''");
    let script = format!(
        "Start-Process -FilePath 'shell:AppsFolder\\{}' -ArgumentList '{}'",
        escaped_app, escaped_content
    );
    let mut command = Command::new("powershell");
    command
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &script])
        .creation_flags(0x08000000);

    if command.spawn().is_ok() {
        Ok(())
    } else {
        launch_with_default_app(content, "url", false)
    }
}

fn is_file_type(content_type: &str) -> bool {
    matches!(content_type, "file" | "video" | "image")
}

pub(crate) fn existing_file_path_from_content(content: &str) -> Option<std::path::PathBuf> {
    get_existing_file_path(content)
}

/// Error detail the frontend shows as "the file was moved or deleted".
const FILE_MISSING: &str = "file_missing";

/// The file an entry names (its first line), found where the history list
/// finds it, including attachments of a data folder that has since moved.
fn entry_file_path(app_handle: &tauri::AppHandle, content: &str) -> Option<std::path::PathBuf> {
    let first_line = content.lines().next().unwrap_or(content);
    match app_data_dir(app_handle) {
        Some(data_dir) => crate::database::resolve_entry_file_path(first_line, &data_dir),
        None => get_existing_file_path(content),
    }
}

/// No file was found for the entry: a file or video entry, or an image saved
/// as a file path rather than as image data. Such a path must not be decoded
/// as image data ("Invalid symbol 32, offset 33" for the space in
/// "Application Support"), and a file entry opened a text file of its path.
fn names_missing_file(content_type: &str, content: &str) -> bool {
    content_type != "image" || general_purpose::STANDARD.decode(content.trim()).is_err()
}

fn get_existing_file_path(content: &str) -> Option<std::path::PathBuf> {
    let first_line = content.lines().next().unwrap_or(content).trim();
    let path = std::path::Path::new(first_line);
    if path.exists() {
        Some(path.to_path_buf())
    } else {
        None
    }
}

/// Every line of a file entry that names a file still on disk.
fn existing_file_paths(content: &str) -> Vec<std::path::PathBuf> {
    content
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(std::path::PathBuf::from)
        .filter(|path| path.exists())
        .collect()
}

/// Opens each file; one that fails does not stop the rest.
async fn launch_files_with_app(
    app_path: &Option<String>,
    paths: &[std::path::PathBuf],
) -> Result<(), AppError> {
    let mut first_error = None;
    for path in paths {
        let path_str = path.to_string_lossy();
        if let Err(e) = launch_file_with_app(app_path, path, &path_str, "file", true).await {
            first_error.get_or_insert(e);
        }
    }
    first_error.map_or(Ok(()), Err)
}

fn create_temp_file(
    content: &str,
    html_content: &Option<String>,
    content_type: &str,
    filename: &str,
    mut temp_path: std::path::PathBuf,
) -> Result<std::path::PathBuf, AppError> {
    match content_type {
        "image" => {
            let is_gif = content.contains("image/gif");
            let extension = if is_gif { "gif" } else { "png" };
            temp_path.push(format!("{}.{}", filename, extension));

            let b64_data = if content.starts_with("data:image") {
                content.split(',').nth(1).unwrap_or(content)
            } else {
                content
            };
            let bytes = general_purpose::STANDARD
                .decode(b64_data)
                .map_err(|e| e.to_string())?;

            if is_gif {
                // For GIFs, write raw bytes directly to preserve animation
                std::fs::write(&temp_path, &bytes).map_err(AppError::from)?;
            } else {
                // For other images, use image crate to ensure standard peak format
                let img = image::load_from_memory(&bytes).map_err(AppError::from)?;
                img.save(&temp_path).map_err(AppError::from)?;
            }
        }
        "rich_text" => {
            temp_path.push(format!("{}.html", filename));
            let mut file = std::fs::File::create(&temp_path).map_err(AppError::from)?;
            use std::io::Write;
            let final_content = html_content.as_deref().unwrap_or(content);
            file.write_all(final_content.as_bytes())
                .map_err(|e| AppError::IO(e.to_string()))?;
        }
        "url" | "link" => {
            temp_path.push(format!("{}.html", filename));
            let mut file = std::fs::File::create(&temp_path).map_err(AppError::from)?;
            use std::io::Write;
            file.write_all(content.as_bytes())
                .map_err(|e| AppError::IO(e.to_string()))?;
        }
        _ => {
            temp_path.push(format!("{}.txt", filename));
            let mut file = std::fs::File::create(&temp_path).map_err(AppError::from)?;
            use std::io::Write;
            file.write_all(content.as_bytes())
                .map_err(|e| AppError::IO(e.to_string()))?;
        }
    }
    Ok(temp_path)
}

async fn launch_file_with_app(
    app_path: &Option<String>,
    temp_path: &std::path::Path,
    path_str: &str,
    content_type: &str,
    use_direct_path: bool,
) -> Result<(), AppError> {
    if let Some(app) = app_path {
        let target = temp_path.to_string_lossy().to_string();
        launch_target_with_app(app, &target).await?;
    } else {
        launch_with_default_app(path_str, content_type, use_direct_path)?;
    }
    Ok(())
}

async fn launch_target_with_app(app: &str, target: &str) -> Result<(), AppError> {
    #[cfg(target_os = "windows")]
    {
        let app_path = std::path::Path::new(app);
        if app_path.exists() {
            let mut command = Command::new(app);
            command.arg(target).creation_flags(0x08000000);
            command
                .spawn()
                .map_err(|e| AppError::Internal(format!("无法打开应用。\n详情：{}", e)))?;
            return Ok(());
        }

        if app.starts_with("/Applications/") || app.to_ascii_lowercase().contains(".app") {
            return launch_with_default_app(target, "file", true);
        }

        if launch_uwp_with_file(app, target).await.is_ok() {
            return Ok(());
        }

        let escaped_app = app.replace('\'', "''");
        let escaped_target = target.replace('\'', "''");
        let script = format!(
            "Start-Process -FilePath 'shell:AppsFolder\\{}' -ArgumentList '{}'",
            escaped_app, escaped_target
        );
        let mut command = Command::new("powershell");
        command
            .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &script])
            .creation_flags(0x08000000);
        if command.spawn().is_ok() {
            return Ok(());
        }

        return launch_with_default_app(target, "file", true);
    }

    #[cfg(target_os = "macos")]
    {
        let path = std::path::Path::new(app);
        let is_app_bundle = path
            .extension()
            .and_then(|ext| ext.to_str())
            .map(|ext| ext.eq_ignore_ascii_case("app"))
            .unwrap_or(false);

        if is_app_bundle || !path.exists() {
            Command::new("open")
                .args(["-a", app, target])
                .spawn()
                .map_err(|e| AppError::Internal(format!("无法打开应用。\n详情：{}", e)))?;
            return Ok(());
        }

        Command::new(app)
            .arg(target)
            .spawn()
            .map_err(|e| AppError::Internal(format!("无法打开应用。\n详情：{}", e)))?;
        return Ok(());
    }

    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        Command::new(app)
            .arg(target)
            .spawn()
            .map_err(|e| AppError::Internal(format!("无法打开应用。\n详情：{}", e)))?;
        return Ok(());
    }

    #[allow(unreachable_code)]
    Ok(())
}

fn launch_with_default_app(
    path_str: &str,
    _content_type: &str,
    _use_direct_path: bool,
) -> Result<(), AppError> {
    #[cfg(target_os = "windows")]
    {
        use windows::core::{HSTRING, PCWSTR};
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

        let operation = HSTRING::from("open");
        let target = HSTRING::from(path_str);
        let result = unsafe {
            ShellExecuteW(
                None,
                PCWSTR::from_raw(operation.as_ptr()),
                PCWSTR::from_raw(target.as_ptr()),
                None,
                None,
                SW_SHOWNORMAL,
            )
        };
        if result.0 as isize <= 32 {
            return Err(AppError::Internal(format!(
                "Failed to open target (ShellExecute error code: {})",
                result.0 as isize
            )));
        }
    }

    #[cfg(target_os = "macos")]
    Command::new("open")
        .arg(path_str)
        .spawn()
        .map_err(|e| AppError::Internal(format!("Failed to open file: {}", e)))?;

    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    Command::new("xdg-open")
        .arg(path_str)
        .spawn()
        .map_err(|e| AppError::Internal(format!("Failed to open file: {}", e)))?;

    Ok(())
}

fn touch_external_file_preview(app_handle: &tauri::AppHandle, id: i64) {
    let state = app_handle.state::<DbState>();
    let now = chrono::Utc::now().timestamp_millis();
    let mut updated_entry = None;

    if id > 0 {
        if state.repo.touch_entry(id, now).is_err() {
            return;
        }
        if let Ok(Some(entry)) = state.repo.get_entry_by_id(id) {
            updated_entry = Some(entry);
        }
    } else {
        use crate::app_state::SessionHistory;
        if let Some(session) = app_handle.try_state::<SessionHistory>() {
            let mut history = session.0.lock().unwrap();
            if let Some(item) = history.iter_mut().find(|i| i.id == id) {
                item.timestamp = now;
                updated_entry = Some(item.clone());
            }
        }
    }

    if let Some(entry) = updated_entry {
        let _ = app_handle.emit("clipboard-updated", entry);
    }
}

fn read_changed_file(file_path: &std::path::Path, content_type: &str) -> Option<(String, String)> {
    let mut new_content = String::new();
    let success = if content_type == "image" {
        read_image_file(file_path, &mut new_content)
    } else {
        read_text_file(file_path, &mut new_content)
    };

    if success {
        let preview = generate_preview(&new_content);
        Some((new_content, preview))
    } else {
        None
    }
}

fn read_image_file(file_path: &std::path::Path, new_content: &mut String) -> bool {
    if let Ok(mut f) = std::fs::File::open(file_path) {
        let mut buffer = Vec::new();
        if f.read_to_end(&mut buffer).is_ok() {
            // Preserve animated GIFs
            let is_gif_header = buffer.len() >= 6
                && (buffer.starts_with(b"GIF87a") || buffer.starts_with(b"GIF89a"));
            let is_gif_ext = file_path
                .extension()
                .and_then(|s| s.to_str())
                .map(|s| s.eq_ignore_ascii_case("gif"))
                .unwrap_or(false);

            if is_gif_header || is_gif_ext {
                let b64 = general_purpose::STANDARD.encode(&buffer);
                *new_content = format!("data:image/gif;base64,{}", b64);
                return true;
            }

            if let Ok(img) = image::load_from_memory(&buffer) {
                use std::io::Cursor;
                let mut bytes: Vec<u8> = Vec::new();
                if img
                    .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
                    .is_ok()
                {
                    let b64 = general_purpose::STANDARD.encode(&bytes);
                    *new_content = format!("data:image/png;base64,{}", b64);
                    return true;
                }
            }
        }
    }
    false
}

fn read_text_file(file_path: &std::path::Path, new_content: &mut String) -> bool {
    if let Ok(mut f) = std::fs::File::open(file_path) {
        f.read_to_string(new_content).is_ok()
    } else {
        false
    }
}

fn generate_preview(content: &str) -> String {
    if content.starts_with("data:image") {
        "[New Image]".to_string()
    } else if content.chars().count() > 500 {
        let preview_text: String = content.chars().take(497).collect();
        format!("{}...", preview_text.replace('\n', " "))
    } else {
        content.replace('\n', " ")
    }
}

fn update_database_with_changes(
    app_handle: &tauri::AppHandle,
    id: i64,
    new_content: &str,
    preview: &str,
) {
    let state = app_handle.state::<DbState>();
    let mut updated_entry = None;

    if id > 0 {
        if state
            .repo
            .update_entry_content(id, new_content, preview)
            .is_err()
        {
            return;
        }

        if let Ok(Some(entry)) = state.repo.get_entry_by_id(id) {
            updated_entry = Some(entry);
        }
    } else {
        use crate::app_state::SessionHistory;
        if let Some(session) = app_handle.try_state::<SessionHistory>() {
            let mut history = session.0.lock().unwrap();
            if let Some(item) = history.iter_mut().find(|i| i.id == id) {
                item.content = new_content.to_string();
                item.preview = preview.to_string();
                item.html_content = None;
                if item.content_type == "rich_text" {
                    item.content_type = "text".to_string();
                }
                updated_entry = Some(item.clone());
            }
        }
    }

    if let Some(entry) = updated_entry {
        let _ = app_handle.emit("clipboard-updated", entry);
        println!(
            "Clipboard entry updated and clipboard-updated event emitted for id: {}",
            id
        );
        crate::services::cloud_sync::request_cloud_sync(app_handle.clone());
    } else {
        let _ = app_handle.emit("clipboard-changed", id);
        crate::services::cloud_sync::request_cloud_sync(app_handle.clone());
    }
}

pub(crate) fn app_data_dir(app_handle: &tauri::AppHandle) -> Option<std::path::PathBuf> {
    app_handle
        .try_state::<crate::app_state::AppDataDir>()
        .map(|dir| dir.0.lock().unwrap().clone())
}

/// An existing file an entry names, as it opens.
struct FileToOpen {
    path: std::path::PathBuf,
    /// The entry's own file: outside edits refresh its preview and the entry
    /// keeps pointing at it. A copy's saved edits come back as a new image.
    is_original: bool,
}

/// TieZ's own image files (in its data folder: attachments, session images)
/// are named by their content and may be shared by several entries: edit a
/// copy. Editing them in place changed what other entries (and later copies
/// of the original image) show.
fn file_to_open(
    content_type: &str,
    path: std::path::PathBuf,
    data_dir: Option<&std::path::Path>,
) -> FileToOpen {
    if content_type == "image" && data_dir.is_some_and(|dir| path.starts_with(dir)) {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("image.png");
        let copy = std::env::temp_dir().join(format!("TieZ_Clip_edit_{}", name));
        if std::fs::copy(&path, &copy).is_ok() {
            return FileToOpen { path: copy, is_original: false };
        }
    }
    FileToOpen { path, is_original: true }
}

/// An edited image arrives as a data URL; keep it as an attachment file
/// rather than a large data URL in the database.
fn store_edited_image(
    app_handle: &tauri::AppHandle,
    id: i64,
    content_type: &str,
    content: String,
) -> String {
    if content_type != "image" || !content.starts_with("data:") {
        return content;
    }
    let Some(data_dir) = app_data_dir(app_handle) else {
        return content;
    };
    // Database entries (id > 0, e.g. pinned while persistence is off) keep
    // their files in attachments/; only session entries use session/, which
    // is swept once no session entry shows the file.
    let root = if id > 0 { data_dir.clone() } else { data_dir.join("session") };
    crate::database::save_image_to_file(&content, &root).unwrap_or(content)
}

#[cfg(test)]
mod tests {
    use super::{existing_file_paths, file_to_open, names_missing_file};

    #[test]
    fn existing_file_paths_keeps_every_file_still_on_disk() {
        let dir = std::env::temp_dir().join(format!("tiez-open-files-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = dir.join("a.html");
        let b = dir.join("b.html");
        std::fs::write(&a, "a").unwrap();
        std::fs::write(&b, "b").unwrap();
        let missing = dir.join("gone.html");

        let content = format!("{}\n\n  {}  \n{}", a.display(), missing.display(), b.display());
        assert_eq!(existing_file_paths(&content), vec![a, b]);

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_missing_image_file_is_not_read_as_image_data() {
        let path = "/Users/someone/Library/Application Support/com.tiez/attachments/img_1.png";
        assert!(names_missing_file("image", path));
        assert!(names_missing_file("file", path));
        assert!(names_missing_file("video", path));
        // Images saved as bare base64 (a JPEG's starts with a slash) are data.
        assert!(!names_missing_file("image", "/9j/4AAQSkZJRgABAQ=="));
        assert!(!names_missing_file("image", "iVBORw0KGgo="));
    }

    #[test]
    fn a_tiez_image_opens_as_a_copy_of_its_file() {
        // The path has a space, as "Application Support" does on macOS.
        let root = std::env::temp_dir().join(format!("tiez open {}", uuid::Uuid::new_v4()));
        let data_dir = root.join("com.tiez");
        std::fs::create_dir_all(data_dir.join("attachments")).unwrap();
        let saved = data_dir.join("attachments").join("img_open_copy.png");
        std::fs::write(&saved, b"png bytes").unwrap();
        let outside = root.join("photo.png");
        std::fs::write(&outside, b"photo").unwrap();

        let copy = file_to_open("image", saved.clone(), Some(&data_dir));
        assert!(!copy.is_original);
        assert_ne!(copy.path, saved);
        assert_eq!(std::fs::read(&copy.path).unwrap(), b"png bytes");

        let original = file_to_open("image", outside.clone(), Some(&data_dir));
        assert!(original.is_original);
        assert_eq!(original.path, outside);
        let file = file_to_open("file", saved.clone(), Some(&data_dir));
        assert!(file.is_original);
        assert_eq!(file.path, saved);

        std::fs::remove_file(&copy.path).unwrap();
        std::fs::remove_dir_all(&root).unwrap();
    }
}
