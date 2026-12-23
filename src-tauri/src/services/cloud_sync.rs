use crate::app::commands::file_cmd::{image_ext_from_mime, save_emoji_favorite_bytes_to_dir};
use crate::database::DbState;
use crate::domain::models::ClipboardEntry;
use crate::error;
use crate::error::{AppError, AppResult};
use crate::infrastructure::http_error::{body_for_log, summarize_http_error};
use crate::infrastructure::repository::clipboard_repo::ClipboardRepository;
use crate::infrastructure::repository::settings_repo::SettingsRepository;
use crate::services::e2e::Kind as E2eKind;
use base64::Engine;
use regex::Regex;
use rusqlite::OptionalExtension;
use reqwest::{Client, Method, RequestBuilder, Response, StatusCode};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};
use tokio::time::sleep;
use urlencoding::decode;

const DEFAULT_INTERVAL_SECS: u64 = 120;
const MIN_INTERVAL_SECS: u64 = 5;
const MAX_INTERVAL_SECS: u64 = 3600;
const DEFAULT_SNAPSHOT_INTERVAL_MIN: i64 = 720;
const SNAPSHOT_PUSH_MIN_INTERVAL_SECS: i64 = 5 * 60;
const MIN_SNAPSHOT_INTERVAL_MIN: i64 = 5;
const MAX_SNAPSHOT_INTERVAL_MIN: i64 = 1440;
const SYNC_FETCH_PAGE_SIZE: i32 = 1000;
const DEFAULT_WEBDAV_BASE_PATH: &str = "tiez-sync";
const MAX_REMOTE_SNAPSHOTS: usize = 24;
const MAX_INLINE_IMAGE_BYTES: usize = 8 * 1024 * 1024;
/// WebDAV uploads images one at a time as blobs, so they may be bigger.
const MAX_SYNC_IMAGE_BYTES: usize = 20 * 1024 * 1024;
const RICH_IMAGE_FALLBACK_PREFIX: &str = "<!--TIEZ_RICH_IMAGE:";
const RICH_IMAGE_FALLBACK_SUFFIX: &str = "-->";
const WEBDAV_OP_BATCH_SIZE: usize = 400;
const EMOJI_FAVORITES_SETTING_KEY: &str = "app.emoji_favorites";
/// Favorites as of the last emoji sync on this device (see merge_favorites).
const CLOUD_SYNC_EMOJI_BASE_KEY: &str = "cloud_sync_emoji_favorites_base";
const CLOUD_SYNC_WEBDAV_LOCAL_SEQ_KEY: &str = "cloud_sync_webdav_local_seq";
const CLOUD_SYNC_WEBDAV_OP_CURSOR_MAP_KEY: &str = "cloud_sync_webdav_op_cursor_map";
const CLOUD_SYNC_WEBDAV_BLOB_CACHE_KEY: &str = "cloud_sync_webdav_blob_cache";
const CLOUD_SYNC_WEBDAV_LAST_SNAPSHOT_PUSH_AT_KEY: &str = "cloud_sync_webdav_last_snapshot_push_at";
const CLOUD_SYNC_WEBDAV_LAST_HEAD_REBUILD_AT_KEY: &str = "cloud_sync_webdav_last_head_rebuild_at";
const CLOUD_SYNC_WEBDAV_SNAPSHOT_CURSOR_MAP_KEY: &str = "cloud_sync_webdav_snapshot_cursor_map";
const CLOUD_SYNC_WEBDAV_SNAPSHOT_DIGESTS_KEY: &str = "cloud_sync_webdav_snapshot_digests";
const CLOUD_SYNC_SETTINGS_MTIMES_KEY: &str = "cloud_sync_settings_mtimes";
/// Fingerprint of the end-to-end key this device's server files were last
/// written with ("" = unencrypted).
const CLOUD_SYNC_E2E_FINGERPRINT_KEY: &str = "cloud_sync_e2e_fingerprint";
const CLOUD_SYNC_PULLED_CONTENT_PREFS_KEY: &str = "cloud_sync_pulled_content_prefs";
const BLOB_KIND_IMAGE: &str = "image";
const BLOB_KIND_CONTENT: &str = "content";
const BLOB_KIND_HTML: &str = "html";
const BLOB_THRESHOLD_CONTENT: usize = 12 * 1024;
const BLOB_THRESHOLD_HTML: usize = 24 * 1024;
const WEBDAV_REQUEST_TIMEOUT_SECS: u64 = 45;
const WEBDAV_MAX_RETRIES: usize = 3;
const WEBDAV_JSON_READ_RETRIES: usize = 3;
const WEBDAV_RETRY_BASE_DELAY_MS: u64 = 600;
const WEBDAV_HEAD_REBUILD_INTERVAL_SECS: i64 = 5 * 60;
const WEBDAV_HEAD_FILENAME: &str = "head.json";
const WEBDAV_BLOB_CACHE_MAX_ENTRIES: usize = 5000;

static CLOUD_SYNC_TASK_ACTIVE: AtomicBool = AtomicBool::new(false);
static CLOUD_SYNC_REQUESTED: AtomicBool = AtomicBool::new(false);
static CLOUD_SYNC_CANCEL_REQUESTED: AtomicBool = AtomicBool::new(false);
static CLOUD_SYNC_LAST_SYNC_AT: AtomicI64 = AtomicI64::new(0);
static CLOUD_SYNC_BACKOFF_UNTIL: AtomicI64 = AtomicI64::new(0);

// 用于记录在本次运行中，哪些 WebDAV 目录已经确认存在，避免重复发网络请求
static WEBDAV_KNOWN_DIRS: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CloudSyncProvider {
    #[allow(dead_code)]
    Http,
    WebDav,
}

impl CloudSyncProvider {
    fn as_str(&self) -> &'static str {
        match self {
            Self::Http => "http",
            Self::WebDav => "webdav",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CloudSyncStatus {
    pub state: String, // disabled | idle | syncing | error
    pub running: bool,
    pub last_sync_at: Option<i64>,
    pub last_error: Option<String>,
    pub uploaded_items: usize,
    pub received_items: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CloudSyncContentPrefs {
    #[serde(default = "default_cloud_sync_pref_true")]
    text: bool,
    #[serde(default = "default_cloud_sync_pref_true")]
    image: bool,
    #[serde(rename = "file_path", default = "default_cloud_sync_pref_true")]
    file_path: bool,
    #[serde(default = "default_cloud_sync_pref_true")]
    emoji: bool,
}

const fn default_cloud_sync_pref_true() -> bool {
    true
}

impl Default for CloudSyncContentPrefs {
    fn default() -> Self {
        Self {
            text: true,
            image: true,
            file_path: true,
            emoji: true,
        }
    }
}

impl CloudSyncContentPrefs {
    /// A content type that `before` left out is synced now.
    fn widens(&self, before: &CloudSyncContentPrefs) -> bool {
        (self.text && !before.text)
            || (self.image && !before.image)
            || (self.file_path && !before.file_path)
            || (self.emoji && !before.emoji)
    }

    fn includes_content_type(&self, content_type: &str) -> bool {
        if !is_cloud_clipboard_content_type(content_type) {
            return false;
        }
        match content_type {
            "image" => self.image,
            "file" | "video" => self.file_path,
            "emoji_sync" => self.emoji,
            "text" | "code" | "url" | "rich_text" => self.text,
            _ => false,
        }
    }
}

#[derive(Debug, Clone)]
struct CloudSyncConfig {
    enabled: bool,
    auto_sync: bool,
    provider: CloudSyncProvider,
    base_url: String,
    api_key: String,
    device_id: String,
    interval_secs: u64,
    snapshot_interval_secs: i64,
    cursor: i64,
    webdav_url: String,
    webdav_username: String,
    webdav_password: String,
    webdav_base_path: String,
    content_prefs: CloudSyncContentPrefs,
    /// End-to-end keys; with them, sync files are sealed (docs/E2E-ENCRYPTION.md).
    e2e: Option<crate::services::e2e::E2eKeys>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CloudSyncItem {
    pub content_type: String,
    pub content: String,
    #[serde(default)]
    pub content_hash: i64,
    #[serde(default)]
    pub deleted_at: i64,
    #[serde(default)]
    pub html_content: Option<String>,
    #[serde(default)]
    pub content_blob_hash: Option<String>,
    #[serde(default)]
    pub html_blob_hash: Option<String>,
    pub source_app: String,
    pub timestamp: i64,
    #[serde(default)]
    pub created_at: i64,
    #[serde(default)]
    pub last_used_at: i64,
    #[serde(default)]
    pub sort_at: i64,
    pub preview: String,
    #[serde(default)]
    pub is_pinned: bool,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub use_count: i32,
    #[serde(default)]
    pub pinned_order: i64,
    /// When the tags were last edited (0: unknown / older client).
    #[serde(default)]
    pub tags_updated_at: i64,
}

#[derive(Debug, Serialize)]
struct CloudSyncRequest {
    device_id: String,
    cursor: i64,
    entries: Vec<CloudSyncItem>,
}

#[derive(Debug, Deserialize)]
struct CloudSyncResponse {
    #[serde(default)]
    cursor: Option<i64>,
    #[serde(default)]
    entries: Vec<CloudSyncItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct WebDavDeviceSnapshot {
    device_id: String,
    updated_at: i64,
    #[serde(default)]
    latest_op_seq: i64,
    entries: Vec<CloudSyncItem>,
}

#[derive(Debug, Serialize, Deserialize)]
struct WebDavSettingsSnapshot {
    device_id: String,
    updated_at: i64,
    settings: HashMap<String, String>,
    /// When each setting was last changed (any device). Missing in snapshots
    /// from older clients; then `updated_at` stands in for every key.
    #[serde(default)]
    key_updated_at: HashMap<String, i64>,
}

#[derive(Debug, Clone)]
struct WebDavPaths {
    devices_path: String,
    settings_path: String,
    ops_path: String,
    head_path: String,
    blobs_path: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct WebDavOpsBatch {
    device_id: String,
    seq: i64,
    updated_at: i64,
    entries: Vec<CloudSyncItem>,
}

#[derive(Debug, Clone)]
struct WebDavOpRef {
    device_id: String,
    seq: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct WebDavDeviceHead {
    #[serde(default)]
    latest_op_seq: i64,
    #[serde(default)]
    snapshot_updated_at: i64,
    #[serde(default)]
    snapshot_op_seq: i64,
    #[serde(default)]
    settings_updated_at: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct WebDavSyncHead {
    #[serde(default)]
    updated_at: i64,
    #[serde(default)]
    devices: BTreeMap<String, WebDavDeviceHead>,
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

fn status_store() -> &'static Mutex<CloudSyncStatus> {
    static STORE: OnceLock<Mutex<CloudSyncStatus>> = OnceLock::new();
    STORE.get_or_init(|| {
        Mutex::new(CloudSyncStatus {
            state: "disabled".to_string(),
            running: false,
            last_sync_at: None,
            last_error: None,
            uploaded_items: 0,
            received_items: 0,
        })
    })
}

fn sync_run_lock() -> &'static tokio::sync::Mutex<()> {
    static LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
}

fn sync_wake_signal() -> &'static tokio::sync::Notify {
    static SIGNAL: OnceLock<tokio::sync::Notify> = OnceLock::new();
    SIGNAL.get_or_init(tokio::sync::Notify::new)
}

async fn wait_for_sync_trigger(
    requested: &AtomicBool,
    cancelled: &AtomicBool,
    signal: &tokio::sync::Notify,
    interval: Option<Duration>,
) {
    let deadline = interval.map(|delay| tokio::time::Instant::now() + delay);
    loop {
        if requested.load(Ordering::Relaxed) || cancelled.load(Ordering::Relaxed) {
            return;
        }
        tokio::select! {
            _ = signal.notified() => {},
            _ = async {
                match deadline {
                    Some(deadline) => tokio::time::sleep_until(deadline).await,
                    None => std::future::pending::<()>().await,
                }
            } => return,
        }
    }
}

fn disabled_status() -> CloudSyncStatus {
    CloudSyncStatus {
        state: "disabled".to_string(),
        running: false,
        last_sync_at: None,
        last_error: None,
        uploaded_items: 0,
        received_items: 0,
    }
}

fn cloud_sync_cancel_requested() -> bool {
    CLOUD_SYNC_CANCEL_REQUESTED.load(Ordering::Relaxed)
}

fn emit_status(app: Option<&AppHandle>, mut next: CloudSyncStatus) {
    if next.last_sync_at.is_none() {
        let ts = CLOUD_SYNC_LAST_SYNC_AT.load(Ordering::Relaxed);
        if ts > 0 {
            next.last_sync_at = Some(ts);
        }
    }
    if let Ok(mut guard) = status_store().lock() {
        *guard = next.clone();
    }
    if let Some(handle) = app {
        let _ = handle.emit("cloud-sync-status", next);
    }
}

fn parse_interval_secs(raw: Option<String>) -> u64 {
    let parsed = raw
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(DEFAULT_INTERVAL_SECS);
    parsed.clamp(MIN_INTERVAL_SECS, MAX_INTERVAL_SECS)
}

fn parse_snapshot_interval_secs(raw: Option<String>) -> i64 {
    let parsed_min = raw
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(DEFAULT_SNAPSHOT_INTERVAL_MIN)
        .clamp(MIN_SNAPSHOT_INTERVAL_MIN, MAX_SNAPSHOT_INTERVAL_MIN);
    parsed_min.saturating_mul(60)
}

fn normalize_webdav_base_path(raw: &str) -> String {
    let trimmed = raw.trim().trim_matches('/');
    if trimmed.is_empty() {
        DEFAULT_WEBDAV_BASE_PATH.to_string()
    } else {
        trimmed.to_string()
    }
}

fn sha256_hex(data: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(data);
    format!("{:x}", hasher.finalize())
}

fn get_blob_path(base_blobs: &str, kind: &str, hash: &str) -> String {
    let prefix = if hash.len() >= 2 { &hash[0..2] } else { "xx" };
    format!("{}/{}/{}_{}.blob", base_blobs, prefix, kind, hash)
}

fn blob_cache_storage_key(cfg: &CloudSyncConfig, relative_path: &str) -> String {
    format!(
        "{}|{}|{}",
        cfg.webdav_url.trim_end_matches('/'),
        normalize_webdav_base_path(&cfg.webdav_base_path),
        relative_path
    )
}

fn get_config(app: &AppHandle) -> Option<CloudSyncConfig> {
    let db_state = app.try_state::<DbState>()?;
    let enabled = db_state
        .settings_repo
        .get("cloud_sync_enabled")
        .ok()
        .flatten()
        .map(|v| v == "true")
        .unwrap_or(false);
    let auto_sync = db_state
        .settings_repo
        .get("cloud_sync_auto")
        .ok()
        .flatten()
        .map(|v| v != "false")
        .unwrap_or(true);

    // HTTP provider is intentionally disabled for now.
    // TODO: Restore provider switching after a real HTTP sync service is available.
    let provider = CloudSyncProvider::WebDav;

    let base_url = db_state
        .settings_repo
        .get("cloud_sync_server")
        .ok()
        .flatten()
        .unwrap_or_default()
        .trim()
        .to_string();

    let api_key = db_state
        .settings_repo
        .get("cloud_sync_api_key")
        .ok()
        .flatten()
        .unwrap_or_default();

    let cursor = db_state
        .settings_repo
        .get("cloud_sync_cursor")
        .ok()
        .flatten()
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(0);

    let interval_secs = parse_interval_secs(
        db_state
            .settings_repo
            .get("cloud_sync_interval_sec")
            .ok()
            .flatten(),
    );
    let snapshot_interval_secs = parse_snapshot_interval_secs(
        db_state
            .settings_repo
            .get("cloud_sync_snapshot_interval_min")
            .ok()
            .flatten(),
    );

    let stored_device_id = db_state.settings_repo.get("app.anon_id").ok().flatten();
    let device_id = stored_device_id
        .as_deref()
        .and_then(crate::app::system::normalize_anon_id)
        .unwrap_or_else(
            || crate::app::system::build_anon_id(&crate::app::system::get_machine_id()),
        );
    let should_persist_device_id = stored_device_id
        .as_deref()
        .map(|value| value.trim() != device_id)
        .unwrap_or(true);
    let did_migrate_device_id = stored_device_id
        .as_deref()
        .map(|value| value.trim() != device_id)
        .unwrap_or(false);

    if should_persist_device_id {
        let _ = db_state.settings_repo.set("app.anon_id", &device_id);
    }
    if did_migrate_device_id {
        if let Ok(conn) = db_state.conn.lock() {
            let _ = conn.execute("DELETE FROM cloud_sync_local_index", []);
        }
    }

    let webdav_url = db_state
        .settings_repo
        .get("cloud_sync_webdav_url")
        .ok()
        .flatten()
        .unwrap_or_default()
        .trim()
        .to_string();
    let webdav_username = db_state
        .settings_repo
        .get("cloud_sync_webdav_username")
        .ok()
        .flatten()
        .unwrap_or_default();
    let webdav_password = db_state
        .settings_repo
        .get("cloud_sync_webdav_password")
        .ok()
        .flatten()
        .unwrap_or_default();
    let webdav_base_path = normalize_webdav_base_path(
        &db_state
            .settings_repo
            .get("cloud_sync_webdav_base_path")
            .ok()
            .flatten()
            .unwrap_or_else(|| DEFAULT_WEBDAV_BASE_PATH.to_string()),
    );

    let content_prefs = db_state
        .settings_repo
        .get("cloud_sync_content_prefs")
        .ok()
        .flatten()
        .map(|raw| serde_json::from_str::<CloudSyncContentPrefs>(&raw).unwrap_or_default())
        .unwrap_or_default();

    Some(CloudSyncConfig {
        enabled,
        auto_sync,
        provider,
        base_url: base_url.clone(),
        api_key: api_key.clone(),
        device_id,
        interval_secs,
        snapshot_interval_secs,
        cursor,
        webdav_url: if webdav_url.is_empty() {
            base_url.clone()
        } else {
            webdav_url
        },
        webdav_username,
        webdav_password: if webdav_password.trim().is_empty() {
            api_key
        } else {
            webdav_password
        },
        webdav_base_path,
        content_prefs,
        e2e: crate::services::e2e::load_keys(app),
    })
}

fn is_cloud_clipboard_content_type(content_type: &str) -> bool {
    matches!(
        content_type,
        "text" | "code" | "url" | "rich_text" | "image" | "file" | "video" | "emoji_sync"
    )
}

fn is_setting_sync_eligible(key: &str) -> bool {
    if crate::database::is_sensitive_key(key) { return false; }
    // Sync state, transport security, and per-device settings must never be
    // overridden by another peer or an untrusted WebDAV server.
    if key.starts_with("cloud_sync_")
        || key.starts_with("mqtt_")
        || key.starts_with("file_server_")
        || key.starts_with("file_transfer_")
        || key.starts_with("e2e_")
        || key.starts_with("app.privacy_protection")
    {
        return false;
    }
    !matches!(
        key,
        "app.anon_id"
            | "app.emoji_favorites"
            | "app.last_ping_date"
            | "app.ping_id"
            | "app.window_width"
            | "app.window_height"
            | "app.tag_manager_size"
            | "app.last_edge_dock"
            // Startup differs per platform: on by default on Windows, off on macOS.
            | "app.silent_start"
            | "app.silent_start_mac_reset"
            // Shortcuts differ per platform and per device: a Mac's Command+1
            // replaced a Windows PC's Alt+1, which then did nothing (#246).
            | "app.hotkey"
            | "app.sequential_hotkey"
            | "app.plain_paste_hotkey"
            | "app.rich_paste_hotkey"
            | "app.search_hotkey"
            | "app.quick_paste_modifier"
            | "app.use_win_v_shortcut"
            | "app.pre_win_v_hotkey"
            // A path or an app on this computer; it means nothing on another.
            | "app.custom_background"
            | "app.custom_background_opacity"
            | "app.text"
            | "app.rich_text"
            | "app.image"
            | "app.video"
            | "app.code"
            | "app.url"
            | "app.file"
            | "app.app_cleanup_policies"
            // How TieZ behaves on this computer, partly one platform only.
            | "app.paste_method"
            | "app.hide_dock_icon"
            | "app.hide_tray_icon"
            | "app.edge_docking"
            | "app.window_pinned"
            | "app.receive_beta_updates"
            | crate::database::AUTOSTART_PENDING_KEY
    )
}

fn to_data_url_from_path(path: &str) -> Option<String> {
    to_data_url_from_path_limited(path, MAX_INLINE_IMAGE_BYTES)
}

/// `max_bytes`: inline payloads (HTTP sync, rich-text images) stay small;
/// WebDAV images travel one by one as blobs and may be larger.
fn to_data_url_from_path_limited(path: &str, max_bytes: usize) -> Option<String> {
    let file_path = Path::new(path);
    if !file_path.exists() || !file_path.is_file() {
        return None;
    }

    let bytes = std::fs::read(file_path).ok()?;
    if bytes.is_empty() || bytes.len() > max_bytes {
        if bytes.len() > max_bytes {
            error!(
                ">>> [CloudSync] Image not synced: {} MB is over the {} MB limit",
                bytes.len() / (1024 * 1024),
                max_bytes / (1024 * 1024)
            );
        }
        return None;
    }

    // From the bytes, not the extension: older GIFs were saved as .png.
    let mime = crate::database::image_extension_from_magic(&bytes)
        .map(|ext| if ext == "jpg" { "image/jpeg".to_string() } else { format!("image/{ext}") })
        .unwrap_or_else(|| {
            mime_guess::from_path(file_path)
                .first_or_octet_stream()
                .essence_str()
                .to_string()
        });
    let payload = base64::engine::general_purpose::STANDARD.encode(bytes);
    Some(format!("data:{};base64,{}", mime, payload))
}

fn rewrite_rich_fallback_payload_to_data_url(html: &str) -> String {
    let Some(start) = html.rfind(RICH_IMAGE_FALLBACK_PREFIX) else {
        return html.to_string();
    };
    let marker_start = start + RICH_IMAGE_FALLBACK_PREFIX.len();
    let Some(end_rel) = html[marker_start..].find(RICH_IMAGE_FALLBACK_SUFFIX) else {
        return html.to_string();
    };

    let marker_end = marker_start + end_rel;
    let payload = html[marker_start..marker_end].trim();
    if payload.is_empty()
        || payload.starts_with("data:image/")
        || payload.starts_with("http://asset.localhost/")
        || payload.starts_with("https://asset.localhost/")
    {
        return html.to_string();
    }

    let Some(data_url) = to_data_url_from_path(payload) else {
        return html.to_string();
    };

    format!(
        "{}{}{}",
        &html[..marker_start],
        data_url,
        &html[marker_end..]
    )
}

fn rich_html_resource_path_to_data_url(raw: &str) -> Option<String> {
    let value = raw.trim();
    if value.is_empty()
        || value.starts_with("data:")
        || value.starts_with("http://")
        || value.starts_with("https://")
        || value.starts_with("//")
        || value.starts_with("asset:")
        || value.starts_with("tauri:")
        || value.starts_with("blob:")
    {
        return None;
    }

    let path_raw = if value.starts_with("file://") {
        value.trim_start_matches("file://")
    } else {
        value
    };

    let path_without_drive_prefix =
        if path_raw.starts_with('/') && path_raw.chars().nth(2) == Some(':') {
            &path_raw[1..]
        } else {
            path_raw
        };

    let decoded_path = decode(path_without_drive_prefix)
        .map(|p| p.into_owned())
        .unwrap_or_else(|_| path_without_drive_prefix.to_string());
    let clean_path = decoded_path
        .split('?')
        .next()
        .unwrap_or(&decoded_path)
        .split('#')
        .next()
        .unwrap_or(&decoded_path)
        .trim();

    if clean_path.is_empty() {
        return None;
    }

    let is_absolute = clean_path.starts_with('/')
        || (clean_path.len() >= 3
            && clean_path.as_bytes()[1] == b':'
            && (clean_path.as_bytes()[2] == b'\\' || clean_path.as_bytes()[2] == b'/'));
    if !is_absolute {
        return None;
    }

    to_data_url_from_path(clean_path)
}

fn rewrite_rich_html_image_sources_to_data_url(html: &str) -> String {
    static IMG_SRC_RE: OnceLock<Regex> = OnceLock::new();
    let re = IMG_SRC_RE
        .get_or_init(|| Regex::new(r#"(?is)(<img\b[^>]*\bsrc=["'])([^"']+)(["'][^>]*>)"#).unwrap());

    re.replace_all(html, |caps: &regex::Captures| {
        let prefix = &caps[1];
        let src = &caps[2];
        let suffix = &caps[3];

        if let Some(data_url) = rich_html_resource_path_to_data_url(src) {
            format!("{}{}{}", prefix, data_url, suffix)
        } else {
            caps[0].to_string()
        }
    })
    .into_owned()
}

fn rewrite_rich_html_resources_for_sync(html: &str) -> String {
    let with_inline_images = rewrite_rich_html_image_sources_to_data_url(html);
    rewrite_rich_fallback_payload_to_data_url(&with_inline_images)
}

fn encode_emoji_favorites_setting(raw: &str) -> Option<String> {
    let paths: Vec<String> = serde_json::from_str(raw).ok()?;
    let encoded: Vec<String> = paths
        .into_iter()
        .filter_map(|path| to_data_url_from_path(path.trim()))
        .collect();
    serde_json::to_string(&encoded).ok()
}

fn materialize_emoji_favorite_paths(app: &AppHandle, raw: &str) -> AppResult<Vec<String>> {
    let items: Vec<String> = serde_json::from_str(raw)
        .map_err(|e| AppError::Validation(format!("invalid emoji favorites payload: {}", e)))?;
    let data_dir = get_app_data_dir(app)
        .ok_or_else(|| AppError::Internal("App data dir unavailable".to_string()))?;
    let mut saved_paths: Vec<String> = Vec::new();

    for item in items {
        let trimmed = item.trim();
        if trimmed.is_empty() {
            continue;
        }
        if !trimmed.starts_with("data:") {
            let path = Path::new(trimmed);
            if path.is_file() {
                saved_paths.push(trimmed.to_string());
            }
            continue;
        }

        let (mime, bytes) = decode_data_url(trimmed)?;
        if bytes.is_empty() || bytes.len() > MAX_INLINE_IMAGE_BYTES {
            continue;
        }
        let ext = image_ext_from_mime(mime).ok_or_else(|| {
            AppError::Validation(format!("unsupported emoji mime type: {}", mime))
        })?;
        let path = save_emoji_favorite_bytes_to_dir(&data_dir, &bytes, ext)?;
        saved_paths.push(path);
    }

    saved_paths.sort();
    saved_paths.dedup();
    Ok(saved_paths)
}

fn decode_data_url(data_url: &str) -> AppResult<(&str, Vec<u8>)> {
    let Some(header_and_payload) = data_url.strip_prefix("data:") else {
        return Err(AppError::Validation("invalid data url".to_string()));
    };
    let Some((meta, payload)) = header_and_payload.split_once(',') else {
        return Err(AppError::Validation("invalid data url payload".to_string()));
    };
    if !meta.contains(";base64") {
        return Err(AppError::Validation(
            "unsupported data url encoding".to_string(),
        ));
    }
    let mime = meta.split(';').next().unwrap_or("").trim();
    if mime.is_empty() {
        return Err(AppError::Validation("missing mime type".to_string()));
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(payload)
        .map_err(|e| AppError::Validation(format!("invalid base64 payload: {}", e)))?;
    Ok((mime, bytes))
}

fn image_mime_from_bytes(bytes: &[u8]) -> Option<&'static str> {
    match image::guess_format(bytes).ok()? {
        image::ImageFormat::Png => Some("image/png"),
        image::ImageFormat::Jpeg => Some("image/jpeg"),
        image::ImageFormat::Gif => Some("image/gif"),
        image::ImageFormat::WebP => Some("image/webp"),
        image::ImageFormat::Bmp => Some("image/bmp"),
        _ => None,
    }
}

fn image_data_url_from_blob_bytes(bytes: &[u8]) -> Option<String> {
    if let Ok(text) = std::str::from_utf8(bytes) {
        let trimmed = text.trim();
        if trimmed.starts_with("data:image/") {
            return Some(trimmed.to_string());
        }
    }

    let mime = image_mime_from_bytes(bytes)?;
    let payload = base64::engine::general_purpose::STANDARD.encode(bytes);
    Some(format!("data:{};base64,{}", mime, payload))
}

fn decode_emoji_favorites_setting(app: &AppHandle, raw: &str) -> AppResult<String> {
    let saved_paths = materialize_emoji_favorite_paths(app, raw)?;
    serde_json::to_string(&saved_paths)
        .map_err(|e| AppError::Internal(format!("serialize emoji favorites failed: {}", e)))
}

fn normalize_item_for_sync(mut item: CloudSyncItem) -> Option<CloudSyncItem> {
    if item.created_at <= 0 {
        item.created_at = item.timestamp;
    }
    if item.sort_at <= 0 {
        item.sort_at = item.timestamp;
    }
    if item.deleted_at > 0 {
        return Some(item);
    }

    // Images stay file paths until they are uploaded (as blobs, one at a
    // time) or sent inline (HTTP provider, see inline_local_images). Turning
    // every image into base64 here held the whole image history in memory.
    if item.content_type == "image" && !item.content.starts_with("data:image/") {
        let size = std::fs::metadata(&item.content).ok().filter(|m| m.is_file())?.len();
        if size == 0 || size > MAX_SYNC_IMAGE_BYTES as u64 {
            if size > MAX_SYNC_IMAGE_BYTES as u64 {
                error!(
                    ">>> [CloudSync] Image not synced: {} MB is over the {} MB limit",
                    size / (1024 * 1024),
                    MAX_SYNC_IMAGE_BYTES / (1024 * 1024)
                );
            }
            return None;
        }
    }

    if item.content_type == "rich_text" {
        if let Some(html) = item.html_content.as_ref() {
            item.html_content = Some(rewrite_rich_html_resources_for_sync(html));
        }
    }

    Some(item)
}

fn compute_sync_content_hash(content_type: &str, content: &str) -> i64 {
    if matches!(
        content_type,
        "image" | "text" | "code" | "url" | "rich_text" | "file" | "video"
    ) {
        crate::database::calc_sync_content_hash(content_type, content)
    } else {
        0
    }
}

/// An image whose content is still a local file path (not yet inlined).
fn is_local_image_path(item: &CloudSyncItem) -> bool {
    item.content_type == "image" && !item.content.is_empty() && !item.content.starts_with("data:")
}

fn resolved_content_hash(item: &CloudSyncItem) -> i64 {
    // Hashing a path reads the whole file; use the hash taken at export.
    if is_local_image_path(item) && item.content_hash != 0 {
        return item.content_hash;
    }
    if item.deleted_at == 0 && !item.content.is_empty() {
        compute_sync_content_hash(&item.content_type, &item.content)
    } else if item.content_hash != 0 {
        item.content_hash
    } else {
        compute_sync_content_hash(&item.content_type, &item.content)
    }
}

fn sync_key_for_item(item: &CloudSyncItem) -> Option<String> {
    let hash = resolved_content_hash(item);
    if hash == 0 {
        return None;
    }
    Some(format!("{}:{}", item.content_type, hash))
}

fn sync_digest_for_item(item: &CloudSyncItem) -> String {
    let tags_json = serde_json::to_string(&item.tags).unwrap_or_else(|_| "[]".to_string());
    let html_hash = item
        .html_content
        .as_ref()
        .map(|v| crate::database::calc_text_hash(v))
        .unwrap_or(0);
    let preview_hash = crate::database::calc_text_hash(&item.preview);
    let source_hash = crate::database::calc_text_hash(&item.source_app);
    let meta = format!(
        "{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}",
        resolved_content_hash(item),
        item.timestamp,
        item.created_at,
        item.last_used_at,
        item.sort_at,
        item.deleted_at,
        item.is_pinned,
        item.pinned_order,
        item.use_count,
        html_hash,
        preview_hash,
        source_hash,
        crate::database::calc_text_hash(&tags_json)
    );
    crate::database::calc_text_hash(&meta).to_string()
}

/// Upload blob payloads and put their hashes in the items. An item whose blob
/// can't be uploaded (refused by the server as too large, a network error) is
/// left out instead of failing the whole push: one image the server refused
/// used to block every later change from this device. The sync keys of the
/// items left out are returned so they aren't recorded as synced; the next
/// snapshot tries them again.
async fn process_items_blobs_before_push(
    client: &reqwest::Client,
    cfg: &CloudSyncConfig,
    blobs_path: &str,
    blob_cache: &mut HashMap<String, i64>,
    items: &mut Vec<CloudSyncItem>,
) -> HashSet<String> {
    let mut skipped = HashSet::new();
    let mut kept = Vec::with_capacity(items.len());
    for mut item in std::mem::take(items) {
        let sync_key = sync_key_for_item(&item);
        match upload_item_blobs(client, cfg, blobs_path, blob_cache, &mut item).await {
            Ok(()) => kept.push(item),
            Err(err) => {
                error!(">>> [CloudSync] Skipping an item whose blob failed to upload: {}", err);
                skipped.extend(sync_key);
            }
        }
    }
    *items = kept;
    skipped
}

fn without_sync_keys(items: &[CloudSyncItem], skipped: &HashSet<String>) -> Vec<CloudSyncItem> {
    items
        .iter()
        .filter(|item| sync_key_for_item(item).map_or(true, |key| !skipped.contains(&key)))
        .cloned()
        .collect()
}

async fn upload_item_blobs(
    client: &reqwest::Client,
    cfg: &CloudSyncConfig,
    blobs_path: &str,
    blob_cache: &mut HashMap<String, i64>,
    item: &mut CloudSyncItem,
) -> AppResult<()> {
    if item.deleted_at > 0 {
        return Ok(());
    }

    if item.content_type == "image" {
        if !item.content.starts_with("data:image/") {
            item.content = to_data_url_from_path_limited(&item.content, MAX_SYNC_IMAGE_BYTES).ok_or_else(|| {
                AppError::Internal("convert image path to data url failed".to_string())
            })?;
        }
        if !item.content.is_empty() {
            let relative_hash = blob_name_for(cfg, item.content.as_bytes());
            let relative = get_blob_path(blobs_path, BLOB_KIND_IMAGE, &relative_hash);
            let cache_key = blob_cache_storage_key(cfg, &relative);
            if !blob_cache.contains_key(&cache_key) {
                upload_webdav_blob(
                    client,
                    cfg,
                    blobs_path,
                    BLOB_KIND_IMAGE,
                    item.content.as_bytes(),
                )
                .await?;
            }
            blob_cache.insert(cache_key, now_ms());
            let hash = relative_hash;
            item.content_blob_hash = Some(hash);
            item.content = String::new();
        }
    } else {
        let bytes = item.content.as_bytes();
        if bytes.len() > BLOB_THRESHOLD_CONTENT {
            let relative_hash = blob_name_for(cfg, bytes);
            let relative = get_blob_path(blobs_path, BLOB_KIND_CONTENT, &relative_hash);
            let cache_key = blob_cache_storage_key(cfg, &relative);
            if !blob_cache.contains_key(&cache_key) {
                upload_webdav_blob(client, cfg, blobs_path, BLOB_KIND_CONTENT, bytes).await?;
            }
            blob_cache.insert(cache_key, now_ms());
            let hash = relative_hash;
            item.content_blob_hash = Some(hash);
            item.content = String::new();
        }
        if let Some(html) = item.html_content.as_ref() {
            let hbytes = html.as_bytes();
            if hbytes.len() > BLOB_THRESHOLD_HTML {
                let relative_hash = blob_name_for(cfg, hbytes);
                let relative = get_blob_path(blobs_path, BLOB_KIND_HTML, &relative_hash);
                let cache_key = blob_cache_storage_key(cfg, &relative);
                if !blob_cache.contains_key(&cache_key) {
                    upload_webdav_blob(client, cfg, blobs_path, BLOB_KIND_HTML, hbytes).await?;
                }
                blob_cache.insert(cache_key, now_ms());
                let hash = relative_hash;
                item.html_blob_hash = Some(hash);
                item.html_content = None;
            }
        }
    }
    Ok(())
}

/// Download blob payloads into the items. An item whose blob can't be fetched
/// is dropped instead of failing the whole sync (one lost blob used to block
/// every later change); its digest is returned so snapshot pulls retry it.
async fn enrich_item_blobs_after_pull(
    app: &tauri::AppHandle,
    client: &reqwest::Client,
    cfg: &CloudSyncConfig,
    blobs_path: &str,
    items: &mut Vec<CloudSyncItem>,
) -> Vec<String> {
    let mut failed = Vec::new();
    let mut kept = Vec::with_capacity(items.len());
    for mut item in std::mem::take(items) {
        let digest = sync_digest_for_item(&item);
        match hydrate_item_blobs(app, client, cfg, blobs_path, &mut item).await {
            Ok(()) => kept.push(item),
            Err(err) => {
                error!(">>> [CloudSync] Skipping an item whose blob failed to download: {}", err);
                failed.push(digest);
            }
        }
    }
    *items = kept;
    failed
}

async fn hydrate_item_blobs(
    app: &tauri::AppHandle,
    client: &reqwest::Client,
    cfg: &CloudSyncConfig,
    blobs_path: &str,
    item: &mut CloudSyncItem,
) -> AppResult<()> {
    if let Some(hash) = item.content_blob_hash.as_ref() {
        let kind = if item.content_type == "image" {
            BLOB_KIND_IMAGE
        } else {
            BLOB_KIND_CONTENT
        };
        let bytes = download_webdav_blob(client, cfg, blobs_path, kind, hash).await?;
        if item.content_type == "image" {
            let data_url = image_data_url_from_blob_bytes(&bytes).ok_or_else(|| {
                AppError::Validation(format!("unsupported image blob payload: {}", hash))
            })?;
            item.content = get_app_data_dir(app)
                .and_then(|data_dir| crate::database::save_image_to_file(&data_url, &data_dir))
                .unwrap_or(data_url);
        } else {
            item.content = String::from_utf8(bytes).unwrap_or_default();
        }
    }

    if let Some(hash) = item.html_blob_hash.as_ref() {
        let bytes = download_webdav_blob(client, cfg, blobs_path, BLOB_KIND_HTML, hash).await?;
        item.html_content = Some(String::from_utf8(bytes).unwrap_or_default());
    }
    Ok(())
}

fn collapse_items_by_sync_key(items: &[CloudSyncItem]) -> BTreeMap<String, CloudSyncItem> {
    let mut map: BTreeMap<String, CloudSyncItem> = BTreeMap::new();
    for item in items {
        let Some(key) = sync_key_for_item(item) else {
            continue;
        };
        let mut normalized = item.clone();
        normalized.content_hash = resolved_content_hash(item);

        let replace = map
            .get(&key)
            .map(|old| normalized.timestamp >= old.timestamp)
            .unwrap_or(true);
        if replace {
            map.insert(key, normalized);
        }
    }
    map
}

fn load_local_sync_index(app: &AppHandle) -> AppResult<HashMap<String, String>> {
    let db_state = app
        .try_state::<DbState>()
        .ok_or_else(|| AppError::Internal("DB state unavailable".to_string()))?;
    let conn = db_state
        .conn
        .lock()
        .map_err(|e| AppError::Internal(e.to_string()))?;

    let mut stmt = conn
        .prepare("SELECT sync_key, digest FROM cloud_sync_local_index")
        .map_err(|e| AppError::Internal(e.to_string()))?;
    let rows = stmt
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(|e| AppError::Internal(e.to_string()))?;

    let mut index = HashMap::new();
    for row in rows {
        let (k, v) = row.map_err(|e| AppError::Internal(e.to_string()))?;
        index.insert(k, v);
    }
    Ok(index)
}

fn replace_local_sync_index(
    app: &AppHandle,
    collapsed: &BTreeMap<String, CloudSyncItem>,
) -> AppResult<()> {
    let db_state = app
        .try_state::<DbState>()
        .ok_or_else(|| AppError::Internal("DB state unavailable".to_string()))?;
    let mut conn = db_state
        .conn
        .lock()
        .map_err(|e| AppError::Internal(e.to_string()))?;
    let tx = conn
        .transaction()
        .map_err(|e| AppError::Internal(e.to_string()))?;
    tx.execute("DELETE FROM cloud_sync_local_index", [])
        .map_err(|e| AppError::Internal(e.to_string()))?;
    for (sync_key, item) in collapsed {
        let digest = sync_digest_for_item(item);
        tx.execute(
            "INSERT INTO cloud_sync_local_index (sync_key, digest) VALUES (?1, ?2)",
            rusqlite::params![sync_key, digest],
        )
        .map_err(|e| AppError::Internal(e.to_string()))?;
    }
    tx.commit().map_err(|e| AppError::Internal(e.to_string()))?;
    Ok(())
}

fn upsert_local_sync_index(app: &AppHandle, changed_items: &[CloudSyncItem]) -> AppResult<()> {
    if changed_items.is_empty() {
        return Ok(());
    }

    let collapsed = collapse_items_by_sync_key(changed_items);
    let db_state = app
        .try_state::<DbState>()
        .ok_or_else(|| AppError::Internal("DB state unavailable".to_string()))?;
    let conn = db_state
        .conn
        .lock()
        .map_err(|e| AppError::Internal(e.to_string()))?;

    for (sync_key, item) in collapsed {
        let digest = sync_digest_for_item(&item);
        conn.execute(
            "INSERT INTO cloud_sync_local_index (sync_key, digest) VALUES (?1, ?2)
             ON CONFLICT(sync_key) DO UPDATE SET digest = excluded.digest",
            rusqlite::params![sync_key, digest],
        )
        .map_err(|e| AppError::Internal(e.to_string()))?;
    }
    Ok(())
}

fn entries_to_sync_items(
    entries: Vec<ClipboardEntry>,
    prefs: &CloudSyncContentPrefs,
    tag_times: &HashMap<i64, i64>,
) -> Vec<CloudSyncItem> {
    entries
        .into_iter()
        .filter(|e| {
            is_cloud_clipboard_content_type(&e.content_type)
                && prefs.includes_content_type(&e.content_type)
                && !crate::database::has_sensitive_tag(&e.tags)
        })
        .filter_map(|e| {
            let normalized = normalize_item_for_sync(CloudSyncItem {
                content_type: e.content_type,
                content: e.content,
                content_hash: 0,
                deleted_at: 0,
                html_content: e.html_content,
                content_blob_hash: None,
                html_blob_hash: None,
                source_app: e.source_app,
                timestamp: e.timestamp,
                created_at: e.created_at,
                last_used_at: e.last_used_at,
                sort_at: e.sort_at,
                preview: e.preview,
                is_pinned: e.is_pinned,
                tags: e.tags,
                use_count: e.use_count,
                pinned_order: e.pinned_order,
                tags_updated_at: tag_times.get(&e.id).copied().unwrap_or(0),
            })?;
            let mut item = normalized;
            item.content_hash = compute_sync_content_hash(&item.content_type, &item.content);
            Some(item)
        })
        .collect()
}

fn fetch_syncable_entries(
    app: &AppHandle,
    since_timestamp: Option<i64>,
) -> AppResult<Vec<ClipboardEntry>> {
    let db_state = app
        .try_state::<DbState>()
        .ok_or_else(|| AppError::Internal("DB state unavailable".to_string()))?;

    let mut entries: Vec<ClipboardEntry> = Vec::new();
    let mut offset: i32 = 0;

    loop {
        let batch = if let Some(since) = since_timestamp {
            db_state
                .repo
                .get_history_since(since, SYNC_FETCH_PAGE_SIZE, offset, None)
                .map_err(AppError::Internal)?
        } else {
            db_state
                .repo
                .get_history(SYNC_FETCH_PAGE_SIZE, offset, None)
                .map_err(AppError::Internal)?
        };

        if batch.is_empty() {
            break;
        }

        let fetched = batch.len() as i32;
        entries.extend(batch);
        offset = offset.saturating_add(fetched);
        if fetched < SYNC_FETCH_PAGE_SIZE {
            break;
        }
    }

    // Editing tags doesn't move an entry, so it isn't "since" the cursor by
    // sort time; pick those edits up too or they'd wait for a full snapshot.
    if let Some(since) = since_timestamp {
        let known: HashSet<i64> = entries.iter().map(|entry| entry.id).collect();
        for id in load_tag_edit_times(app, Some(since))?.into_keys() {
            if known.contains(&id) {
                continue;
            }
            if let Some(entry) = db_state.repo.get_entry_by_id(id).map_err(AppError::Internal)? {
                entries.push(entry);
            }
        }
    }

    Ok(entries)
}

/// Entries whose content was edited since they last synced (see
/// record_edit_for_sync): an edit keeps the sort time, so the cursor misses it.
fn load_edited_ids(app: &AppHandle) -> AppResult<BTreeSet<i64>> {
    let db_state = app
        .try_state::<DbState>()
        .ok_or_else(|| AppError::Internal("DB state unavailable".to_string()))?;
    let conn = db_state.conn.lock().map_err(|e| AppError::Internal(e.to_string()))?;
    Ok(crate::infrastructure::repository::clipboard_repo::edited_ids_for_sync(&conn))
}

fn add_edited_entries(
    app: &AppHandle,
    ids: &BTreeSet<i64>,
    entries: &mut Vec<ClipboardEntry>,
) -> AppResult<()> {
    let db_state = app
        .try_state::<DbState>()
        .ok_or_else(|| AppError::Internal("DB state unavailable".to_string()))?;
    let known: HashSet<i64> = entries.iter().map(|entry| entry.id).collect();
    for id in ids.iter().filter(|id| !known.contains(id)) {
        if let Some(entry) = db_state.repo.get_entry_by_id(*id).map_err(AppError::Internal)? {
            entries.push(entry);
        }
    }
    Ok(())
}

/// After a round that sent them; edits made during the round stay listed.
fn forget_synced_edits(app: &AppHandle, sent: &BTreeSet<i64>) -> AppResult<()> {
    use crate::infrastructure::repository::clipboard_repo::{edited_ids_for_sync, set_edited_ids_for_sync};
    if sent.is_empty() {
        return Ok(());
    }
    let db_state = app
        .try_state::<DbState>()
        .ok_or_else(|| AppError::Internal("DB state unavailable".to_string()))?;
    let conn = db_state.conn.lock().map_err(|e| AppError::Internal(e.to_string()))?;
    let left: BTreeSet<i64> = edited_ids_for_sync(&conn).difference(sent).copied().collect();
    set_edited_ids_for_sync(&conn, &left).map_err(AppError::Internal)
}

/// Entry id -> when its tags were last edited, for entries edited after `since`.
fn load_tag_edit_times(app: &AppHandle, since: Option<i64>) -> AppResult<HashMap<i64, i64>> {
    let db_state = app
        .try_state::<DbState>()
        .ok_or_else(|| AppError::Internal("DB state unavailable".to_string()))?;
    let conn = db_state.conn.lock().map_err(|e| AppError::Internal(e.to_string()))?;
    let mut stmt = conn
        .prepare("SELECT id, tags_updated_at FROM clipboard_history WHERE tags_updated_at > ?1")
        .map_err(AppError::from)?;
    let rows = stmt
        .query_map([since.unwrap_or(0)], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)))
        .map_err(AppError::from)?;
    rows.collect::<Result<HashMap<_, _>, _>>().map_err(AppError::from)
}

fn collect_local_incremental_items(
    app: &AppHandle,
    local_items: &[CloudSyncItem],
) -> AppResult<(Vec<CloudSyncItem>, BTreeMap<String, CloudSyncItem>)> {
    let collapsed = collapse_items_by_sync_key(local_items);
    let prev_index = load_local_sync_index(app)?;

    let mut deltas = Vec::new();
    for (sync_key, item) in &collapsed {
        let digest = sync_digest_for_item(item);
        let changed = prev_index
            .get(sync_key)
            .map(|old| old != &digest)
            .unwrap_or(true);
        if changed {
            deltas.push(item.clone());
        }
    }

    deltas.sort_by_key(|item| item.timestamp);
    Ok((deltas, collapsed))
}

fn get_setting_i64(app: &AppHandle, key: &str, default: i64) -> i64 {
    app.try_state::<DbState>()
        .and_then(|db| db.settings_repo.get(key).ok().flatten())
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(default)
}

fn set_setting_i64(app: &AppHandle, key: &str, value: i64) -> AppResult<()> {
    let db_state = app.try_state::<DbState>().ok_or_else(|| AppError::Internal("DB state unavailable".into()))?;
    db_state.settings_repo.set(key, &value.to_string()).map_err(AppError::from)
}

fn get_setting_string(app: &AppHandle, key: &str) -> String {
    app.try_state::<DbState>()
        .and_then(|db| db.settings_repo.get(key).ok().flatten())
        .unwrap_or_default()
}

fn set_setting_string(app: &AppHandle, key: &str, value: &str) -> AppResult<()> {
    let db_state = app.try_state::<DbState>().ok_or_else(|| AppError::Internal("DB state unavailable".into()))?;
    db_state.settings_repo.set(key, value).map_err(AppError::from)
}

fn get_local_webdav_op_seq(app: &AppHandle) -> i64 {
    get_setting_i64(app, CLOUD_SYNC_WEBDAV_LOCAL_SEQ_KEY, 0)
}

fn set_local_webdav_op_seq(app: &AppHandle, seq: i64) -> AppResult<()> {
    set_setting_i64(app, CLOUD_SYNC_WEBDAV_LOCAL_SEQ_KEY, seq)
}

fn load_webdav_op_cursor_map(app: &AppHandle) -> HashMap<String, i64> {
    let raw = app
        .try_state::<DbState>()
        .and_then(|db| {
            db.settings_repo
                .get(CLOUD_SYNC_WEBDAV_OP_CURSOR_MAP_KEY)
                .ok()
                .flatten()
        })
        .unwrap_or_default();
    if raw.trim().is_empty() {
        return HashMap::new();
    }
    serde_json::from_str::<HashMap<String, i64>>(&raw).unwrap_or_default()
}

fn save_webdav_op_cursor_map(app: &AppHandle, map: &HashMap<String, i64>) -> AppResult<()> {
    let db_state = app.try_state::<DbState>().ok_or_else(|| AppError::Internal("DB state unavailable".into()))?;
    let payload = serde_json::to_string(map).map_err(|e| AppError::Internal(e.to_string()))?;
    db_state.settings_repo.set(CLOUD_SYNC_WEBDAV_OP_CURSOR_MAP_KEY, &payload).map_err(AppError::from)
}

fn load_webdav_snapshot_cursor_map(app: &AppHandle) -> HashMap<String, i64> {
    let raw = app
        .try_state::<DbState>()
        .and_then(|db| {
            db.settings_repo
                .get(CLOUD_SYNC_WEBDAV_SNAPSHOT_CURSOR_MAP_KEY)
                .ok()
                .flatten()
        })
        .unwrap_or_default();
    if raw.trim().is_empty() {
        return HashMap::new();
    }
    serde_json::from_str::<HashMap<String, i64>>(&raw).unwrap_or_default()
}

/// Per peer device, digests of the entries in the last snapshot applied from it.
fn load_webdav_snapshot_digests(app: &AppHandle) -> HashMap<String, HashSet<String>> {
    app.try_state::<DbState>()
        .and_then(|db| db.settings_repo.get(CLOUD_SYNC_WEBDAV_SNAPSHOT_DIGESTS_KEY).ok().flatten())
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

fn save_webdav_snapshot_digests(app: &AppHandle, map: &HashMap<String, HashSet<String>>) -> AppResult<()> {
    let db_state = app.try_state::<DbState>().ok_or_else(|| AppError::Internal("DB state unavailable".into()))?;
    let payload = serde_json::to_string(map).map_err(|e| AppError::Internal(e.to_string()))?;
    db_state.settings_repo.set(CLOUD_SYNC_WEBDAV_SNAPSHOT_DIGESTS_KEY, &payload).map_err(AppError::from)
}

fn save_webdav_snapshot_cursor_map(app: &AppHandle, map: &HashMap<String, i64>) -> AppResult<()> {
    let db_state = app.try_state::<DbState>().ok_or_else(|| AppError::Internal("DB state unavailable".into()))?;
    let payload = serde_json::to_string(map).map_err(|e| AppError::Internal(e.to_string()))?;
    db_state.settings_repo.set(CLOUD_SYNC_WEBDAV_SNAPSHOT_CURSOR_MAP_KEY, &payload).map_err(AppError::from)
}

/// Snapshots are pulled again from scratch once a 「同步内容」 type is turned
/// on: what it left out was never applied, and unchanged snapshots aren't
/// read again otherwise.
fn repull_snapshots_if_prefs_widened(app: &AppHandle, prefs: &CloudSyncContentPrefs) -> AppResult<()> {
    let current = serde_json::to_string(prefs).map_err(|e| AppError::Internal(e.to_string()))?;
    let stored = get_setting_string(app, CLOUD_SYNC_PULLED_CONTENT_PREFS_KEY);
    if stored == current {
        return Ok(());
    }
    if let Ok(before) = serde_json::from_str::<CloudSyncContentPrefs>(&stored) {
        if prefs.widens(&before) {
            save_webdav_snapshot_cursor_map(app, &HashMap::new())?;
            save_webdav_snapshot_digests(app, &HashMap::new())?;
        }
    }
    set_setting_string(app, CLOUD_SYNC_PULLED_CONTENT_PREFS_KEY, &current)
}

fn merge_webdav_sync_heads(base: &mut WebDavSyncHead, incoming: WebDavSyncHead) {
    for (device_id, incoming_device) in incoming.devices {
        let entry = base.devices.entry(device_id).or_default();
        entry.latest_op_seq = entry.latest_op_seq.max(incoming_device.latest_op_seq);
        entry.snapshot_updated_at = entry
            .snapshot_updated_at
            .max(incoming_device.snapshot_updated_at);
        entry.snapshot_op_seq = entry.snapshot_op_seq.max(incoming_device.snapshot_op_seq);
        entry.settings_updated_at = entry
            .settings_updated_at
            .max(incoming_device.settings_updated_at);
    }
    base.updated_at = base.updated_at.max(incoming.updated_at);
}

fn webdav_sync_head_covers(actual: &WebDavSyncHead, expected: &WebDavSyncHead) -> bool {
    expected.devices.iter().all(|(device_id, expected_device)| {
        actual.devices.get(device_id).is_some_and(|actual_device| {
            actual_device.latest_op_seq >= expected_device.latest_op_seq
                && actual_device.snapshot_updated_at >= expected_device.snapshot_updated_at
                && actual_device.snapshot_op_seq >= expected_device.snapshot_op_seq
                && actual_device.settings_updated_at >= expected_device.settings_updated_at
        })
    })
}

fn load_webdav_blob_cache(app: &AppHandle) -> HashMap<String, i64> {
    let raw = app
        .try_state::<DbState>()
        .and_then(|db| {
            db.settings_repo
                .get(CLOUD_SYNC_WEBDAV_BLOB_CACHE_KEY)
                .ok()
                .flatten()
        })
        .unwrap_or_default();
    if raw.trim().is_empty() {
        return HashMap::new();
    }
    serde_json::from_str::<HashMap<String, i64>>(&raw).unwrap_or_default()
}

fn save_webdav_blob_cache(app: &AppHandle, cache: &HashMap<String, i64>) {
    if let Some(db_state) = app.try_state::<DbState>() {
        let mut entries: Vec<(String, i64)> = cache.iter().map(|(k, v)| (k.clone(), *v)).collect();
        entries.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        entries.truncate(WEBDAV_BLOB_CACHE_MAX_ENTRIES);
        let payload = serde_json::to_string(&entries.into_iter().collect::<HashMap<_, _>>())
            .unwrap_or_else(|_| "{}".to_string());
        let _ = db_state
            .settings_repo
            .set(CLOUD_SYNC_WEBDAV_BLOB_CACHE_KEY, &payload);
    }
}

fn get_app_data_dir(app: &AppHandle) -> Option<std::path::PathBuf> {
    let state = app.try_state::<crate::app_state::AppDataDir>()?;
    let guard = state.0.lock().ok()?;
    Some(guard.clone())
}

fn collect_local_syncable_items(
    app: &AppHandle,
    prefs: &CloudSyncContentPrefs,
) -> AppResult<Vec<CloudSyncItem>> {
    let entries = fetch_syncable_entries(app, None)?;
    let mut items = entries_to_sync_items(entries, prefs, &load_tag_edit_times(app, None)?);
    let mut tombstones = collect_local_tombstones(app, prefs, None)?;
    items.append(&mut tombstones);
    items.sort_by_key(|e| e.timestamp);
    Ok(items)
}

fn collect_local_changes(
    app: &AppHandle,
    cursor: i64,
    prefs: &CloudSyncContentPrefs,
) -> AppResult<Vec<CloudSyncItem>> {
    let entries = fetch_syncable_entries(app, Some(cursor))?;
    let mut items = entries_to_sync_items(entries, prefs, &load_tag_edit_times(app, None)?);
    let mut tombstones = collect_local_tombstones(app, prefs, Some(cursor))?;
    items.append(&mut tombstones);
    items.sort_by_key(|e| e.timestamp);
    Ok(items)
}

fn map_tombstone_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<CloudSyncItem> {
    Ok(CloudSyncItem {
        content_type: row.get(0)?,
        content: String::new(),
        content_hash: row.get(1)?,
        deleted_at: row.get(2)?,
        html_content: None,
        content_blob_hash: None,
        html_blob_hash: None,
        source_app: "sync".to_string(),
        timestamp: row.get(2)?,
        created_at: row.get(2)?,
        last_used_at: 0,
        sort_at: row.get(2)?,
        preview: String::new(),
        is_pinned: false,
        tags: Vec::new(),
        use_count: 0,
        pinned_order: 0,
        tags_updated_at: 0,
    })
}

fn collect_local_tombstones(
    app: &AppHandle,
    prefs: &CloudSyncContentPrefs,
    since_deleted_at: Option<i64>,
) -> AppResult<Vec<CloudSyncItem>> {
    let db_state = app
        .try_state::<DbState>()
        .ok_or_else(|| AppError::Internal("DB state unavailable".to_string()))?;
    let conn = db_state
        .conn
        .lock()
        .map_err(|e| AppError::Internal(e.to_string()))?;

    let mut items = Vec::new();
    if let Some(since) = since_deleted_at {
        let mut stmt = conn
            .prepare(
                "SELECT content_type, content_hash, deleted_at
                 FROM cloud_sync_tombstones
                 WHERE deleted_at > ?
                 ORDER BY deleted_at ASC",
            )
            .map_err(|e| AppError::Internal(e.to_string()))?;
        let rows = stmt
            .query_map([since], map_tombstone_row)
            .map_err(|e| AppError::Internal(e.to_string()))?;
        for row in rows {
            items.push(row.map_err(|e| AppError::Internal(e.to_string()))?);
        }
    } else {
        let mut stmt = conn
            .prepare(
                "SELECT content_type, content_hash, deleted_at
                 FROM cloud_sync_tombstones
                 ORDER BY deleted_at ASC",
            )
            .map_err(|e| AppError::Internal(e.to_string()))?;
        let rows = stmt
            .query_map([], map_tombstone_row)
            .map_err(|e| AppError::Internal(e.to_string()))?;
        for row in rows {
            items.push(row.map_err(|e| AppError::Internal(e.to_string()))?);
        }
    }
    items.retain(|item| {
        is_cloud_clipboard_content_type(&item.content_type)
            && prefs.includes_content_type(&item.content_type)
    });
    Ok(items)
}

// Local storage envelopes are not a portable wire format. Legacy `plain:` is
// inherently ambiguous; reserve it until a versioned wire format can escape literals.
fn validate_sync_plaintext(value: &str) -> AppResult<()> {
    if crate::infrastructure::encryption::is_encrypted_value(value) {
        return Err(AppError::Internal("Sync contains a local encryption envelope; repair the remote batch before retrying".into()));
    }
    Ok(())
}

fn validate_sync_items(items: &[CloudSyncItem]) -> AppResult<()> {
    for item in items {
        if crate::database::has_sensitive_tag(&item.tags) { continue; }
        for value in [&item.content, &item.preview, &item.source_app] {
            validate_sync_plaintext(value)?;
        }
        if let Some(html) = &item.html_content {
            validate_sync_plaintext(html)?;
        }
        for tag in &item.tags {
            validate_sync_plaintext(tag)?;
        }
    }
    Ok(())
}

/// The items that pass validate_sync_items. One bad item (a leaked local
/// envelope, or text that merely starts with `plain:`) used to fail the whole
/// batch, and so every sync after it, until the folder was changed.
fn drop_invalid_sync_items(items: &[CloudSyncItem]) -> Vec<CloudSyncItem> {
    items
        .iter()
        .filter(|item| {
            let valid = validate_sync_items(std::slice::from_ref(*item)).is_ok();
            if !valid {
                error!(">>> [CloudSync] Skipping an item that holds a local encryption envelope");
            }
            valid
        })
        .cloned()
        .collect()
}

fn with_sync_savepoint<T>(conn: &rusqlite::Connection, apply: impl FnOnce() -> AppResult<T>) -> AppResult<T> {
    conn.execute_batch("SAVEPOINT cloud_sync_write").map_err(AppError::from)?;
    match apply().and_then(|value| {
        conn.execute_batch("RELEASE cloud_sync_write").map_err(AppError::from)?;
        Ok(value)
    }) {
        Ok(value) => Ok(value),
        Err(error) => {
            conn.execute_batch("ROLLBACK TO cloud_sync_write; RELEASE cloud_sync_write")
                .map_err(|rollback| AppError::Internal(format!("{error}; sync rollback failed: {rollback}")))?;
            Err(error)
        }
    }
}

fn update_existing_entry_from_sync(
    conn: &rusqlite::Connection,
    id: i64,
    item: &CloudSyncItem,
    effective_timestamp: i64,
) -> AppResult<bool> {
    validate_sync_items(std::slice::from_ref(item))?;
    with_sync_savepoint(conn, || update_existing_entry_from_sync_inner(conn, id, item, effective_timestamp))
}

fn update_existing_entry_from_sync_inner(
    conn: &rusqlite::Connection,
    id: i64,
    item: &CloudSyncItem,
    effective_timestamp: i64,
) -> AppResult<bool> {
    use crate::infrastructure::encryption::{decrypt_stored_value, encrypt_for_storage};
    let (stored_content, stored_html): (String, Option<String>) = conn.query_row(
        "SELECT content, html_content FROM clipboard_history WHERE id = ?",
        [id], |row| Ok((row.get(0)?, row.get(1)?)),
    ).map_err(AppError::from)?;
    let content = decrypt_stored_value(&stored_content).map_err(AppError::Internal)?;
    let local_html = stored_html.as_deref().map(decrypt_stored_value).transpose().map_err(AppError::Internal)?;
    let html = item.html_content.clone().or_else(|| local_html.clone());
    let (local_timestamp, local_is_pinned, local_pinned_order, local_preview, local_source_app, local_use_count, local_tags_json, local_source_app_path, local_is_external, local_created_at, local_last_used_at): (i64, bool, i64, String, String, i32, String, Option<String>, bool, i64, i64) = conn
        .query_row(
            "SELECT sort_at, is_pinned, pinned_order, preview, source_app, use_count, tags, source_app_path, is_external, created_at, last_used_at FROM clipboard_history WHERE id = ?",
            rusqlite::params![id],
            |row| Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
                row.get(6)?,
                row.get(7).unwrap_or(None),
                row.get(8).unwrap_or(false),
                row.get(9).unwrap_or(0),
                row.get(10).unwrap_or(0),
            )),
        )
        .map_err(|e| AppError::Internal(e.to_string()))?;

    let mut changed = html != local_html;
    let mut timestamp = local_timestamp;
    let mut is_pinned = local_is_pinned;
    let mut pinned_order = local_pinned_order;
    let mut preview = decrypt_stored_value(&local_preview).map_err(AppError::Internal)?;
    let mut source_app = local_source_app;
    let mut use_count = local_use_count;
    let mut tags_json = local_tags_json.clone();
    let mut source_app_path = local_source_app_path;
    let mut created_at = local_created_at;
    let mut last_used_at = local_last_used_at;

    if effective_timestamp > local_timestamp {
        timestamp = effective_timestamp;
        changed = true;
    }
    // Pinning and reordering bump sort_at, so the remote pin state is only
    // taken when it is at least as recent as ours. An older copy (a stale
    // snapshot, or this device's own pre-pull delta coming back) used to unpin
    // or reorder an item that was just changed here.
    let remote_state_is_current = effective_timestamp >= local_timestamp;
    if remote_state_is_current && item.is_pinned != local_is_pinned {
        is_pinned = item.is_pinned;
        changed = true;
    }
    if remote_state_is_current && item.pinned_order != local_pinned_order {
        pinned_order = item.pinned_order;
        changed = true;
    }
    if !item.preview.is_empty() && item.preview != preview {
        preview = item.preview.clone();
        changed = true;
    }
    if item.source_app != "sync" && item.source_app != source_app && !item.source_app.is_empty() {
        source_app = item.source_app.clone();
        source_app_path = None;
        changed = true;
    }
    if item.use_count > local_use_count {
        use_count = item.use_count;
        changed = true;
    }
    if item.created_at > 0 && (local_created_at <= 0 || item.created_at < local_created_at) {
        created_at = item.created_at;
        changed = true;
    }
    if item.last_used_at > local_last_used_at {
        last_used_at = item.last_used_at;
        changed = true;
    }
    // Tags: the more recent edit wins. Older clients send no edit time; their
    // copy's sort time stands in, which a local edit made later beats.
    let local_tags_updated_at: i64 = conn
        .query_row(
            "SELECT tags_updated_at FROM clipboard_history WHERE id = ?",
            [id],
            |row| row.get(0),
        )
        .unwrap_or(0);
    let mut tags_updated_at = local_tags_updated_at;
    let remote_tags_at = if item.tags_updated_at > 0 { item.tags_updated_at } else { effective_timestamp };
    let remote_tags_json = serde_json::to_string(&item.tags).unwrap_or_else(|_| "[]".to_string());
    if remote_tags_json != tags_json && remote_tags_at > local_tags_updated_at {
        tags_json = remote_tags_json;
        tags_updated_at = remote_tags_at;
        changed = true;
    }
    let remote_is_external =
        item.content_type == "image" || item.content_type == "file" || item.content_type == "video";
    if remote_is_external != local_is_external {
        changed = true;
    }

    if changed {
        // Encrypt by the tags the row ends up with: they may be the local ones.
        let final_tags: Vec<String> = serde_json::from_str(&tags_json).unwrap_or_default();
        let protect = |value: &str| -> AppResult<String> {
            if crate::database::has_sensitive_tag(&final_tags) {
                encrypt_for_storage(value).map_err(AppError::Internal)
            } else {
                Ok(value.to_string())
            }
        };
        let content = protect(&content)?;
        let preview = protect(&preview)?;
        let html = html.as_deref().map(protect).transpose()?;
        conn.execute(
            "UPDATE clipboard_history SET 
                timestamp = ?,
                sort_at = ?,
                created_at = ?,
                last_used_at = ?,
                is_pinned = ?, 
                pinned_order = ?, 
                preview = ?, 
                source_app = ?, 
                use_count = ?, 
                tags = ?,
                tags_updated_at = ?,
                source_app_path = ?,
                is_external = ?,
                content = ?,
                html_content = ?
             WHERE id = ?",
            rusqlite::params![
                timestamp,
                timestamp,
                created_at,
                last_used_at,
                is_pinned,
                pinned_order,
                preview,
                source_app,
                use_count,
                tags_json,
                tags_updated_at,
                source_app_path,
                if remote_is_external { 1 } else { 0 },
                content,
                html,
                id
            ],
        )
        .map_err(|e| AppError::Internal(e.to_string()))?;

        if tags_json != local_tags_json {
            conn.execute(
                "DELETE FROM entry_tags WHERE entry_id = ?",
                rusqlite::params![id],
            )
            .map_err(|e| AppError::Internal(e.to_string()))?;
            for tag in &item.tags {
                conn.execute(
                    "INSERT OR IGNORE INTO entry_tags (entry_id, tag) VALUES (?, ?)",
                    rusqlite::params![id, tag],
                ).map_err(AppError::from)?;
            }
        }
    }

    Ok(changed)
}

fn apply_remote_changes(
    app: &AppHandle,
    remote_items: &[CloudSyncItem],
    prefs: &CloudSyncContentPrefs,
) -> AppResult<usize> {
    let remote_items = &drop_invalid_sync_items(remote_items);
    if remote_items.is_empty() {
        return Ok(0);
    }

    let db_state = app
        .try_state::<DbState>()
        .ok_or_else(|| AppError::Internal("DB state unavailable".to_string()))?;
    let mut applied = 0usize;
    let app_data_dir = get_app_data_dir(app);
    // Row id -> cross-platform content hash (None: sensitive or gone).
    let mut canonical_hashes: HashMap<i64, Option<i64>> = HashMap::new();
    for item in remote_items {
        if crate::database::has_sensitive_tag(&item.tags) { continue; }
        if item.content_type == "emoji_sync" {
            if !prefs.emoji {
                continue;
            }
            merge_remote_emojis(app, &item.content)?;
            applied += 1;
            continue;
        }

        if !is_cloud_clipboard_content_type(&item.content_type) {
            continue;
        }
        if !prefs.includes_content_type(&item.content_type) {
            continue;
        }

        let conn = db_state
            .conn
            .lock()
            .map_err(|e| AppError::Internal(e.to_string()))?;
        applied += with_sync_savepoint(&conn, || {
        let mut applied = 0;
        let effective_timestamp = if item.sort_at > 0 {
            item.sort_at
        } else if item.timestamp > 0 {
            item.timestamp
        } else {
            now_ms()
        };

        let remote_hash = if item.content_hash != 0 {
            item.content_hash
        } else {
            compute_sync_content_hash(&item.content_type, &item.content)
        };

        if item.deleted_at > 0 {
            if remote_hash == 0 {
                return Ok(0);
            }
            let tombstone_ts = item.deleted_at.max(effective_timestamp);
            conn.execute(
                "INSERT INTO cloud_sync_tombstones (content_type, content_hash, deleted_at)
                 VALUES (?1, ?2, ?3)
                 ON CONFLICT(content_type, content_hash)
                 DO UPDATE SET deleted_at = MAX(cloud_sync_tombstones.deleted_at, excluded.deleted_at)",
                rusqlite::params![item.content_type, remote_hash, tombstone_ts],
            ).map_err(AppError::from)?;

            let candidates = {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, content_hash, COALESCE(NULLIF(sort_at, 0), timestamp), tags FROM clipboard_history
                         WHERE content_type = ?1",
                    )
                    .map_err(|e| AppError::Internal(e.to_string()))?;
                let rows = stmt
                    .query_map(rusqlite::params![item.content_type], |row| {
                        Ok((
                            row.get::<_, i64>(0)?,
                            row.get::<_, i64>(1)?,
                            row.get::<_, i64>(2)?,
                            row.get::<_, String>(3)?,
                        ))
                    })
                    .map_err(|e| AppError::Internal(e.to_string()))?;
                rows.collect::<Result<Vec<_>, _>>().map_err(AppError::from)?
            };
            for (id, stored_hash, local_timestamp, tags) in candidates {
                // Copied (again) after the deletion: the newer local copy wins,
                // just as a newer remote copy beats an older tombstone below.
                if local_timestamp > tombstone_ts {
                    continue;
                }
                let tags: Vec<String> = serde_json::from_str(&tags).map_err(|e| AppError::Internal(e.to_string()))?;
                if crate::database::has_sensitive_tag(&tags) { continue; }
                // Accept the legacy desktop fingerprint while all clients migrate
                // to the stable cross-platform hash. The canonical hash needs the
                // decrypted content, so it is computed once per row per sync
                // instead of once per row per tombstone.
                let matches = stored_hash == remote_hash || {
                    let canonical = match canonical_hashes.get(&id) {
                        Some(hash) => *hash,
                        None => {
                            let hash = db_state
                                .repo
                                .get_entry_by_id_with_conn(&conn, id)
                                .map_err(AppError::Internal)?
                                .filter(|entry| !crate::database::has_sensitive_tag(&entry.tags))
                                .map(|entry| compute_sync_content_hash(&entry.content_type, &entry.content));
                            canonical_hashes.insert(id, hash);
                            hash
                        }
                    };
                    canonical == Some(remote_hash)
                };
                if !matches {
                    continue;
                }
                db_state
                    .repo
                    .delete_with_conn(&conn, id, app_data_dir.as_deref())
                    .map_err(AppError::Internal)?;
                applied += 1;
            }
            return Ok(applied);
        }

        if item.content.trim().is_empty() {
            return Ok(0);
        }

        if remote_hash != 0 {
            let tombstone_deleted_at = conn
                .query_row(
                    "SELECT deleted_at FROM cloud_sync_tombstones WHERE content_type = ?1 AND content_hash = ?2 LIMIT 1",
                    rusqlite::params![item.content_type, remote_hash],
                    |row| row.get::<_, i64>(0),
                )
                .optional().map_err(AppError::from)?.unwrap_or(0);
            if tombstone_deleted_at >= effective_timestamp.max(item.deleted_at) {
                return Ok(0);
            }
        }

        let existing = db_state
            .repo
            .find_by_content_with_conn(&conn, &item.content, Some(&item.content_type))
            .map_err(AppError::Internal)?;

        if let Some(id) = existing {
            if db_state.repo.get_entry_by_id_with_conn(&conn, id).map_err(AppError::Internal)?
                .is_some_and(|entry| crate::database::has_sensitive_tag(&entry.tags)) {
                return Ok(0usize);
            }
            if update_existing_entry_from_sync(&conn, id, item, effective_timestamp)? {
                applied += 1;
            }
            if remote_hash != 0 {
                conn.execute(
                    "DELETE FROM cloud_sync_tombstones
                     WHERE content_type = ?1 AND content_hash = ?2 AND deleted_at <= ?3",
                    rusqlite::params![item.content_type, remote_hash, effective_timestamp],
                ).map_err(AppError::from)?;
            }
            return Ok(applied);
        }

        let preview = if item.preview.trim().is_empty() {
            if item.content_type == "image" {
                "[Image Content]".to_string()
            } else {
                item.content.chars().take(200).collect::<String>()
            }
        } else {
            item.preview.clone()
        };

        let entry = ClipboardEntry {
            id: 0,
            content_type: item.content_type.clone(),
            content: item.content.clone(),
            html_content: item.html_content.clone(),
            source_app: item.source_app.clone(),
            source_app_path: None,
            timestamp: effective_timestamp,
            created_at: if item.created_at > 0 {
                item.created_at
            } else {
                effective_timestamp
            },
            last_used_at: item.last_used_at,
            sort_at: effective_timestamp,
            preview,
            is_pinned: item.is_pinned,
            tags: item.tags.clone(),
            note: String::new(),
            use_count: item.use_count,
            is_external: item.content_type == "image"
                || item.content_type == "file"
                || item.content_type == "video",
            pinned_order: item.pinned_order,
            file_preview_exists: true,
        };

        let saved_id = db_state
            .repo
            .save_with_conn(&conn, &entry, app_data_dir.as_deref(), None)
            .map_err(AppError::Internal)?;
        if item.tags_updated_at > 0 {
            conn.execute(
                "UPDATE clipboard_history SET tags_updated_at = ?1 WHERE id = ?2",
                rusqlite::params![item.tags_updated_at, saved_id],
            )
            .map_err(AppError::from)?;
        }
        if remote_hash != 0 {
            conn.execute(
                "DELETE FROM cloud_sync_tombstones
                 WHERE content_type = ?1 AND content_hash = ?2 AND deleted_at <= ?3",
                rusqlite::params![item.content_type, remote_hash, effective_timestamp],
            ).map_err(AppError::from)?;
        }
        applied += 1;
        Ok(applied)
        })?;
    }

    Ok(applied)
}

fn cloud_sync_target_ready(cfg: &CloudSyncConfig) -> bool {
    match cfg.provider {
        CloudSyncProvider::Http => !cfg.base_url.trim().is_empty(),
        CloudSyncProvider::WebDav => !cfg.webdav_url.trim().is_empty(),
    }
}

fn cloud_sync_target_not_ready_message(cfg: &CloudSyncConfig) -> String {
    match cfg.provider {
        CloudSyncProvider::Http => "cloud_sync_server is empty".to_string(),
        CloudSyncProvider::WebDav => "cloud_sync_webdav_url is empty".to_string(),
    }
}

fn shared_http_client() -> &'static std::sync::RwLock<Option<Client>> {
    static CLIENT: OnceLock<std::sync::RwLock<Option<Client>>> = OnceLock::new();
    CLIENT.get_or_init(|| std::sync::RwLock::new(None))
}

pub fn reset_http_client_pool() {
    if let Ok(mut guard) = shared_http_client().write() {
        *guard = None;
    }
}

fn build_http_client() -> AppResult<Client> {
    if let Ok(guard) = shared_http_client().read() {
        if let Some(existing) = guard.as_ref() {
            return Ok(existing.clone());
        }
    }
    let client = Client::builder()
        .timeout(Duration::from_secs(WEBDAV_REQUEST_TIMEOUT_SECS))
        .pool_idle_timeout(Duration::from_secs(90))
        .tcp_keepalive(Duration::from_secs(30))
        .build()
        .map_err(|e| AppError::Network(e.to_string()))?;
    if let Ok(mut guard) = shared_http_client().write() {
        *guard = Some(client.clone());
    }
    Ok(client)
}

fn webdav_retry_delay(attempt: usize) -> Duration {
    let factor = 1u64 << attempt.min(4);
    Duration::from_millis(WEBDAV_RETRY_BASE_DELAY_MS.saturating_mul(factor))
}

fn is_retryable_webdav_status(status: StatusCode) -> bool {
    matches!(
        status,
        StatusCode::REQUEST_TIMEOUT
            | StatusCode::INTERNAL_SERVER_ERROR
            | StatusCode::BAD_GATEWAY
            | StatusCode::GATEWAY_TIMEOUT
    )
}

/// Run blocking DB / file work (decrypting rows, reading images of up to
/// 8 MB) from the async sync task without stalling the runtime worker, and
/// every other task queued on it, while it runs.
fn blocking<T>(work: impl FnOnce() -> T) -> T {
    tokio::task::block_in_place(work)
}

/// Failed auto-syncs in a row (wrong password, server down, offline).
static CLOUD_SYNC_CONSECUTIVE_FAILURES: AtomicU32 = AtomicU32::new(0);

/// Only 429/503 used to slow down; any other failure retried every interval
/// (5 s at minimum), each with its own retries. Back off 30 s, 1 min, 2 min …
/// up to 30 min. A manual sync or a change still triggers one immediately.
fn failure_backoff(failures: u32) -> Duration {
    if failures == 0 {
        return Duration::ZERO;
    }
    let secs = 30u64.saturating_mul(1 << failures.saturating_sub(1).min(6));
    Duration::from_secs(secs.min(30 * 60))
}

fn check_webdav_status_for_backoff(status: StatusCode) {
    if matches!(
        status,
        StatusCode::TOO_MANY_REQUESTS | StatusCode::SERVICE_UNAVAILABLE
    ) {
        // 进入 5 分钟冷却期，避免激怒坚果云导致封禁时间被无限延长
        let cooldown = now_ms() + 300 * 1000;
        CLOUD_SYNC_BACKOFF_UNTIL.store(cooldown, Ordering::Relaxed);
    }
}

async fn webdav_send_with_retry<F>(mut build_request: F) -> AppResult<Response>
where
    F: FnMut() -> RequestBuilder,
{
    let mut last_error = None;

    for attempt in 0..=WEBDAV_MAX_RETRIES {
        match build_request().send().await {
            Ok(resp) => {
                check_webdav_status_for_backoff(resp.status());
                if is_retryable_webdav_status(resp.status()) && attempt < WEBDAV_MAX_RETRIES {
                    last_error = Some(format!("transient WebDAV status {}", resp.status()));
                    sleep(webdav_retry_delay(attempt)).await;
                    continue;
                }
                return Ok(resp);
            }
            Err(err) => {
                last_error = Some(err.to_string());
                if attempt < WEBDAV_MAX_RETRIES {
                    sleep(webdav_retry_delay(attempt)).await;
                    continue;
                }
            }
        }
    }

    Err(AppError::Network(
        last_error.unwrap_or_else(|| "webdav request failed".to_string()),
    ))
}

fn webdav_with_auth(req: RequestBuilder, cfg: &CloudSyncConfig) -> RequestBuilder {
    if cfg.webdav_username.trim().is_empty() {
        req
    } else {
        req.basic_auth(cfg.webdav_username.trim(), Some(cfg.webdav_password.trim()))
    }
}

fn encode_webdav_relative_path(relative_path: &str, collection: bool) -> String {
    let mut encoded = relative_path
        .replace('\\', "/")
        .split('/')
        .filter_map(|segment| {
            let trimmed = segment.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(urlencoding::encode(trimmed).into_owned())
            }
        })
        .collect::<Vec<_>>()
        .join("/");

    if collection && !encoded.is_empty() {
        encoded.push('/');
    }

    encoded
}

fn webdav_resource_url_for(cfg: &CloudSyncConfig, relative_path: &str) -> String {
    let encoded = encode_webdav_relative_path(relative_path, false);
    if encoded.is_empty() {
        cfg.webdav_url.trim_end_matches('/').to_string()
    } else {
        format!("{}/{}", cfg.webdav_url.trim_end_matches('/'), encoded)
    }
}

fn webdav_collection_url_for(cfg: &CloudSyncConfig, relative_path: &str) -> String {
    let encoded = encode_webdav_relative_path(relative_path, true);
    if encoded.is_empty() {
        format!("{}/", cfg.webdav_url.trim_end_matches('/'))
    } else {
        format!("{}/{}", cfg.webdav_url.trim_end_matches('/'), encoded)
    }
}

fn webdav_url_for(cfg: &CloudSyncConfig, relative_path: &str) -> String {
    webdav_resource_url_for(cfg, relative_path)
}

/// Builds a user-facing error from a failed response without leaking its body;
/// the full (capped) body and URL go to tiez.log instead.
async fn http_failure_error(resp: Response, context: &str, url: &str) -> AppError {
    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    error!(
        "[CloudSync] {} ({}) -> {} | body: {}",
        context,
        url,
        status,
        body_for_log(&text)
    );
    AppError::Network(format!(
        "{}: {}",
        context,
        summarize_http_error(status, &text)
    ))
}

/// Parse failures of sync-server payloads: log serde detail, return neutral text.
fn invalid_sync_response(context: &str, detail: &dyn std::fmt::Display) -> AppError {
    error!("[CloudSync] {}: {}", context, detail);
    AppError::Network("invalid response from sync server".to_string())
}

async fn webdav_collection_exists(
    client: &Client,
    cfg: &CloudSyncConfig,
    relative_path: &str,
) -> AppResult<bool> {
    let method = Method::from_bytes(b"PROPFIND")
        .map_err(|e| AppError::Internal(format!("invalid PROPFIND method: {}", e)))?;
    let url = webdav_collection_url_for(cfg, relative_path);
    let resp = webdav_send_with_retry(|| {
        webdav_with_auth(
            client
                .request(method.clone(), &url)
                .header("Depth", "0")
                .header("Content-Type", "application/xml; charset=utf-8"),
            cfg,
        )
    })
    .await?;

    Ok(resp.status().is_success() || resp.status().as_u16() == 207)
}

async fn mkcol_if_needed(
    client: &Client,
    cfg: &CloudSyncConfig,
    relative_path: &str,
) -> AppResult<()> {
    // 1. 生成唯一的缓存 Key（URL + 相对路径）
    let cache_key = format!("{}:{}", cfg.webdav_url, relative_path);
    // 2. 检查缓存中是否已经记录过该目录
    {
        let cache = WEBDAV_KNOWN_DIRS.get_or_init(|| Mutex::new(HashSet::new()));
        if cache.lock().unwrap().contains(&cache_key) {
            // 如果已在缓存中，直接返回成功，不产生任何网络请求
            return Ok(());
        }
    }

    let method = Method::from_bytes(b"MKCOL")
        .map_err(|e| AppError::Internal(format!("invalid MKCOL method: {}", e)))?;
    let url = webdav_collection_url_for(cfg, relative_path);
    let resp =
        webdav_send_with_retry(|| webdav_with_auth(client.request(method.clone(), &url), cfg))
            .await?;

    let code = resp.status().as_u16();
    if resp.status().is_success() {
        // 创建成功，写入缓存
        let cache = WEBDAV_KNOWN_DIRS.get_or_init(|| Mutex::new(HashSet::new()));
        cache.lock().unwrap().insert(cache_key);
        return Ok(());
    }

    if matches!(code, 301 | 302 | 307 | 308 | 405 | 409)
        && webdav_collection_exists(client, cfg, relative_path).await?
    {
        // 如果服务器反馈目录已存在 (405) 或者发生冲突 (409)，同样记录到缓存中
        let cache = WEBDAV_KNOWN_DIRS.get_or_init(|| Mutex::new(HashSet::new()));
        cache.lock().unwrap().insert(cache_key);
        return Ok(());
    }

    let context = format!("webdav MKCOL failed for {}", relative_path);
    Err(http_failure_error(resp, &context, &url).await)
}

async fn delete_webdav_resource_if_exists(
    client: &Client,
    cfg: &CloudSyncConfig,
    relative_path: &str,
) -> AppResult<()> {
    let url = webdav_url_for(cfg, relative_path);
    let resp = webdav_send_with_retry(|| webdav_with_auth(client.delete(&url), cfg)).await?;

    if resp.status().is_success() || resp.status().as_u16() == 404 {
        return Ok(());
    }

    let context = format!("webdav DELETE cleanup failed for {}", relative_path);
    Err(http_failure_error(resp, &context, &url).await)
}

/// The WebDAV server (by URL) whose MOVE failed during this run. Uploads to
/// it skip the temp file and PUT straight to the final path, instead of
/// paying for a failed MOVE and a second PUT on every file.
static WEBDAV_MOVE_UNSUPPORTED: Mutex<Option<String>> = Mutex::new(None);

fn move_unsupported(cfg: &CloudSyncConfig) -> bool {
    WEBDAV_MOVE_UNSUPPORTED.lock().unwrap().as_deref() == Some(cfg.webdav_url.as_str())
}

async fn move_webdav_resource(
    client: &Client,
    cfg: &CloudSyncConfig,
    from_relative: &str,
    to_relative: &str,
) -> AppResult<bool> {
    let from_url = webdav_url_for(cfg, from_relative);
    let destination = webdav_url_for(cfg, to_relative);
    // One attempt: some servers (123pan) answer every MOVE with 500, and
    // retrying only delays the fallback to a direct PUT (#164).
    let method = Method::from_bytes(b"MOVE").expect("MOVE is a valid HTTP method");
    let resp = webdav_with_auth(
        client
            .request(method, &from_url)
            .header("Destination", destination.clone())
            .header("Overwrite", "T"),
        cfg,
    )
    .send()
    .await
    .map_err(|err| AppError::Network(err.to_string()))?;
    check_webdav_status_for_backoff(resp.status());

    if resp.status().is_success() {
        return Ok(true);
    }

    // Auth failures, rate limits, outages and a full disk would fail the PUT
    // too; report those. Anything else means MOVE itself doesn't work here.
    if !matches!(resp.status().as_u16(), 401 | 403 | 429 | 503 | 507) {
        return Ok(false);
    }

    let context = format!(
        "webdav MOVE publish failed for {} -> {}",
        from_relative, to_relative
    );
    let urls = format!("{} -> {}", from_url, destination);
    Err(http_failure_error(resp, &context, &urls).await)
}

async fn upload_webdav_bytes_resource(
    client: &Client,
    cfg: &CloudSyncConfig,
    relative_path: &str,
    body: Vec<u8>,
    content_type: &str,
    label: &str,
) -> AppResult<()> {
    async fn upload_target(
        client: &Client,
        cfg: &CloudSyncConfig,
        url: &str,
        payload: &[u8],
        content_type: &str,
        label: &str,
    ) -> AppResult<()> {
        let url_owned = url.to_string();
        let payload_owned = payload.to_vec();
        let content_type_owned = content_type.to_string();

        let resp = webdav_send_with_retry(|| {
            webdav_with_auth(
                client
                    .put(&url_owned)
                    .header("Content-Type", &content_type_owned)
                    .body(payload_owned.clone()),
                cfg,
            )
        })
        .await?;

        if resp.status().is_success() {
            return Ok(());
        }

        let context = format!("webdav PUT {} failed", label);
        Err(http_failure_error(resp, &context, url).await)
    }

    let final_url = webdav_url_for(cfg, relative_path);
    if move_unsupported(cfg) {
        return upload_target(client, cfg, &final_url, &body, content_type, label).await;
    }
    let temp_relative = format!(
        "{}.uploading.{}.{}.tmp",
        relative_path.trim_end_matches('/'),
        cfg.device_id,
        now_ms()
    );
    let temp_url = webdav_url_for(cfg, &temp_relative);

    upload_target(client, cfg, &temp_url, &body, content_type, label).await?;

    match move_webdav_resource(client, cfg, &temp_relative, relative_path).await {
        Ok(true) => Ok(()),
        Ok(false) => {
            *WEBDAV_MOVE_UNSUPPORTED.lock().unwrap() = Some(cfg.webdav_url.clone());
            let fallback = upload_target(client, cfg, &final_url, &body, content_type, label).await;
            let _ = delete_webdav_resource_if_exists(client, cfg, &temp_relative).await;
            fallback
        }
        Err(err) => {
            let _ = delete_webdav_resource_if_exists(client, cfg, &temp_relative).await;
            Err(err)
        }
    }
}

/// Set when a sync file had to be skipped because this device and the one
/// that wrote it disagree about end-to-end encryption (see open_downloaded).
static E2E_MISMATCH_SEEN: AtomicBool = AtomicBool::new(false);

fn seal_for_upload(cfg: &CloudSyncConfig, kind: E2eKind, body: Vec<u8>) -> Vec<u8> {
    match &cfg.e2e {
        Some(keys) => keys.seal(kind, &body),
        None => body,
    }
}

/// A downloaded sync file's bytes, opened if sealed. None when this device
/// can't use it: plaintext while a key is set (a device without the key, or
/// someone else writing to the folder), sealed without a key here, or sealed
/// with another key. Those files are skipped rather than failing the sync.
fn open_downloaded(cfg: &CloudSyncConfig, kind: E2eKind, bytes: &[u8]) -> Option<Vec<u8>> {
    let opened = match (&cfg.e2e, crate::services::e2e::is_sealed(bytes)) {
        (None, false) => return Some(bytes.to_vec()),
        (Some(keys), true) => keys.open(kind, bytes),
        (Some(_), false) | (None, true) => None,
    };
    if opened.is_none() {
        E2E_MISMATCH_SEEN.store(true, Ordering::Relaxed);
    }
    opened
}

/// Blob file name: a keyed hash with end-to-end encryption, so names don't
/// give away content hashes; the plain SHA-256 otherwise.
fn blob_name_for(cfg: &CloudSyncConfig, data: &[u8]) -> String {
    match &cfg.e2e {
        Some(keys) => keys.blob_name(data),
        None => sha256_hex(data),
    }
}

/// Upload JSON; `kind` seals it when end-to-end encryption is on (None for
/// the sync head, which stays readable to every device).
async fn upload_webdav_json_resource(
    client: &Client,
    cfg: &CloudSyncConfig,
    relative_path: &str,
    body: Vec<u8>,
    label: &str,
    kind: Option<E2eKind>,
) -> AppResult<()> {
    let body = match kind {
        Some(kind) => seal_for_upload(cfg, kind, body),
        None => body,
    };
    upload_webdav_bytes_resource(client, cfg, relative_path, body, "application/json", label).await
}

/// GET and parse a JSON sync file. With `sealed = Some((cfg, kind))` the body
/// goes through open_downloaded first; a file this device can't open counts
/// as missing.
async fn fetch_webdav_json_resource<T, F>(
    mut make_request: F,
    missing_status: u16,
    fetch_error_label: &str,
    parse_error_label: &str,
    sealed: Option<(&CloudSyncConfig, E2eKind)>,
) -> AppResult<Option<T>>
where
    T: for<'de> Deserialize<'de>,
    F: FnMut() -> RequestBuilder,
{
    for attempt in 0..=WEBDAV_JSON_READ_RETRIES {
        let resp = webdav_send_with_retry(|| make_request()).await?;

        let status_code = resp.status().as_u16();
        if status_code == missing_status {
            return Ok(None);
        }

        // 兼容坚果云：如果父目录不存在，GET 可能返回 409 Conflict (AncestorsNotFound)
        if status_code == 409 {
            return Ok(None);
        }
        if !resp.status().is_success() {
            let url = resp.url().to_string();
            return Err(http_failure_error(resp, fetch_error_label, &url).await);
        }

        let raw = resp
            .bytes()
            .await
            .map_err(|e| AppError::Network(e.to_string()))?;
        let bytes = match sealed {
            None => raw.to_vec(),
            Some((cfg, kind)) => match open_downloaded(cfg, kind, &raw) {
                Some(opened) => opened,
                // A truncated read fails authentication too: retry first.
                None if crate::services::e2e::is_sealed(&raw) && attempt < WEBDAV_JSON_READ_RETRIES => {
                    sleep(webdav_retry_delay(attempt)).await;
                    continue;
                }
                None => return Ok(None),
            },
        };
        match serde_json::from_slice::<T>(&bytes) {
            Ok(parsed) => return Ok(Some(parsed)),
            Err(err)
                if matches!(err.classify(), serde_json::error::Category::Eof)
                    && attempt < WEBDAV_JSON_READ_RETRIES =>
            {
                sleep(webdav_retry_delay(attempt)).await;
            }
            Err(err) => {
                // Sync payloads are clipboard history; never copy them into the log.
                let detail = format!("{} ({} bytes)", err, bytes.len());
                return Err(invalid_sync_response(parse_error_label, &detail));
            }
        }
    }

    Err(invalid_sync_response(
        parse_error_label,
        &"exhausted retries",
    ))
}

async fn ensure_webdav_directories(
    client: &Client,
    cfg: &CloudSyncConfig,
) -> AppResult<WebDavPaths> {
    let base = normalize_webdav_base_path(&cfg.webdav_base_path);
    let mut current = String::new();

    let paths = WebDavPaths {
        devices_path: if base.is_empty() {
            "devices".into()
        } else {
            format!("{}/devices", base)
        },
        settings_path: if base.is_empty() {
            "settings".into()
        } else {
            format!("{}/settings", base)
        },
        ops_path: if base.is_empty() {
            "ops".into()
        } else {
            format!("{}/ops", base)
        },
        head_path: if base.is_empty() {
            WEBDAV_HEAD_FILENAME.into()
        } else {
            format!("{}/{}", base, WEBDAV_HEAD_FILENAME)
        },
        blobs_path: if base.is_empty() {
            "blobs".into()
        } else {
            format!("{}/blobs", base)
        },
    };

    // 注意：不再使用全局静态标识 WEBDAV_ROOT_INITIALIZED 来跳过初始化，
    // 因为这会导致在切换 WebDAV 配置时无法正确为新地址创建目录。
    // 性能优化现在完全依赖 WEBDAV_KNOWN_DIRS 缓存。

    for segment in base.split('/').filter(|s| !s.is_empty()) {
        current = if current.is_empty() {
            segment.to_string()
        } else {
            format!("{}/{}", current, segment)
        };
        mkcol_if_needed(client, cfg, &current).await?;
    }

    mkcol_if_needed(client, cfg, &paths.devices_path).await?;
    mkcol_if_needed(client, cfg, &paths.settings_path).await?;
    mkcol_if_needed(client, cfg, &paths.ops_path).await?;
    mkcol_if_needed(client, cfg, &paths.blobs_path).await?;

    Ok(paths)
}

async fn upload_webdav_blob(
    client: &Client,
    cfg: &CloudSyncConfig,
    base_blobs: &str,
    kind: &str,
    data: &[u8],
) -> AppResult<String> {
    let hash = blob_name_for(cfg, data);
    let prefix = if hash.len() >= 2 { &hash[0..2] } else { "xx" };
    let prefix_path = format!("{}/{}", base_blobs, prefix);
    mkcol_if_needed(client, cfg, &prefix_path).await?;

    let blob_file_path = get_blob_path(base_blobs, kind, &hash);
    upload_webdav_bytes_resource(
        client,
        cfg,
        &blob_file_path,
        seal_for_upload(cfg, E2eKind::Blob, data.to_vec()),
        "application/octet-stream",
        "blob",
    )
    .await?;
    Ok(hash)
}

async fn download_webdav_blob(
    client: &Client,
    cfg: &CloudSyncConfig,
    base_blobs: &str,
    kind: &str,
    hash: &str,
) -> AppResult<Vec<u8>> {
    let blob_file_path = get_blob_path(base_blobs, kind, hash);
    let url = webdav_url_for(cfg, &blob_file_path);
    let resp = webdav_with_auth(client.get(&url), cfg)
        .send()
        .await
        .map_err(|e| AppError::Network(e.to_string()))?;

    if !resp.status().is_success() {
        return Err(AppError::Network(format!(
            "webdav GET blob failed: {} ({})",
            resp.status(),
            blob_file_path
        )));
    }
    const MAX_WEBDAV_BLOB_DOWNLOAD_BYTES: u64 = 32 * 1024 * 1024;
    if let Some(len) = resp.content_length() {
        if len > MAX_WEBDAV_BLOB_DOWNLOAD_BYTES {
            return Err(AppError::Validation(format!(
                "remote blob exceeds size limit ({len} bytes)"
            )));
        }
    }
    let bytes = resp
        .bytes()
        .await
        .map_err(|e| AppError::Network(e.to_string()))?;
    if bytes.len() as u64 > MAX_WEBDAV_BLOB_DOWNLOAD_BYTES {
        return Err(AppError::Validation(format!(
            "remote blob exceeds size limit ({} bytes)",
            bytes.len()
        )));
    }
    open_downloaded(cfg, E2eKind::Blob, &bytes).ok_or_else(|| {
        AppError::Validation(format!("blob not readable with this device's end-to-end key ({})", blob_file_path))
    })
}

fn parse_webdav_snapshot_ids(xml: &str) -> Vec<String> {
    let Ok(re) = Regex::new(r"(?is)<[^>]*href[^>]*>\s*([^<]+)\s*</[^>]*href>") else {
        return Vec::new();
    };

    let mut ids = Vec::new();
    for caps in re.captures_iter(xml) {
        let Some(raw_match) = caps.get(1) else {
            continue;
        };
        let raw_href = raw_match.as_str().trim();
        if raw_href.is_empty() {
            continue;
        }

        let decoded_href = urlencoding::decode(raw_href)
            .map(|v| v.into_owned())
            .unwrap_or_else(|_| raw_href.to_string());

        let normalized = decoded_href.trim_end_matches('/');
        let Some(file_name) = normalized.rsplit('/').next() else {
            continue;
        };

        let Some(device_id) = file_name.strip_suffix(".json") else {
            continue;
        };
        if device_id.is_empty() {
            continue;
        }
        if ids.iter().any(|existing| existing == device_id) {
            continue;
        }
        ids.push(device_id.to_string());
    }
    ids
}

async fn upload_webdav_snapshot(
    client: &Client,
    cfg: &CloudSyncConfig,
    devices_path: &str,
    latest_op_seq: i64,
    local_items: &[CloudSyncItem],
) -> AppResult<()> {
    let snapshot = WebDavDeviceSnapshot {
        device_id: cfg.device_id.clone(),
        updated_at: now_ms(),
        latest_op_seq,
        entries: local_items.to_vec(),
    };
    let body = serde_json::to_vec(&snapshot)
        .map_err(|e| AppError::Internal(format!("serialize snapshot failed: {}", e)))?;

    let relative = format!(
        "{}/{}.json",
        devices_path.trim_end_matches('/'),
        cfg.device_id
    );
    upload_webdav_json_resource(client, cfg, &relative, body, "snapshot", Some(E2eKind::Snapshot)).await
}

/// Listings and snapshots already fetched in the current WebDAV sync. One
/// sync used to list devices/ up to three times and download some peers'
/// snapshots twice (head check, candidate pick, then apply). Snapshots are
/// small now that images travel as blobs, so holding them for one cycle is
/// cheap; the cache is dropped when the cycle ends.
#[derive(Default)]
struct WebDavCycleCache {
    listings: HashMap<String, Vec<String>>,
    snapshots: HashMap<String, Option<WebDavDeviceSnapshot>>,
}

static WEBDAV_CYCLE_CACHE: Mutex<Option<WebDavCycleCache>> = Mutex::new(None);

/// Caches WebDAV reads until dropped (the end of one sync cycle).
struct WebDavCycle;

impl WebDavCycle {
    fn begin() -> Self {
        *WEBDAV_CYCLE_CACHE.lock().unwrap_or_else(|p| p.into_inner()) = Some(WebDavCycleCache::default());
        WebDavCycle
    }
}

impl Drop for WebDavCycle {
    fn drop(&mut self) {
        *WEBDAV_CYCLE_CACHE.lock().unwrap_or_else(|p| p.into_inner()) = None;
    }
}

fn with_cycle_cache<T>(f: impl FnOnce(&mut WebDavCycleCache) -> T) -> Option<T> {
    WEBDAV_CYCLE_CACHE
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .as_mut()
        .map(f)
}

async fn list_webdav_snapshot_ids(
    client: &Client,
    cfg: &CloudSyncConfig,
    devices_path: &str,
) -> AppResult<Vec<String>> {
    if let Some(Some(ids)) = with_cycle_cache(|c| c.listings.get(devices_path).cloned()) {
        return Ok(ids);
    }
    let ids = list_webdav_snapshot_ids_uncached(client, cfg, devices_path).await?;
    with_cycle_cache(|c| c.listings.insert(devices_path.to_string(), ids.clone()));
    Ok(ids)
}

async fn list_webdav_snapshot_ids_uncached(
    client: &Client,
    cfg: &CloudSyncConfig,
    devices_path: &str,
) -> AppResult<Vec<String>> {
    let method = Method::from_bytes(b"PROPFIND")
        .map_err(|e| AppError::Internal(format!("invalid PROPFIND method: {}", e)))?;
    let url = webdav_collection_url_for(cfg, devices_path);
    let body = r#"<?xml version="1.0" encoding="utf-8" ?>
<d:propfind xmlns:d="DAV:">
  <d:prop>
    <d:getlastmodified />
  </d:prop>
</d:propfind>"#;

    let resp = webdav_send_with_retry(|| {
        webdav_with_auth(
            client
                .request(method.clone(), &url)
                .header("Depth", "1")
                .header("Content-Type", "application/xml; charset=utf-8")
                .body(body.to_string()),
            cfg,
        )
    })
    .await?;

    let status = resp.status();
    if !status.is_success() && status.as_u16() != 207 {
        return Err(http_failure_error(resp, "webdav PROPFIND failed", &url).await);
    }

    let text = resp
        .text()
        .await
        .map_err(|e| AppError::Network(e.to_string()))?;
    Ok(parse_webdav_snapshot_ids(&text))
}

async fn fetch_webdav_snapshot(
    client: &Client,
    cfg: &CloudSyncConfig,
    devices_path: &str,
    device_id: &str,
) -> AppResult<Option<WebDavDeviceSnapshot>> {
    let key = format!("{}/{}", devices_path.trim_end_matches('/'), device_id);
    if let Some(Some(snapshot)) = with_cycle_cache(|c| c.snapshots.get(&key).cloned()) {
        return Ok(snapshot);
    }
    let snapshot = fetch_webdav_snapshot_uncached(client, cfg, devices_path, device_id).await?;
    with_cycle_cache(|c| c.snapshots.insert(key, snapshot.clone()));
    Ok(snapshot)
}

async fn fetch_webdav_snapshot_uncached(
    client: &Client,
    cfg: &CloudSyncConfig,
    devices_path: &str,
    device_id: &str,
) -> AppResult<Option<WebDavDeviceSnapshot>> {
    let relative = format!("{}/{}.json", devices_path.trim_end_matches('/'), device_id);
    let url = webdav_url_for(cfg, &relative);
    fetch_webdav_json_resource(
        || webdav_with_auth(client.get(&url), cfg),
        404,
        "webdav GET snapshot failed",
        "parse snapshot json failed",
        Some((cfg, E2eKind::Snapshot)),
    )
    .await
}

fn webdav_ops_filename(device_id: &str, seq: i64) -> String {
    format!("{}__{:020}.json", device_id, seq.max(0))
}

async fn upload_webdav_ops_batch(
    client: &Client,
    cfg: &CloudSyncConfig,
    ops_path: &str,
    seq: i64,
    entries: &[CloudSyncItem],
) -> AppResult<()> {
    let batch = WebDavOpsBatch {
        device_id: cfg.device_id.clone(),
        seq,
        updated_at: now_ms(),
        entries: entries.to_vec(),
    };
    let body = serde_json::to_vec(&batch)
        .map_err(|e| AppError::Internal(format!("serialize ops batch failed: {}", e)))?;
    let relative = format!(
        "{}/{}",
        ops_path.trim_end_matches('/'),
        webdav_ops_filename(&cfg.device_id, seq)
    );
    upload_webdav_json_resource(client, cfg, &relative, body, "ops batch", Some(E2eKind::Ops)).await
}

fn parse_webdav_op_refs(xml: &str) -> Vec<WebDavOpRef> {
    let Ok(re_href) = Regex::new(r"(?is)<[^>]*href[^>]*>\s*([^<]+)\s*</[^>]*href>") else {
        return Vec::new();
    };
    let Ok(re_file) = Regex::new(r"^(.+)__(\d+)\.json$") else {
        return Vec::new();
    };

    let mut refs: HashMap<String, WebDavOpRef> = HashMap::new();
    let _start = std::time::Instant::now();
    for caps in re_href.captures_iter(xml) {
        let Some(raw_match) = caps.get(1) else {
            continue;
        };
        let raw_href = raw_match.as_str().trim();
        if raw_href.is_empty() {
            continue;
        }

        let decoded_href = urlencoding::decode(raw_href)
            .map(|v| v.into_owned())
            .unwrap_or_else(|_| raw_href.to_string());
        let normalized = decoded_href.trim_end_matches('/');
        let Some(file_name) = normalized.rsplit('/').next() else {
            continue;
        };
        let Some(file_caps) = re_file.captures(file_name) else {
            continue;
        };
        let Some(device_id_match) = file_caps.get(1) else {
            continue;
        };
        let Some(seq_match) = file_caps.get(2) else {
            continue;
        };
        let Ok(seq) = seq_match.as_str().parse::<i64>() else {
            continue;
        };
        let device_id = device_id_match.as_str().to_string();
        let dedup_key = format!("{}:{}", device_id, seq);
        refs.entry(dedup_key)
            .or_insert(WebDavOpRef { device_id, seq });
    }

    let mut out: Vec<WebDavOpRef> = refs.into_values().collect();

    out.sort_by(|a, b| a.device_id.cmp(&b.device_id).then(a.seq.cmp(&b.seq)));
    out
}

async fn list_webdav_op_refs(
    client: &Client,
    cfg: &CloudSyncConfig,
    ops_path: &str,
) -> AppResult<Vec<WebDavOpRef>> {
    let method = Method::from_bytes(b"PROPFIND")
        .map_err(|e| AppError::Internal(format!("invalid PROPFIND method: {}", e)))?;
    let url = webdav_collection_url_for(cfg, ops_path);
    let body = r#"<?xml version="1.0" encoding="utf-8" ?>
<d:propfind xmlns:d="DAV:">
  <d:prop>
    <d:getlastmodified />
  </d:prop>
</d:propfind>"#;

    let resp = webdav_send_with_retry(|| {
        webdav_with_auth(
            client
                .request(method.clone(), &url)
                .header("Depth", "1")
                .header("Content-Type", "application/xml; charset=utf-8")
                .body(body.to_string()),
            cfg,
        )
    })
    .await?;

    let status = resp.status();
    if !status.is_success() && status.as_u16() != 207 {
        return Err(http_failure_error(resp, "webdav PROPFIND ops failed", &url).await);
    }

    let text = resp
        .text()
        .await
        .map_err(|e| AppError::Network(e.to_string()))?;

    Ok(parse_webdav_op_refs(&text))
}

async fn fetch_webdav_ops_batch(
    client: &Client,
    cfg: &CloudSyncConfig,
    ops_path: &str,
    op_ref: &WebDavOpRef,
) -> AppResult<Option<WebDavOpsBatch>> {
    let relative = format!(
        "{}/{}",
        ops_path.trim_end_matches('/'),
        webdav_ops_filename(&op_ref.device_id, op_ref.seq)
    );
    let url = webdav_url_for(cfg, &relative);

    fetch_webdav_json_resource(
        || webdav_with_auth(client.get(&url), cfg),
        404,
        "webdav GET ops batch failed",
        "parse ops batch json failed",
        Some((cfg, E2eKind::Ops)),
    )
    .await
}

fn collect_syncable_settings(app: &AppHandle) -> AppResult<HashMap<String, String>> {
    let db_state = app
        .try_state::<DbState>()
        .ok_or_else(|| AppError::Internal("DB state unavailable".to_string()))?;
    let mut map = db_state.settings_repo.get_all().map_err(AppError::from)?;
    map.retain(|k, _| is_setting_sync_eligible(k));

    if let Some(raw) = map.get(EMOJI_FAVORITES_SETTING_KEY).cloned() {
        if let Some(encoded) = encode_emoji_favorites_setting(&raw) {
            map.insert(EMOJI_FAVORITES_SETTING_KEY.to_string(), encoded);
        }
    }

    Ok(map)
}

fn apply_synced_settings(app: &AppHandle, incoming: &HashMap<String, String>) -> AppResult<usize> {
    // Skip a bad value rather than fail every setting (and every sync) on it.
    let incoming: HashMap<String, String> = incoming
        .iter()
        .filter(|(key, value)| {
            let valid = validate_sync_plaintext(value).is_ok();
            if !valid {
                error!(">>> [CloudSync] Skipping synced setting {key}: it holds a local encryption envelope");
            }
            valid
        })
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    let incoming = &incoming;
    if incoming.is_empty() {
        return Ok(0);
    }
    let db_state = app
        .try_state::<DbState>()
        .ok_or_else(|| AppError::Internal("DB state unavailable".to_string()))?;
    let current = db_state.settings_repo.get_all().map_err(AppError::from)?;
    let mut updates = Vec::new();
    for (key, value) in incoming {
        if !is_setting_sync_eligible(key) {
            continue;
        }

        let normalized_value = if key == EMOJI_FAVORITES_SETTING_KEY {
            decode_emoji_favorites_setting(app, value)?
        } else if key == "app.sound_volume" {
            // A 0.3.x device still syncs its 0-100 volume.
            crate::database::sound_volume_from_setting(value)
                .map_or_else(|| value.clone(), |volume| volume.to_string())
        } else {
            value.clone()
        };

        if current
            .get(key)
            .map(|v| v == &normalized_value)
            .unwrap_or(false)
        {
            continue;
        }
        let stored = if crate::database::is_sensitive_key(key) {
            crate::infrastructure::encryption::encrypt_for_storage(&normalized_value).map_err(AppError::Internal)?
        } else {
            normalized_value
        };
        updates.push((key, stored));
    }
    let conn = db_state.conn.lock().map_err(|e| AppError::Internal(e.to_string()))?;
    with_sync_savepoint(&conn, || {
        for (key, value) in &updates {
            conn.execute("INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value", rusqlite::params![key, value]).map_err(AppError::from)?;
        }
        Ok(updates.len())
    })
}

/// Per synced setting: (value fingerprint, when it changed). Settings used to
/// sync as one block where the newest upload won, so a peer's routine upload
/// reverted a change made here a moment earlier. With a time per key, each
/// setting takes the most recent change from whichever device made it.
type SettingMtimes = HashMap<String, (String, i64)>;

fn setting_fingerprint(value: &str) -> String {
    sha256_hex(value.as_bytes())[..16].to_string()
}

fn local_syncable_raw_settings(app: &AppHandle) -> AppResult<HashMap<String, String>> {
    let db_state = app
        .try_state::<DbState>()
        .ok_or_else(|| AppError::Internal("DB state unavailable".to_string()))?;
    let mut map = db_state.settings_repo.get_all().map_err(AppError::from)?;
    map.retain(|k, _| is_setting_sync_eligible(k));
    Ok(map)
}

fn save_setting_mtimes(app: &AppHandle, mtimes: &SettingMtimes) -> AppResult<()> {
    let db_state = app
        .try_state::<DbState>()
        .ok_or_else(|| AppError::Internal("DB state unavailable".to_string()))?;
    let payload = serde_json::to_string(mtimes).map_err(|e| AppError::Internal(e.to_string()))?;
    db_state.settings_repo.set(CLOUD_SYNC_SETTINGS_MTIMES_KEY, &payload).map_err(AppError::from)
}

/// Stamp settings whose value changed here since the last look. The first
/// run has no history: existing values count as old (0), so any timed change
/// from a peer wins over them.
fn refresh_setting_mtimes(app: &AppHandle) -> AppResult<SettingMtimes> {
    let stored: Option<SettingMtimes> = app
        .try_state::<DbState>()
        .and_then(|db| db.settings_repo.get(CLOUD_SYNC_SETTINGS_MTIMES_KEY).ok().flatten())
        .and_then(|raw| serde_json::from_str(&raw).ok());
    let first_run = stored.is_none();
    let mut mtimes = stored.unwrap_or_default();
    let now = now_ms();
    let mut dirty = first_run;
    for (key, value) in local_syncable_raw_settings(app)? {
        let fingerprint = setting_fingerprint(&value);
        if mtimes.get(&key).is_some_and(|(stored, _)| *stored == fingerprint) {
            continue;
        }
        let changed_at = if first_run { 0 } else { now };
        mtimes.insert(key, (fingerprint, changed_at));
        dirty = true;
    }
    if dirty {
        save_setting_mtimes(app, &mtimes)?;
    }
    Ok(mtimes)
}

async fn upload_webdav_settings_snapshot(
    app: &AppHandle,
    client: &Client,
    cfg: &CloudSyncConfig,
    settings_path: &str,
) -> AppResult<HashMap<String, String>> {
    let local_settings = collect_syncable_settings(app)?;
    let mtimes = refresh_setting_mtimes(app)?;

    let snapshot = WebDavSettingsSnapshot {
        device_id: cfg.device_id.clone(),
        updated_at: now_ms(),
        key_updated_at: local_settings
            .keys()
            .map(|key| (key.clone(), mtimes.get(key).map_or(0, |(_, at)| *at)))
            .collect(),
        settings: local_settings.clone(),
    };
    let body = serde_json::to_vec(&snapshot)
        .map_err(|e| AppError::Internal(format!("serialize settings snapshot failed: {}", e)))?;
    let relative = format!(
        "{}/{}.json",
        settings_path.trim_end_matches('/'),
        cfg.device_id
    );
    upload_webdav_json_resource(client, cfg, &relative, body, "settings snapshot", Some(E2eKind::Settings)).await?;
    Ok(local_settings)
}

async fn fetch_webdav_settings_snapshot(
    client: &Client,
    cfg: &CloudSyncConfig,
    settings_path: &str,
    device_id: &str,
) -> AppResult<Option<WebDavSettingsSnapshot>> {
    let relative = format!("{}/{}.json", settings_path.trim_end_matches('/'), device_id);
    let url = webdav_url_for(cfg, &relative);
    fetch_webdav_json_resource(
        || webdav_with_auth(client.get(&url), cfg),
        404,
        "webdav GET settings snapshot failed",
        "parse settings snapshot json failed",
        Some((cfg, E2eKind::Settings)),
    )
    .await
}

async fn pull_remote_settings_snapshot(
    app: &AppHandle,
    client: &Client,
    cfg: &CloudSyncConfig,
    settings_path: &str,
) -> AppResult<usize> {
    let db_state = app
        .try_state::<DbState>()
        .ok_or_else(|| AppError::Internal("DB state unavailable".to_string()))?;
    let last_applied_ts = db_state
        .settings_repo
        .get("cloud_sync_settings_applied_at")
        .ok()
        .flatten()
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(0);

    let ids = list_webdav_snapshot_ids(client, cfg, settings_path).await?;
    let mut latest: Option<WebDavSettingsSnapshot> = None;
    for device_id in ids.into_iter().take(MAX_REMOTE_SNAPSHOTS) {
        if crate::app::system::same_anon_id(&device_id, &cfg.device_id) {
            continue;
        }
        if let Some(snapshot) =
            fetch_webdav_settings_snapshot(client, cfg, settings_path, &device_id).await?
        {
            let replace = latest
                .as_ref()
                .map(|cur| snapshot.updated_at > cur.updated_at)
                .unwrap_or(true);
            if replace {
                latest = Some(snapshot);
            }
        }
    }

    let Some(snapshot) = latest else {
        return Ok(0);
    };
    if snapshot.updated_at <= last_applied_ts {
        return Ok(0);
    }

    let changed = apply_synced_settings(app, &snapshot.settings)?;
    db_state
        .settings_repo
        .set(
            "cloud_sync_settings_applied_at",
            &snapshot.updated_at.to_string(),
        )
        .map_err(AppError::from)?;
    Ok(changed)
}

fn should_rebuild_webdav_head(app: &AppHandle, now: i64) -> bool {
    let last = get_setting_i64(app, CLOUD_SYNC_WEBDAV_LAST_HEAD_REBUILD_AT_KEY, 0);
    should_run_periodic_snapshot(last, now, WEBDAV_HEAD_REBUILD_INTERVAL_SECS)
}

fn touch_webdav_head_rebuild_at(app: &AppHandle, now: i64) -> AppResult<()> {
    set_setting_i64(app, CLOUD_SYNC_WEBDAV_LAST_HEAD_REBUILD_AT_KEY, now)
}

/// The local op counter, moved up to what the head already shows for this
/// device. 「恢复默认设置」 or a reinstall on the same machine restarts it at 0
/// with the same device id, and peers past those numbers skipped new ops.
fn op_seq_after_head(local_seq: i64, head: &WebDavSyncHead, device_id: &str) -> i64 {
    head.devices.get(device_id).map_or(local_seq, |device| {
        local_seq.max(device.latest_op_seq).max(device.snapshot_op_seq)
    })
}

fn update_webdav_head_device<F>(head: &mut WebDavSyncHead, device_id: &str, mut update: F)
where
    F: FnMut(&mut WebDavDeviceHead),
{
    let entry = head.devices.entry(device_id.to_string()).or_default();
    update(entry);
}

async fn fetch_webdav_sync_head(
    client: &Client,
    cfg: &CloudSyncConfig,
    head_path: &str,
) -> AppResult<Option<WebDavSyncHead>> {
    let url = webdav_url_for(cfg, head_path);
    fetch_webdav_json_resource(
        || webdav_with_auth(client.get(&url), cfg),
        404,
        "webdav GET head failed",
        "parse head json failed",
        None,
    )
    .await
}

async fn upload_webdav_sync_head(
    client: &Client,
    cfg: &CloudSyncConfig,
    head_path: &str,
    head: &WebDavSyncHead,
) -> AppResult<()> {
    let mut candidate = head.clone();

    for _ in 0..3 {
        if let Some(latest) = fetch_webdav_sync_head(client, cfg, head_path).await? {
            merge_webdav_sync_heads(&mut candidate, latest);
        }
        candidate.updated_at = candidate.updated_at.max(now_ms());

        let body = serde_json::to_vec(&candidate)
            .map_err(|e| AppError::Internal(format!("serialize head failed: {}", e)))?;
        upload_webdav_json_resource(client, cfg, head_path, body, "sync head", None).await?;

        if let Some(verified) = fetch_webdav_sync_head(client, cfg, head_path).await? {
            if webdav_sync_head_covers(&verified, &candidate) {
                return Ok(());
            }
            merge_webdav_sync_heads(&mut candidate, verified);
        }
    }

    Err(AppError::Internal(
        "webdav sync head was overwritten concurrently after 3 retries".to_string(),
    ))
}

async fn rebuild_webdav_sync_head(
    client: &Client,
    cfg: &CloudSyncConfig,
    paths: &WebDavPaths,
) -> AppResult<WebDavSyncHead> {
    let mut head = WebDavSyncHead {
        updated_at: now_ms(),
        devices: BTreeMap::new(),
    };

    // Index from bounded per-device files only — never PROPFIND the ops/ directory.
    for device_id in list_webdav_snapshot_ids(client, cfg, &paths.devices_path).await? {
        let snapshot = fetch_webdav_snapshot(client, cfg, &paths.devices_path, &device_id).await?;
        let updated_at = snapshot
            .as_ref()
            .map(|snapshot| snapshot.updated_at)
            .unwrap_or(0);
        let snapshot_op_seq = snapshot
            .as_ref()
            .map(|snapshot| snapshot.latest_op_seq)
            .unwrap_or(0);
        update_webdav_head_device(&mut head, &device_id, |device| {
            device.latest_op_seq = device.latest_op_seq.max(snapshot_op_seq);
            device.snapshot_updated_at = device.snapshot_updated_at.max(updated_at);
            device.snapshot_op_seq = device.snapshot_op_seq.max(snapshot_op_seq);
        });
    }

    for device_id in list_webdav_snapshot_ids(client, cfg, &paths.settings_path).await? {
        let updated_at =
            fetch_webdav_settings_snapshot(client, cfg, &paths.settings_path, &device_id)
                .await?
                .map(|snapshot| snapshot.updated_at)
                .unwrap_or(0);
        update_webdav_head_device(&mut head, &device_id, |device| {
            device.settings_updated_at = device.settings_updated_at.max(updated_at);
        });
    }

    Ok(head)
}

async fn ensure_head_covers_known_devices(
    client: &Client,
    cfg: &CloudSyncConfig,
    devices_path: &str,
    head: &mut WebDavSyncHead,
) -> AppResult<()> {
    for device_id in list_webdav_snapshot_ids(client, cfg, devices_path).await? {
        if head.devices.contains_key(&device_id) {
            continue;
        }
        let Some(snapshot) = fetch_webdav_snapshot(client, cfg, devices_path, &device_id).await?
        else {
            continue;
        };
        update_webdav_head_device(head, &device_id, |device| {
            device.latest_op_seq = device.latest_op_seq.max(snapshot.latest_op_seq);
            device.snapshot_updated_at = device.snapshot_updated_at.max(snapshot.updated_at);
            device.snapshot_op_seq = device.snapshot_op_seq.max(snapshot.latest_op_seq);
        });
    }
    Ok(())
}

async fn resolve_webdav_sync_head(
    app: &AppHandle,
    client: &Client,
    cfg: &CloudSyncConfig,
    paths: &WebDavPaths,
    now: i64,
) -> AppResult<WebDavSyncHead> {
    let fetched = fetch_webdav_sync_head(client, cfg, &paths.head_path).await?;
    if fetched.is_none() {
        // No head: a new or wiped sync folder. Blobs remembered as uploaded
        // may be gone, and trusting the cache would leave peers failing on
        // them forever, so upload them again.
        save_webdav_blob_cache(app, &HashMap::new());
    }
    let needs_rebuild = fetched.is_none() || should_rebuild_webdav_head(app, now);

    if !needs_rebuild {
        return Ok(fetched.unwrap_or_default());
    }

    match rebuild_webdav_sync_head(client, cfg, paths).await {
        Ok(mut rebuilt) => {
            if let Some(existing) = fetched.clone() {
                // Preserve any newer uncompacted op_seq entries already recorded on the server.
                merge_webdav_sync_heads(&mut rebuilt, existing);
            }
            let devices_changed = fetched
                .as_ref()
                .map(|existing| &existing.devices)
                != Some(&rebuilt.devices);
            if devices_changed {
                rebuilt.updated_at = now_ms();
                upload_webdav_sync_head(client, cfg, &paths.head_path, &rebuilt).await?;
            } else if let Some(existing) = fetched {
                rebuilt.updated_at = existing.updated_at;
            }
            touch_webdav_head_rebuild_at(app, now)?;
            Ok(rebuilt)
        }
        Err(err) => {
            if let Some(existing) = fetched {
                Ok(existing)
            } else {
                Err(err)
            }
        }
    }
}

async fn pull_remote_webdav_ops_from_head(
    app: &AppHandle,
    client: &Client,
    cfg: &CloudSyncConfig,
    blobs_path: &str,
    ops_path: &str,
    head: &WebDavSyncHead,
) -> AppResult<usize> {
    let mut cursor_map = load_webdav_op_cursor_map(app);
    let mut received = 0usize;

    for (device_id, device_head) in &head.devices {
        if crate::app::system::same_anon_id(device_id, &cfg.device_id) {
            continue;
        }
        if device_head.latest_op_seq <= 0 {
            continue;
        }

        let mut last_seq = cursor_map.get(device_id).copied().unwrap_or(0);
        if device_head.snapshot_op_seq > last_seq {
            // The snapshot must be applied before its compacted operations can be skipped.
            continue;
        }

        if device_head.latest_op_seq <= last_seq {
            continue;
        }

        for seq in (last_seq + 1)..=device_head.latest_op_seq {
            if cloud_sync_cancel_requested() {
                save_webdav_op_cursor_map(app, &cursor_map)?;
                return Ok(received);
            }

            let op_ref = WebDavOpRef {
                device_id: device_id.clone(),
                seq,
            };
            match fetch_webdav_ops_batch(client, cfg, ops_path, &op_ref).await? {
                Some(mut batch) if batch.device_id == op_ref.device_id => {
                    batch.entries.retain(|entry| {
                        !crate::database::has_sensitive_tag(&entry.tags)
                            && cfg.content_prefs.includes_content_type(&entry.content_type)
                    });
                    // A blob that fails here is retried via the owner's next snapshot.
                    enrich_item_blobs_after_pull(app, client, cfg, blobs_path, &mut batch.entries)
                        .await;
                    received += blocking(|| apply_remote_changes(app, &batch.entries, &cfg.content_prefs))?;
                    last_seq = last_seq.max(batch.seq).max(seq);
                    cursor_map.insert(device_id.clone(), last_seq);
                    // Save as we go: if a later batch fails, the next cycle
                    // resumes here instead of downloading these again.
                    save_webdav_op_cursor_map(app, &cursor_map)?;
                }
                Some(_) | None => {
                    // Ops are ephemeral; missing batches are expected after snapshot compaction.
                    last_seq = seq;
                }
            }
        }

        if last_seq > cursor_map.get(device_id).copied().unwrap_or(0) {
            cursor_map.insert(device_id.clone(), last_seq);
        }
    }

    save_webdav_op_cursor_map(app, &cursor_map)?;
    Ok(received)
}

/// One device's unreadable snapshot (cut short by an interrupted upload, say)
/// used to fail every sync for everyone. Skip it; a problem with the server
/// itself still fails the steps after this.
fn skip_unreadable_snapshot(device_id: &str, err: &AppError) {
    error!(">>> [CloudSync] Skipping device {}'s snapshot: {}", device_id, err);
}

async fn pull_remote_device_snapshots(
    app: &AppHandle,
    client: &Client,
    cfg: &CloudSyncConfig,
    blobs_path: &str,
    devices_path: &str,
    head: &WebDavSyncHead,
) -> AppResult<usize> {
    let mut snapshot_cursor = load_webdav_snapshot_cursor_map(app);
    let mut remote_items: Vec<CloudSyncItem> = Vec::new();
    let mut seen_devices: HashSet<String> = HashSet::new();

    let mut candidates: Vec<(String, i64)> = head
        .devices
        .iter()
        .filter_map(|(device_id, device_head)| {
            if crate::app::system::same_anon_id(device_id, &cfg.device_id)
                || device_head.snapshot_updated_at <= 0
            {
                None
            } else {
                seen_devices.insert(device_id.clone());
                Some((device_id.clone(), device_head.snapshot_updated_at))
            }
        })
        .collect();

    let mut prefetched_snapshots: HashMap<String, WebDavDeviceSnapshot> = HashMap::new();
    for device_id in list_webdav_snapshot_ids(client, cfg, devices_path).await? {
        if crate::app::system::same_anon_id(&device_id, &cfg.device_id)
            || !seen_devices.insert(device_id.clone())
        {
            continue;
        }
        match fetch_webdav_snapshot(client, cfg, devices_path, &device_id).await {
            Ok(Some(snapshot)) if snapshot.updated_at > 0 => {
                candidates.push((device_id.clone(), snapshot.updated_at));
                prefetched_snapshots.insert(device_id, snapshot);
            }
            Ok(_) => {}
            Err(err) => skip_unreadable_snapshot(&device_id, &err),
        }
    }

    candidates.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    let mut applied_snapshot_ops: Vec<(String, i64)> = Vec::new();
    let mut snapshot_digests = load_webdav_snapshot_digests(app);

    for (device_id, candidate_updated_at) in candidates.into_iter().take(MAX_REMOTE_SNAPSHOTS) {
        if cloud_sync_cancel_requested() {
            break;
        }
        let last_pulled = snapshot_cursor.get(&device_id).copied().unwrap_or(0);
        // Skip unchanged peer snapshots before issuing an HTTP GET + E2E decrypt.
        if candidate_updated_at <= last_pulled {
            continue;
        }
        let mut snapshot = if let Some(cached) = prefetched_snapshots.remove(&device_id) {
            cached
        } else {
            match fetch_webdav_snapshot(client, cfg, devices_path, &device_id).await {
                Ok(Some(snapshot)) => snapshot,
                Ok(None) => continue,
                Err(err) => {
                    skip_unreadable_snapshot(&device_id, &err);
                    continue;
                }
            }
        };
        if snapshot.updated_at <= last_pulled {
            continue;
        }

        // Types 「同步内容」 leaves out aren't downloaded, nor marked as pulled.
        snapshot.entries.retain(|entry| {
            !crate::database::has_sensitive_tag(&entry.tags)
                && cfg.content_prefs.includes_content_type(&entry.content_type)
        });
        // A changed snapshot is mostly the same entries as last time, and those
        // were applied then: skip them, and with them their blob downloads.
        let previous = snapshot_digests.remove(&device_id).unwrap_or_default();
        let mut current: HashSet<String> =
            snapshot.entries.iter().map(sync_digest_for_item).collect();
        snapshot.entries.retain(|entry| !previous.contains(&sync_digest_for_item(entry)));
        for failed in enrich_item_blobs_after_pull(app, client, cfg, blobs_path, &mut snapshot.entries).await {
            current.remove(&failed);
        }
        snapshot_digests.insert(device_id.clone(), current);
        remote_items.extend(snapshot.entries);
        snapshot_cursor.insert(device_id.clone(), snapshot.updated_at);
        if snapshot.latest_op_seq > 0 {
            applied_snapshot_ops.push((device_id, snapshot.latest_op_seq));
        }
    }

    // Persist progress only after all downloaded entries have been applied.
    remote_items.sort_by_key(|item| item.timestamp);
    let applied = blocking(|| apply_remote_changes(app, &remote_items, &cfg.content_prefs))?;
    save_webdav_snapshot_cursor_map(app, &snapshot_cursor)?;
    save_webdav_snapshot_digests(app, &snapshot_digests)?;

    if !applied_snapshot_ops.is_empty() {
        let mut op_cursor_map = load_webdav_op_cursor_map(app);
        for (dev_id, op_seq) in applied_snapshot_ops {
            let current = op_cursor_map.get(&dev_id).copied().unwrap_or(0);
            if op_seq > current {
                op_cursor_map.insert(dev_id, op_seq);
            }
        }
        save_webdav_op_cursor_map(app, &op_cursor_map)?;
    }

    Ok(applied)
}

async fn pull_remote_settings_snapshot_from_head(
    app: &AppHandle,
    client: &Client,
    cfg: &CloudSyncConfig,
    settings_path: &str,
    head: &WebDavSyncHead,
) -> AppResult<usize> {
    let db_state = app
        .try_state::<DbState>()
        .ok_or_else(|| AppError::Internal("DB state unavailable".to_string()))?;
    let last_applied_ts = db_state
        .settings_repo
        .get("cloud_sync_settings_applied_at")
        .ok()
        .flatten()
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(0);

    let Some((device_id, latest_ts)) = head
        .devices
        .iter()
        .filter(|(device_id, device_head)| {
            !crate::app::system::same_anon_id(device_id, &cfg.device_id)
                && device_head.settings_updated_at > 0
        })
        .map(|(device_id, device_head)| (device_id.clone(), device_head.settings_updated_at))
        .max_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)))
    else {
        return Ok(0);
    };

    if latest_ts <= last_applied_ts {
        return Ok(0);
    }

    let Some(snapshot) =
        fetch_webdav_settings_snapshot(client, cfg, settings_path, &device_id).await?
    else {
        return Ok(0);
    };
    if snapshot.updated_at <= last_applied_ts {
        return Ok(0);
    }

    // Take a peer's value only where it changed more recently than ours (a
    // local change not uploaded yet is stamped by the refresh first).
    let mut mtimes = refresh_setting_mtimes(app)?;
    let changed_at = |key: &str| {
        snapshot
            .key_updated_at
            .get(key)
            .copied()
            .unwrap_or(snapshot.updated_at)
    };
    let newer: HashMap<String, String> = snapshot
        .settings
        .iter()
        .filter(|(key, _)| changed_at(key) > mtimes.get(*key).map_or(0, |(_, at)| *at))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    let changed = apply_synced_settings(app, &newer)?;
    // Adopt the peer's change times, so these values don't count as local
    // changes (and get re-stamped as new) at the next refresh.
    let raw = local_syncable_raw_settings(app)?;
    for key in newer.keys() {
        if let Some(value) = raw.get(key) {
            mtimes.insert(key.clone(), (setting_fingerprint(value), changed_at(key)));
        }
    }
    save_setting_mtimes(app, &mtimes)?;
    db_state
        .settings_repo
        .set(
            "cloud_sync_settings_applied_at",
            &snapshot.updated_at.to_string(),
        )
        .map_err(AppError::from)?;
    Ok(changed)
}

async fn cleanup_local_webdav_ops(
    client: &Client,
    cfg: &CloudSyncConfig,
    ops_path: &str,
    max_seq_to_delete: i64,
) -> AppResult<usize> {
    if max_seq_to_delete <= 0 {
        return Ok(0);
    }

    let refs = list_webdav_op_refs(client, cfg, ops_path).await?;
    let mut deleted = 0usize;
    for op_ref in refs {
        if !crate::app::system::same_anon_id(&op_ref.device_id, &cfg.device_id)
            || op_ref.seq > max_seq_to_delete
        {
            continue;
        }

        let relative = format!(
            "{}/{}",
            ops_path.trim_end_matches('/'),
            webdav_ops_filename(&op_ref.device_id, op_ref.seq)
        );
        delete_webdav_resource_if_exists(client, cfg, &relative).await?;
        deleted += 1;
    }

    Ok(deleted)
}

fn should_run_periodic_snapshot(last_ts: i64, now: i64, interval_secs: i64) -> bool {
    if last_ts <= 0 {
        return true;
    }
    now.saturating_sub(last_ts) >= interval_secs.saturating_mul(1000)
}

fn should_push_webdav_snapshot(
    app: &AppHandle,
    now: i64,
    snapshot_interval_secs: i64,
    has_local_changes: bool,
) -> bool {
    let last = get_setting_i64(app, CLOUD_SYNC_WEBDAV_LAST_SNAPSHOT_PUSH_AT_KEY, 0);
    if should_run_periodic_snapshot(last, now, snapshot_interval_secs) {
        return true;
    }
    has_local_changes
        && last > 0
        && now.saturating_sub(last) >= SNAPSHOT_PUSH_MIN_INTERVAL_SECS.saturating_mul(1000)
}

/// The HTTP provider takes images inline; WebDAV uploads them as blobs.
fn inline_local_images(items: Vec<CloudSyncItem>) -> Vec<CloudSyncItem> {
    items
        .into_iter()
        .filter_map(|mut item| {
            if is_local_image_path(&item) {
                item.content = to_data_url_from_path(&item.content)?;
            }
            Some(item)
        })
        .collect()
}

async fn sync_once_http(app: &AppHandle, cfg: &CloudSyncConfig) -> AppResult<CloudSyncStatus> {
    let local_items = blocking(|| {
        collect_local_changes(app, cfg.cursor, &cfg.content_prefs).map(inline_local_images)
    })?;
    let endpoint = format!(
        "{}/api/v1/clipboard/sync",
        cfg.base_url.trim_end_matches('/')
    );
    // Only the newest timestamp is needed afterwards; moving the entries into
    // the request avoids a second copy of every inlined image.
    let local_max = local_items.iter().map(|x| x.timestamp).max().unwrap_or(cfg.cursor);
    let uploaded_items = local_items.len();
    let request = CloudSyncRequest {
        device_id: cfg.device_id.clone(),
        cursor: cfg.cursor,
        entries: local_items,
    };

    let client = build_http_client()?;
    let mut http_req = client.post(&endpoint).json(&request);
    drop(request);
    if !cfg.api_key.trim().is_empty() {
        http_req = http_req.bearer_auth(cfg.api_key.trim());
    }

    let resp = http_req
        .send()
        .await
        .map_err(|e| AppError::Network(e.to_string()))?;
    if !resp.status().is_success() {
        return Err(http_failure_error(resp, "sync endpoint failed", &endpoint).await);
    }

    let body = resp
        .json::<CloudSyncResponse>()
        .await
        .map_err(|e| invalid_sync_response("parse sync endpoint response failed", &e))?;

    let received = blocking(|| apply_remote_changes(app, &body.entries, &cfg.content_prefs))?;
    if received > 0 {
        let _ = app.emit("clipboard-changed", ());
    }
    let remote_max = body
        .entries
        .iter()
        .map(|x| x.timestamp)
        .max()
        .unwrap_or(cfg.cursor);
    let next_cursor = body
        .cursor
        .unwrap_or(cfg.cursor)
        .max(local_max)
        .max(remote_max);

    set_setting_i64(app, "cloud_sync_cursor", next_cursor)?;

    let now = now_ms();
    CLOUD_SYNC_LAST_SYNC_AT.store(now, Ordering::Relaxed);
    Ok(CloudSyncStatus {
        state: "idle".to_string(),
        running: true,
        last_sync_at: Some(now),
        last_error: None,
        uploaded_items,
        received_items: received,
    })
}

async fn sync_once_webdav(
    app: &AppHandle,
    cfg: &CloudSyncConfig,
    force_snapshot: bool,
) -> AppResult<CloudSyncStatus> {
    if cloud_sync_cancel_requested() {
        return Ok(disabled_status());
    }
    let _cycle = WebDavCycle::begin();
    let now = now_ms();
    let sync_cursor = get_setting_i64(app, "cloud_sync_cursor", 0);

    let edited_ids = blocking(|| load_edited_ids(app))?;
    let mut candidate_entries = blocking(|| fetch_syncable_entries(app, Some(sync_cursor)))?;
    blocking(|| add_edited_entries(app, &edited_ids, &mut candidate_entries))?;
    let mut candidate_items = entries_to_sync_items(
        candidate_entries,
        &cfg.content_prefs,
        &load_tag_edit_times(app, None)?,
    );
    // Deletions go out with this round's ops too; left to the next snapshot,
    // they reached other devices up to 12 hours late.
    candidate_items.extend(blocking(|| {
        collect_local_tombstones(app, &cfg.content_prefs, Some(sync_cursor))
    })?);
    let (delta_items, _) = collect_local_incremental_items(app, &candidate_items)?;

    // Turning end-to-end encryption on or off, or changing the key, makes this
    // device's files on the server unreadable to its peers (and its blob
    // names differ): upload a full snapshot and all blobs again right away.
    let e2e_fingerprint = cfg.e2e.as_ref().map(|keys| keys.fingerprint().to_string()).unwrap_or_default();
    let e2e_changed = get_setting_string(app, CLOUD_SYNC_E2E_FINGERPRINT_KEY) != e2e_fingerprint;
    if e2e_changed {
        save_webdav_blob_cache(app, &HashMap::new());
    }
    E2E_MISMATCH_SEEN.store(false, Ordering::Relaxed);

    let should_push_snapshot = force_snapshot
        || e2e_changed
        || should_push_webdav_snapshot(
            app,
            now,
            cfg.snapshot_interval_secs,
            !delta_items.is_empty(),
        );

    let local_items = if should_push_snapshot {
        blocking(|| collect_local_syncable_items(app, &cfg.content_prefs))?
    } else {
        Vec::new()
    };

    let client = build_http_client()?;
    let paths = ensure_webdav_directories(&client, cfg).await?;
    let mut sync_head = resolve_webdav_sync_head(app, &client, cfg, &paths, now).await?;
    ensure_head_covers_known_devices(&client, cfg, &paths.devices_path, &mut sync_head).await?;
    let local_seq = get_local_webdav_op_seq(app);
    let recovered_seq = op_seq_after_head(local_seq, &sync_head, &cfg.device_id);
    if recovered_seq != local_seq {
        set_local_webdav_op_seq(app, recovered_seq)?;
    }
    let mut sync_head_dirty = false;
    let mut webdav_blob_cache = load_webdav_blob_cache(app);

    repull_snapshots_if_prefs_widened(app, &cfg.content_prefs)?;
    // 1) Pull authoritative per-device snapshots every cycle (bounded devices/ listing).
    let mut received_items = pull_remote_device_snapshots(
        app,
        &client,
        cfg,
        &paths.blobs_path,
        &paths.devices_path,
        &sync_head,
    )
    .await?;

    if cloud_sync_cancel_requested() {
        return Ok(disabled_status());
    }

    // 2) Pull settings when a peer has published a newer snapshot.
    received_items += pull_remote_settings_snapshot_from_head(
        app,
        &client,
        cfg,
        &paths.settings_path,
        &sync_head,
    )
    .await?;

    // 3) Pull ephemeral incremental ops on top of snapshots.
    received_items += pull_remote_webdav_ops_from_head(
        app,
        &client,
        cfg,
        &paths.blobs_path,
        &paths.ops_path,
        &sync_head,
    )
    .await?;

    let mut uploaded_items = 0usize;
    if !delta_items.is_empty() {
        let mut next_seq = get_local_webdav_op_seq(app);
        let mut processed_delta = delta_items.clone();
        let skipped = process_items_blobs_before_push(
            &client,
            cfg,
            &paths.blobs_path,
            &mut webdav_blob_cache,
            &mut processed_delta,
        )
        .await;
        if !processed_delta.is_empty() {
            for chunk in processed_delta.chunks(WEBDAV_OP_BATCH_SIZE) {
                if cloud_sync_cancel_requested() {
                    return Ok(disabled_status());
                }
                next_seq = next_seq.saturating_add(1);
                upload_webdav_ops_batch(&client, cfg, &paths.ops_path, next_seq, chunk).await?;
            }
            set_local_webdav_op_seq(app, next_seq)?;
            let pushed = without_sync_keys(&delta_items, &skipped);
            upsert_local_sync_index(app, &pushed)?;
            uploaded_items += pushed.len();
            update_webdav_head_device(&mut sync_head, &cfg.device_id, |device| {
                device.latest_op_seq = device.latest_op_seq.max(next_seq);
            });
            sync_head_dirty = true;
        }
    }

    if cloud_sync_cancel_requested() {
        return Ok(disabled_status());
    }

    // Incremental Emoji Sync check
    if let Ok(emoji_op) = check_and_create_emoji_sync_op(app) {
        if let Some((op, sent_list)) = emoji_op {
            let next_seq = get_local_webdav_op_seq(app).saturating_add(1);
            upload_webdav_ops_batch(&client, cfg, &paths.ops_path, next_seq, &[op]).await?;
            set_local_webdav_op_seq(app, next_seq)?;
            save_emoji_base(app, &sent_list)?;
            uploaded_items += 1;
            update_webdav_head_device(&mut sync_head, &cfg.device_id, |device| {
                device.latest_op_seq = device.latest_op_seq.max(next_seq);
            });
            sync_head_dirty = true;
        }
    }

    save_webdav_blob_cache(app, &webdav_blob_cache);

    // Publish the ops before trying the snapshot: if the snapshot fails, peers
    // still see them instead of waiting for this device's next change.
    if should_push_snapshot && sync_head_dirty {
        sync_head.updated_at = now_ms();
        upload_webdav_sync_head(&client, cfg, &paths.head_path, &sync_head).await?;
    }

    if should_push_snapshot {
        if cloud_sync_cancel_requested() {
            return Ok(disabled_status());
        }
        let latest_op_seq = get_local_webdav_op_seq(app);
        // Images and large bodies go to blobs/ (uploaded once, reused via the
        // blob cache) like delta ops do; inline they made every snapshot carry
        // the whole image history as base64.
        let mut snapshot_items = local_items.clone();
        let skipped = process_items_blobs_before_push(
            &client,
            cfg,
            &paths.blobs_path,
            &mut webdav_blob_cache,
            &mut snapshot_items,
        )
        .await;
        save_webdav_blob_cache(app, &webdav_blob_cache);
        upload_webdav_snapshot(
            &client,
            cfg,
            &paths.devices_path,
            latest_op_seq,
            &snapshot_items,
        )
        .await?;
        uploaded_items += snapshot_items.len();
        update_webdav_head_device(&mut sync_head, &cfg.device_id, |device| {
            device.latest_op_seq = device.latest_op_seq.max(latest_op_seq);
            device.snapshot_updated_at = device.snapshot_updated_at.max(now_ms());
            device.snapshot_op_seq = device.snapshot_op_seq.max(latest_op_seq);
        });
        let local_settings =
            upload_webdav_settings_snapshot(app, &client, cfg, &paths.settings_path).await?;
        uploaded_items += local_settings.len();
        update_webdav_head_device(&mut sync_head, &cfg.device_id, |device| {
            device.settings_updated_at = device.settings_updated_at.max(now_ms());
        });
        sync_head_dirty = true;
        set_setting_i64(app, CLOUD_SYNC_WEBDAV_LAST_SNAPSHOT_PUSH_AT_KEY, now)?;
        set_setting_string(app, CLOUD_SYNC_E2E_FINGERPRINT_KEY, &e2e_fingerprint)?;
        let _ = cleanup_local_webdav_ops(&client, cfg, &paths.ops_path, latest_op_seq).await;
        replace_local_sync_index(
            app,
            &collapse_items_by_sync_key(&without_sync_keys(&local_items, &skipped)),
        )?;
    }

    if sync_head_dirty {
        sync_head.updated_at = now_ms();
        upload_webdav_sync_head(&client, cfg, &paths.head_path, &sync_head).await?;
        // Announce only after peers can read the committed head and its resources.
        // MQTT is best effort; a failure must not turn a successful upload into an error.
        if let Some(scope) = crate::services::sync_notifications::webdav_scope(
            &cfg.webdav_url, &cfg.webdav_username, &cfg.webdav_base_path,
        ) {
            crate::services::mqtt_sub::publish_webdav_changed(&scope, &cfg.device_id);
        }
    }

    if received_items > 0 {
        let _ = app.emit("clipboard-changed", ());
    }
    CLOUD_SYNC_LAST_SYNC_AT.store(now, Ordering::Relaxed);

    set_setting_i64(app, "cloud_sync_cursor", now)?;
    blocking(|| forget_synced_edits(app, &edited_ids))?;

    Ok(CloudSyncStatus {
        state: "idle".to_string(),
        running: true,
        last_sync_at: Some(now),
        // The sync worked, but some device's data was skipped (see open_downloaded).
        last_error: E2E_MISMATCH_SEEN
            .load(Ordering::Relaxed)
            .then(|| E2E_MISMATCH_MESSAGE.to_string()),
        uploaded_items,
        received_items,
    })
}

/// Shown in sync status; the frontend translates it by this exact text.
const E2E_MISMATCH_MESSAGE: &str = "e2e_mismatch";

async fn sync_once(
    app: &AppHandle,
    cfg: &CloudSyncConfig,
    force_snapshot: bool,
) -> AppResult<CloudSyncStatus> {
    let _run_guard = sync_run_lock().lock().await;
    if cloud_sync_cancel_requested() {
        let status = disabled_status();
        emit_status(Some(app), status.clone());
        return Ok(status);
    }

    if !cfg.enabled {
        let status = CloudSyncStatus {
            state: "disabled".to_string(),
            running: false,
            last_sync_at: None,
            last_error: None,
            uploaded_items: 0,
            received_items: 0,
        };
        emit_status(Some(app), status.clone());
        return Ok(status);
    }

    if !cloud_sync_target_ready(cfg) {
        let msg = cloud_sync_target_not_ready_message(cfg);
        let status = CloudSyncStatus {
            state: "error".to_string(),
            running: true,
            last_sync_at: None,
            last_error: Some(msg.clone()),
            uploaded_items: 0,
            received_items: 0,
        };
        emit_status(Some(app), status);
        return Err(AppError::Validation(msg));
    }

    emit_status(
        Some(app),
        CloudSyncStatus {
            state: "syncing".to_string(),
            running: true,
            last_sync_at: None,
            last_error: None,
            uploaded_items: 0,
            received_items: 0,
        },
    );

    let result = match cfg.provider {
        CloudSyncProvider::Http => sync_once_http(app, cfg).await,
        CloudSyncProvider::WebDav => sync_once_webdav(app, cfg, force_snapshot).await,
    };

    match result {
        Ok(status) => {
            emit_status(Some(app), status.clone());
            Ok(status)
        }
        Err(err) => {
            if cloud_sync_cancel_requested() {
                let status = disabled_status();
                emit_status(Some(app), status.clone());
                return Ok(status);
            }
            emit_status(
                Some(app),
                CloudSyncStatus {
                    state: "error".to_string(),
                    running: true,
                    last_sync_at: None,
                    last_error: Some(format!("[{}] {}", cfg.provider.as_str(), err)),
                    uploaded_items: 0,
                    received_items: 0,
                },
            );
            Err(err)
        }
    }
}

struct CloudSyncTaskGuard;

impl Drop for CloudSyncTaskGuard {
    fn drop(&mut self) {
        CLOUD_SYNC_TASK_ACTIVE.store(false, Ordering::Relaxed);
    }
}

pub fn get_cloud_sync_status() -> CloudSyncStatus {
    if let Ok(guard) = status_store().lock() {
        guard.clone()
    } else {
        CloudSyncStatus {
            state: "error".to_string(),
            running: false,
            last_sync_at: None,
            last_error: Some("status lock poisoned".to_string()),
            uploaded_items: 0,
            received_items: 0,
        }
    }
}

pub fn start_cloud_sync_client(app: AppHandle) {
    if CLOUD_SYNC_TASK_ACTIVE.swap(true, Ordering::Relaxed) {
        return;
    }

    tauri::async_runtime::spawn(async move {
        let _guard = CloudSyncTaskGuard;

        loop {
            if cloud_sync_cancel_requested() {
                emit_status(Some(&app), disabled_status());
                break;
            }

            let requested = CLOUD_SYNC_REQUESTED.swap(false, Ordering::Relaxed);
            let cfg = match get_config(&app) {
                Some(c) => c,
                None => {
                    emit_status(
                        Some(&app),
                        CloudSyncStatus {
                            state: "disabled".to_string(),
                            running: false,
                            last_sync_at: None,
                            last_error: None,
                            uploaded_items: 0,
                            received_items: 0,
                        },
                    );
                    if cloud_sync_cancel_requested() {
                        break;
                    }
                    sleep(Duration::from_secs(5)).await;
                    continue;
                }
            };

            let now = now_ms();
            let backoff_until = CLOUD_SYNC_BACKOFF_UNTIL.load(Ordering::Relaxed);
            if backoff_until > now {
                let remaining_secs = (backoff_until - now) / 1000;
                if remaining_secs > 0 {
                    emit_status(
                        Some(&app),
                        CloudSyncStatus {
                            state: "idle".to_string(),
                            running: true,
                            last_sync_at: None,
                            last_error: Some(
                                "rate limited by WebDAV server, retrying later".to_string(),
                            ),
                            uploaded_items: 0,
                            received_items: 0,
                        },
                    );
                    if cloud_sync_cancel_requested() {
                        emit_status(Some(&app), disabled_status());
                        break;
                    }
                    sleep(Duration::from_secs(5)).await;
                    continue;
                }
            }

            if !cfg.enabled || !cloud_sync_target_ready(&cfg) {
                if !cfg.enabled {
                    emit_status(
                        Some(&app),
                        CloudSyncStatus {
                            state: "disabled".to_string(),
                            running: false,
                            last_sync_at: None,
                            last_error: None,
                            uploaded_items: 0,
                            received_items: 0,
                        },
                    );
                } else {
                    emit_status(
                        Some(&app),
                        CloudSyncStatus {
                            state: "error".to_string(),
                            running: false,
                            last_sync_at: None,
                            last_error: Some(cloud_sync_target_not_ready_message(&cfg)),
                            uploaded_items: 0,
                            received_items: 0,
                        },
                    );
                }
            } else if cfg.auto_sync || requested {
                let result = sync_once(&app, &cfg, false).await;
                if result.is_ok() {
                    CLOUD_SYNC_CONSECUTIVE_FAILURES.store(0, Ordering::Relaxed);
                } else {
                    CLOUD_SYNC_CONSECUTIVE_FAILURES.fetch_add(1, Ordering::Relaxed);
                }
                if let Err(e) = result {
                    emit_status(
                        Some(&app),
                        CloudSyncStatus {
                            state: "error".to_string(),
                            running: true,
                            last_sync_at: None,
                            last_error: Some(e.to_string()),
                            uploaded_items: 0,
                            received_items: 0,
                        },
                    );
                }
            } else {
                emit_status(
                    Some(&app),
                    CloudSyncStatus {
                        state: "idle".to_string(),
                        running: true,
                        last_sync_at: None,
                        last_error: None,
                        uploaded_items: 0,
                        received_items: 0,
                    },
                );
            }

            if cloud_sync_cancel_requested() {
                emit_status(Some(&app), disabled_status());
                break;
            }

            let failures = CLOUD_SYNC_CONSECUTIVE_FAILURES.load(Ordering::Relaxed);
            let interval = cfg.auto_sync.then(|| {
                Duration::from_secs(cfg.interval_secs.clamp(MIN_INTERVAL_SECS, MAX_INTERVAL_SECS))
                    .max(failure_backoff(failures))
            });
            wait_for_sync_trigger(
                &CLOUD_SYNC_REQUESTED, &CLOUD_SYNC_CANCEL_REQUESTED, sync_wake_signal(), interval,
            ).await;

            if cloud_sync_cancel_requested() {
                emit_status(Some(&app), disabled_status());
                break;
            }
        }

        // Allow a subsequent start/restart to spawn a fresh task.
        CLOUD_SYNC_CANCEL_REQUESTED.store(false, Ordering::Relaxed);
    });
}

pub fn restart_cloud_sync_client(app: AppHandle) {
    // Request current loop exit, then start a fresh task and sync once.
    CLOUD_SYNC_CANCEL_REQUESTED.store(true, Ordering::Relaxed);
    CLOUD_SYNC_REQUESTED.store(false, Ordering::Relaxed);
    sync_wake_signal().notify_one();

    tauri::async_runtime::spawn(async move {
        // Wait briefly for the active loop to observe cancel and drop.
        for _ in 0..30 {
            if !CLOUD_SYNC_TASK_ACTIVE.load(Ordering::Relaxed) {
                break;
            }
            sleep(Duration::from_millis(100)).await;
        }
        CLOUD_SYNC_CANCEL_REQUESTED.store(false, Ordering::Relaxed);
        CLOUD_SYNC_REQUESTED.store(true, Ordering::Relaxed);
        start_cloud_sync_client(app.clone());
        sync_wake_signal().notify_one();
    });
}

pub fn request_cloud_sync(app: AppHandle) {
    let Some(cfg) = get_config(&app) else {
        return;
    };
    if !cfg.enabled
        || !cfg.auto_sync
        || !cloud_sync_target_ready(&cfg)
        || cloud_sync_cancel_requested()
    {
        return;
    }
    CLOUD_SYNC_REQUESTED.store(true, Ordering::Relaxed);
    start_cloud_sync_client(app);
    sync_wake_signal().notify_one();
}

pub fn notification_identity(app: &AppHandle) -> Option<(String, String)> {
    let cfg = get_config(app)?;
    if !cfg.enabled
        || !cfg.auto_sync
        || cfg.provider != CloudSyncProvider::WebDav
        || !cloud_sync_target_ready(&cfg)
    {
        return None;
    }
    let scope = crate::services::sync_notifications::webdav_scope(
        &cfg.webdav_url,
        &cfg.webdav_username,
        &cfg.webdav_base_path,
    )?;
    Some((scope, cfg.device_id))
}

pub fn stop_cloud_sync_client(app: AppHandle) {
    CLOUD_SYNC_CANCEL_REQUESTED.store(true, Ordering::Relaxed);
    sync_wake_signal().notify_one();
    emit_status(Some(&app), disabled_status());
}

pub async fn cloud_sync_now(app: AppHandle) -> AppResult<CloudSyncStatus> {
    let current = get_cloud_sync_status();
    if current.state == "syncing" {
        return Ok(current);
    }
    CLOUD_SYNC_CANCEL_REQUESTED.store(false, Ordering::Relaxed);
    let cfg =
        get_config(&app).ok_or_else(|| AppError::Internal("DB state unavailable".to_string()))?;
    sync_once(&app, &cfg, true).await
}

/// The favorites op to send, with the list to record as synced once it's sent.
fn check_and_create_emoji_sync_op(app: &AppHandle) -> AppResult<Option<(CloudSyncItem, Vec<String>)>> {
    let db_state = app
        .try_state::<DbState>()
        .ok_or_else(|| AppError::Internal("DB unavailable".to_string()))?;

    let emoji_prefs = db_state
        .settings_repo
        .get("cloud_sync_content_prefs")
        .ok()
        .flatten()
        .map(|raw| serde_json::from_str::<CloudSyncContentPrefs>(&raw).unwrap_or_default())
        .unwrap_or_default();
    if !emoji_prefs.emoji {
        return Ok(None);
    }

    let emoji_json = db_state
        .settings_repo
        .get(EMOJI_FAVORITES_SETTING_KEY)
        .ok()
        .flatten()
        .unwrap_or_default();
    let mut local: Vec<String> = serde_json::from_str(&emoji_json).unwrap_or_default();
    local.sort();
    local.dedup();
    // Only what changed here since the last sync goes out: a new device's
    // empty list must not count as removing everyone's favorites.
    if local == load_emoji_base(app) {
        return Ok(None);
    }

    let local_json = serde_json::to_string(&local).unwrap_or_else(|_| "[]".to_string());
    let Some(sync_payload) = encode_emoji_favorites_setting(&local_json) else {
        return Ok(None);
    };

    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    use std::hash::{Hash, Hasher};
    sync_payload.hash(&mut hasher);
    let current_hash = hasher.finish() as i64;

    let timestamp = now_ms();
    Ok(Some((CloudSyncItem {
        content_type: "emoji_sync".to_string(),
        content: sync_payload,
        content_hash: current_hash,
        deleted_at: 0,
        html_content: None,
        content_blob_hash: None,
        html_blob_hash: None,
        source_app: "TieZ".to_string(),
        timestamp,
        created_at: timestamp,
        last_used_at: 0,
        sort_at: timestamp,
        preview: "⭐ Emoji Sync".to_string(),
        is_pinned: false,
        pinned_order: 0,
        tags: vec![],
        use_count: 0,
        tags_updated_at: 0,
    }, local)))
}

fn merge_remote_emojis(app: &AppHandle, remote_json: &str) -> AppResult<()> {
    let db_state = app
        .try_state::<DbState>()
        .ok_or_else(|| AppError::Internal("DB unavailable".to_string()))?;
    let local_json = db_state
        .settings_repo
        .get(EMOJI_FAVORITES_SETTING_KEY)
        .ok()
        .flatten()
        .unwrap_or_default();

    let local_paths = if local_json.trim().is_empty() || local_json == "[]" {
        Vec::new()
    } else {
        materialize_emoji_favorite_paths(app, &local_json)?
    };
    let remote_paths = materialize_emoji_favorite_paths(app, remote_json)?;
    let normalized_local_json = serde_json::to_string(&local_paths).unwrap_or_default();
    let merged_paths = merge_favorites(&load_emoji_base(app), &local_paths, &remote_paths);

    if merged_paths != local_paths || normalized_local_json != local_json {
        let new_json = serde_json::to_string(&merged_paths).unwrap_or_default();
        db_state
            .settings_repo
            .set(EMOJI_FAVORITES_SETTING_KEY, &new_json)
            .map_err(AppError::from)?;
        let _ = app.emit("settings-changed", ());
    }
    // The sync knows the sender's list now. What differs from it here (local
    // changes not sent yet) goes out next time; nothing else echoes back.
    save_emoji_base(app, &remote_paths)
}

/// Favorites both sides kept since `base`, plus what either side added: a
/// favorite removed on one device stays removed (a plain union brought it back).
fn merge_favorites(base: &[String], local: &[String], remote: &[String]) -> Vec<String> {
    let base: HashSet<&String> = base.iter().collect();
    let local_set: HashSet<&String> = local.iter().collect();
    let remote_set: HashSet<&String> = remote.iter().collect();
    let mut merged: Vec<String> = local
        .iter()
        .filter(|path| !base.contains(path) || remote_set.contains(path))
        .chain(remote.iter().filter(|path| !base.contains(path) || local_set.contains(path)))
        .cloned()
        .collect();
    merged.sort();
    merged.dedup();
    merged
}

fn load_emoji_base(app: &AppHandle) -> Vec<String> {
    serde_json::from_str(&get_setting_string(app, CLOUD_SYNC_EMOJI_BASE_KEY)).unwrap_or_default()
}

fn save_emoji_base(app: &AppHandle, paths: &[String]) -> AppResult<()> {
    let json = serde_json::to_string(paths).map_err(|e| AppError::Internal(e.to_string()))?;
    set_setting_string(app, CLOUD_SYNC_EMOJI_BASE_KEY, &json)
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn requests_wake_a_waiter_without_consuming_the_pending_request() {
        use super::*;
        let requested = AtomicBool::new(false);
        let cancelled = AtomicBool::new(false);
        let signal = tokio::sync::Notify::new();
        let wait = wait_for_sync_trigger(
            &requested,
            &cancelled,
            &signal,
            Some(Duration::from_secs(120)),
        );
        let trigger = async {
            tokio::task::yield_now().await;
            requested.store(true, Ordering::Relaxed);
            signal.notify_one();
        };
        tokio::time::timeout(Duration::from_secs(1), async {
            tokio::join!(wait, trigger);
        })
        .await
        .unwrap();
        assert!(requested.load(Ordering::Relaxed));
    }

    #[test]
    fn a_removed_emoji_favorite_stays_removed() {
        use super::merge_favorites;
        let list = |items: &[&str]| items.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let base = list(&["a", "b", "c"]);

        // Removed on the other device, added here: both kept.
        assert_eq!(merge_favorites(&base, &list(&["a", "b", "c", "d"]), &list(&["a", "c"])), list(&["a", "c", "d"]));
        // Removed here; the other device still has it: stays removed.
        assert_eq!(merge_favorites(&base, &list(&["a"]), &base), list(&["a"]));
        // A device that never synced takes everything.
        assert_eq!(merge_favorites(&[], &[], &base), base);
    }

    #[tokio::test]
    async fn stale_wake_permits_do_not_start_extra_syncs_and_polling_still_runs() {
        use super::*;
        let requested = AtomicBool::new(false);
        let cancelled = AtomicBool::new(false);
        let signal = tokio::sync::Notify::new();
        signal.notify_one(); // A request already consumed by the running sync.
        assert!(tokio::time::timeout(
            Duration::from_millis(30),
            wait_for_sync_trigger(&requested, &cancelled, &signal, None),
        )
        .await
        .is_err());
        tokio::time::timeout(
            Duration::from_secs(1),
            wait_for_sync_trigger(
                &requested,
                &cancelled,
                &signal,
                Some(Duration::from_millis(10)),
            ),
        )
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn stop_wakes_manual_mode_and_already_pending_requests_return_immediately() {
        use super::*;
        let requested = AtomicBool::new(true);
        let cancelled = AtomicBool::new(false);
        let signal = tokio::sync::Notify::new();
        tokio::time::timeout(
            Duration::from_secs(1),
            wait_for_sync_trigger(&requested, &cancelled, &signal, None),
        )
        .await
        .unwrap();
        requested.store(false, Ordering::Relaxed);
        let stop = async {
            tokio::task::yield_now().await;
            cancelled.store(true, Ordering::Relaxed);
            signal.notify_one();
        };
        tokio::time::timeout(Duration::from_secs(1), async {
            tokio::join!(
                wait_for_sync_trigger(&requested, &cancelled, &signal, None),
                stop
            );
        })
        .await
        .unwrap();
    }
    #[test]
    fn device_ids_stay_local() {
        // Synced, every device would share one id.
        for key in ["app.anon_id", "app.ping_id"] {
            assert!(!super::is_setting_sync_eligible(key));
        }
    }
    #[test]
    fn sensitive_settings_and_tags_stay_local() {
        for key in [
            "mqtt_password",
            "mqtt_username",
            "mqtt_tls_insecure",
            "mqtt_server",
            "mqtt_topic",
            "app.privacy_protection",
            "ai_profiles",
            "cloud_sync_api_key",
            "cloud_sync_webdav_password",
        ] {
            assert!(!super::is_setting_sync_eligible(key));
        }
        for tag in ["sensitive", "密码", "password", "PASSWORD"] {
            assert!(crate::database::has_sensitive_tag(&[tag.to_string()]));
        }
        assert!(super::is_setting_sync_eligible("app.theme"));
        // Per device: a Windows peer's 「后台启动」 must not hide a Mac's window.
        assert!(!super::is_setting_sync_eligible("app.silent_start"));
        assert!(!super::is_setting_sync_eligible(crate::app::setup::SILENT_START_MAC_RESET_KEY));
    }
    #[test]
    fn shortcuts_stay_local() {
        for key in [
            "app.hotkey",
            "app.sequential_hotkey",
            "app.plain_paste_hotkey",
            "app.rich_paste_hotkey",
            "app.search_hotkey",
            "app.quick_paste_modifier",
            "app.use_win_v_shortcut",
            "app.pre_win_v_hotkey",
        ] {
            assert!(!super::is_setting_sync_eligible(key), "{key}");
        }
    }
    #[test]
    fn settings_of_this_computer_stay_local_and_preferences_sync() {
        for key in [
            "app.custom_background",
            "app.custom_background_opacity",
            "app.text",
            "app.rich_text",
            "app.image",
            "app.video",
            "app.code",
            "app.url",
            "app.app_cleanup_policies",
            "app.paste_method",
            "app.hide_dock_icon",
            "app.hide_tray_icon",
            "app.edge_docking",
            "app.window_pinned",
            "app.receive_beta_updates",
            crate::database::AUTOSTART_PENDING_KEY,
        ] {
            assert!(!super::is_setting_sync_eligible(key), "{key}");
        }
        for key in [
            "app.theme",
            "app.color_mode",
            "app.language",
            "app.clipboard_item_font_size",
            "app.compact_mode",
            "app.sound_enabled",
            "app.persistent_limit",
            "app.cleanup_rules",
        ] {
            assert!(super::is_setting_sync_eligible(key), "{key}");
        }
    }
    #[test]
    fn a_named_phone_entry_syncs_with_its_name() {
        // As the phone app writes it (tiez-mobile localEntryToCloudItem).
        let item: super::CloudSyncItem = serde_json::from_value(serde_json::json!({
            "content_type":"text","content":"hi","source_app":"mobile:工作机",
            "timestamp":1,"preview":"hi","tags":[]
        })).unwrap();
        let kept = super::drop_invalid_sync_items(&[item]);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].source_app, "mobile:工作机");
    }
    #[test]
    fn sensitive_entries_are_excluded_from_snapshots_and_deltas() {
        let mut entry: crate::domain::models::ClipboardEntry = serde_json::from_value(serde_json::json!({
            "id":1,"content_type":"text","content":"example","source_app":"test",
            "timestamp":1,"preview":"example","is_pinned":false
        })).unwrap();
        let prefs: super::CloudSyncContentPrefs = serde_json::from_str("{}").unwrap();
        assert_eq!(super::entries_to_sync_items(vec![entry.clone()], &prefs, &std::collections::HashMap::new()).len(), 1);
        for tag in ["sensitive", "密码", "password"] {
            entry.tags = vec![tag.into()];
            assert!(super::entries_to_sync_items(vec![entry.clone()], &prefs, &std::collections::HashMap::new()).is_empty());
        }
    }
    use super::{
        merge_webdav_sync_heads, normalize_item_for_sync, rewrite_rich_html_resources_for_sync,
        webdav_sync_head_covers, CloudSyncItem, WebDavDeviceHead, WebDavSyncHead,
        RICH_IMAGE_FALLBACK_PREFIX, RICH_IMAGE_FALLBACK_SUFFIX,
    };
    use std::collections::BTreeMap;
    use std::fs;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    const TEST_PNG_BYTES: &[u8] = &[
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 6,
        0, 0, 0, 31, 21, 196, 137, 0, 0, 0, 13, 73, 68, 65, 84, 120, 156, 99, 248, 15, 4, 0, 9,
        251, 3, 253, 160, 164, 95, 122, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    ];

    fn make_temp_dir(name: &str) -> PathBuf {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("tiez-cloud-sync-{name}-{unique}"));
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn rewrite_rich_html_resources_for_sync_inlines_local_images_and_fallbacks() {
        let dir = make_temp_dir("rich-html");
        let image_path = dir.join("inline.png");
        fs::write(&image_path, TEST_PNG_BYTES).expect("write test png");

        let image_path_str = image_path.to_string_lossy().replace('\\', "/");
        let html = format!(
            "<div><img src=\"file://{}\"></div>\n{}{}{}",
            image_path_str, RICH_IMAGE_FALLBACK_PREFIX, image_path_str, RICH_IMAGE_FALLBACK_SUFFIX
        );

        let rewritten = rewrite_rich_html_resources_for_sync(&html);

        assert!(rewritten.contains("src=\"data:image/png;base64,"));
        assert!(rewritten.contains(RICH_IMAGE_FALLBACK_PREFIX));
        assert!(rewritten.contains("data:image/png;base64,"));
        assert!(!rewritten.contains(&format!("file://{}", image_path_str)));

        let _ = fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_blob_the_server_refuses_leaves_out_its_item_not_the_push() {
        use super::*;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        // A WebDAV server that refuses bodies over 40 KB, as nginx does with 413.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let mut chunk = [0u8; 16 * 1024];
                    let head_end = loop {
                        let n = socket.read(&mut chunk).await.unwrap_or(0);
                        if n == 0 {
                            return;
                        }
                        buf.extend_from_slice(&chunk[..n]);
                        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            break i + 4;
                        }
                    };
                    let head = String::from_utf8_lossy(&buf[..head_end]).to_ascii_lowercase();
                    let length: usize = head
                        .lines()
                        .find_map(|line| line.strip_prefix("content-length:"))
                        .and_then(|value| value.trim().parse().ok())
                        .unwrap_or(0);
                    while buf.len() < head_end + length {
                        let n = socket.read(&mut chunk).await.unwrap_or(0);
                        if n == 0 {
                            return;
                        }
                        buf.extend_from_slice(&chunk[..n]);
                    }
                    let status = if head.starts_with("put ") && length > 40 * 1024 {
                        "413 Payload Too Large"
                    } else {
                        "201 Created"
                    };
                    let response =
                        format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                    let _ = socket.write_all(response.as_bytes()).await;
                });
            }
        });

        let cfg = CloudSyncConfig {
            enabled: true,
            auto_sync: true,
            provider: CloudSyncProvider::WebDav,
            base_url: String::new(),
            api_key: String::new(),
            device_id: "test-device".to_string(),
            interval_secs: 120,
            snapshot_interval_secs: 0,
            cursor: 0,
            webdav_url: format!("http://{addr}"),
            webdav_username: String::new(),
            webdav_password: String::new(),
            webdav_base_path: "tiez-sync".to_string(),
            content_prefs: CloudSyncContentPrefs::default(),
            e2e: None,
        };
        let item = |content: String| CloudSyncItem {
            content_type: "text".to_string(),
            preview: content.chars().take(20).collect(),
            content,
            content_hash: 0,
            deleted_at: 0,
            html_content: None,
            content_blob_hash: None,
            html_blob_hash: None,
            source_app: "Test".to_string(),
            timestamp: 1,
            created_at: 1,
            last_used_at: 0,
            sort_at: 1,
            is_pinned: false,
            tags: vec![],
            use_count: 0,
            pinned_order: 0,
            tags_updated_at: 0,
        };
        let refused = item("a".repeat(60 * 1024));
        let refused_key = sync_key_for_item(&refused).unwrap();
        let mut items = vec![refused, item("b".repeat(20 * 1024)), item("small".to_string())];
        let _ = rustls::crypto::ring::default_provider().install_default();
        let client = reqwest::Client::builder().no_proxy().build().unwrap();

        let skipped = process_items_blobs_before_push(
            &client,
            &cfg,
            "tiez-sync/blobs",
            &mut HashMap::new(),
            &mut items,
        )
        .await;

        assert_eq!(skipped, HashSet::from([refused_key]));
        assert_eq!(items.len(), 2);
        assert!(items[0].content_blob_hash.is_some() && items[0].content.is_empty());
        assert_eq!(items[1].content, "small");
    }

    #[test]
    fn one_enveloped_item_does_not_reject_the_batch() {
        let item = |content: &str| CloudSyncItem {
            content_type: "text".to_string(),
            content: content.to_string(),
            content_hash: 0,
            deleted_at: 0,
            html_content: None,
            content_blob_hash: None,
            html_blob_hash: None,
            source_app: "Test".to_string(),
            timestamp: 1,
            created_at: 1,
            last_used_at: 0,
            sort_at: 1,
            preview: content.to_string(),
            is_pinned: false,
            tags: vec![],
            use_count: 0,
            pinned_order: 0,
            tags_updated_at: 0,
        };
        let batch = [item("keep me"), item("plain: looks like an envelope"), item("me too")];

        let kept = super::drop_invalid_sync_items(&batch);

        let contents: Vec<&str> = kept.iter().map(|item| item.content.as_str()).collect();
        assert_eq!(contents, ["keep me", "me too"]);
    }

    #[test]
    fn turning_a_content_type_on_widens_the_sync() {
        let prefs = |image: bool| super::CloudSyncContentPrefs { text: true, image, file_path: true, emoji: true };

        assert!(prefs(true).widens(&prefs(false)));
        assert!(!prefs(false).widens(&prefs(true)));
        assert!(!prefs(true).widens(&prefs(true)));
    }

    #[test]
    fn normalize_item_for_sync_rewrites_rich_html_local_resources() {
        let dir = make_temp_dir("normalize-item");
        let image_path = dir.join("entry.png");
        fs::write(&image_path, TEST_PNG_BYTES).expect("write test png");

        let item = CloudSyncItem {
            content_type: "rich_text".to_string(),
            content: "hello".to_string(),
            content_hash: 0,
            deleted_at: 0,
            html_content: Some(format!(
                "<p>Hello</p><img src=\"{}\">",
                image_path.to_string_lossy()
            )),
            content_blob_hash: None,
            html_blob_hash: None,
            source_app: "Test".to_string(),
            timestamp: 1,
            created_at: 1,
            last_used_at: 0,
            sort_at: 1,
            preview: "hello".to_string(),
            is_pinned: false,
            tags: vec![],
            use_count: 0,
            pinned_order: 0,
            tags_updated_at: 0,
        };

        let normalized = normalize_item_for_sync(item).expect("normalized item");
        let html = normalized.html_content.expect("html content");

        assert!(html.contains("src=\"data:image/png;base64,"));
        assert!(!html.contains("entry.png"));

        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn the_op_counter_catches_up_with_the_head_after_a_reset() {
        use super::*;
        let mut head = WebDavSyncHead::default();
        update_webdav_head_device(&mut head, "mac", |device| {
            device.latest_op_seq = 40;
            device.snapshot_op_seq = 38;
        });

        assert_eq!(op_seq_after_head(0, &head, "mac"), 40);
        assert_eq!(op_seq_after_head(55, &head, "mac"), 55);
        assert_eq!(op_seq_after_head(3, &head, "new-device"), 3);
    }

    #[test]
    fn merging_webdav_heads_preserves_each_devices_high_water_marks() {
        let mut base = WebDavSyncHead {
            updated_at: 10,
            devices: BTreeMap::from([(
                "desktop".to_string(),
                WebDavDeviceHead {
                    latest_op_seq: 4,
                    snapshot_updated_at: 8,
                    snapshot_op_seq: 3,
                    settings_updated_at: 5,
                },
            )]),
        };
        let incoming = WebDavSyncHead {
            updated_at: 12,
            devices: BTreeMap::from([
                (
                    "desktop".to_string(),
                    WebDavDeviceHead {
                        latest_op_seq: 2,
                        snapshot_updated_at: 9,
                        snapshot_op_seq: 5,
                        settings_updated_at: 1,
                    },
                ),
                ("mobile".to_string(), WebDavDeviceHead::default()),
            ]),
        };

        merge_webdav_sync_heads(&mut base, incoming);

        let desktop = &base.devices["desktop"];
        assert_eq!(desktop.latest_op_seq, 4);
        assert_eq!(desktop.snapshot_updated_at, 9);
        assert_eq!(desktop.snapshot_op_seq, 5);
        assert_eq!(desktop.settings_updated_at, 5);
        assert!(base.devices.contains_key("mobile"));
        assert!(webdav_sync_head_covers(&base, &base.clone()));
    }
}
