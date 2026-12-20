use super::{ClipboardImporter, ImportCandidate, ImportedClip};
use crate::services::clipboard::{derive_rich_text_content, detect_content_type};
use base64::Engine;
use rusqlite::{Connection, OpenFlags};
use std::collections::HashSet;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

const PAGE_SIZE: i64 = 250;
const MAX_EXTRACTED_FILES: usize = 500_000;
const MAX_ZIP_TOTAL_BYTES: u64 = 16 * 1024 * 1024 * 1024;
const MAX_ZIP_ENTRY_BYTES: u64 = 8 * 1024 * 1024 * 1024;
const MAX_IMAGE_BYTES: u64 = 64 * 1024 * 1024;

pub struct QuickClipboardImporter;

#[derive(Debug, Clone)]
struct QcRow {
    content: String,
    html_content: Option<String>,
    content_type: String,
    image_id: Option<String>,
    item_order: i64,
    is_pinned: bool,
    paste_count: i64,
    source_app: Option<String>,
    created_at: i64,
    updated_at: i64,
    // Favorites only.
    title: String,
    group_name: String,
    is_favorite: bool,
}

/// A prepared source: the database to read plus the directory image files
/// live under (`clipboard_images/` sits below it). For ZIP exports this is a
/// temp directory that is removed on drop.
struct PreparedSource {
    db_path: PathBuf,
    base_dir: PathBuf,
    temp_dir: Option<PathBuf>,
}

impl Drop for PreparedSource {
    fn drop(&mut self) {
        if let Some(dir) = &self.temp_dir {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

impl ClipboardImporter for QuickClipboardImporter {
    fn name(&self) -> &'static str {
        "QuickClipboard"
    }

    fn can_import(&self, path: &Path) -> Result<bool, String> {
        if is_zip(path) {
            return Ok(zip_contains_database(path));
        }
        let conn = open_read_only(path)?;
        Ok(has_clipboard_table(&conn)?)
    }

    fn visit_clips(
        &self,
        path: &Path,
        visitor: &mut dyn FnMut(ImportedClip),
    ) -> Result<(), String> {
        let source = prepare_source(path)?;
        let conn = open_read_only(&source.db_path)?;
        if !has_clipboard_table(&conn)? {
            return Err("文件不是受支持的 QuickClipboard 数据库".to_string());
        }
        conn.execute_batch("BEGIN DEFERRED TRANSACTION")
            .map_err(|error| format!("无法创建 QuickClipboard 只读快照：{error}"))?;
        let result = visit_snapshot(&conn, &source, visitor);
        let _ = conn.execute_batch("ROLLBACK");
        result
    }
}

fn is_zip(path: &Path) -> bool {
    if path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
    {
        return true;
    }
    let mut magic = [0u8; 2];
    std::fs::File::open(path)
        .and_then(|mut file| file.read_exact(&mut magic))
        .is_ok()
        && &magic == b"PK"
}

fn zip_contains_database(path: &Path) -> bool {
    let Ok(file) = std::fs::File::open(path) else {
        return false;
    };
    let Ok(mut archive) = zip::ZipArchive::new(file) else {
        return false;
    };
    (0..archive.len()).any(|index| {
        archive
            .by_index(index)
            .ok()
            .and_then(|entry| entry.enclosed_name())
            .is_some_and(|name| {
                name.file_name()
                    .and_then(|value| value.to_str())
                    .is_some_and(|value| value.eq_ignore_ascii_case("quickclipboard.db"))
            })
    })
}

fn prepare_source(path: &Path) -> Result<PreparedSource, String> {
    if !is_zip(path) {
        let base_dir = path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        return Ok(PreparedSource {
            db_path: path.to_path_buf(),
            base_dir,
            temp_dir: None,
        });
    }

    let file = std::fs::File::open(path)
        .map_err(|error| format!("无法打开 {}：{error}", path.display()))?;
    let mut archive =
        zip::ZipArchive::new(file).map_err(|error| format!("不是有效的 ZIP 导出包：{error}"))?;
    // No cap on total entries: real exports carry tens of thousands of
    // app-icon files we skip. Only extracted files are capped below.

    let temp_dir = std::env::temp_dir().join(format!(
        "tiez-quickclipboard-import-{}",
        uuid::Uuid::new_v4()
    ));
    std::fs::create_dir_all(&temp_dir).map_err(|error| error.to_string())?;
    let prepared = PreparedSource {
        db_path: temp_dir.join("quickclipboard.db"),
        base_dir: temp_dir.clone(),
        temp_dir: Some(temp_dir.clone()),
    };

    let mut total_bytes = 0u64;
    let mut extracted_files = 0usize;
    let mut found_database = false;
    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|error| format!("无法读取导出包：{error}"))?;
        if entry.is_dir() {
            continue;
        }
        // enclosed_name rejects absolute paths and `..` traversal.
        let Some(enclosed) = entry.enclosed_name() else {
            continue;
        };
        let normalized = enclosed.to_string_lossy().replace('\\', "/");
        let lower = normalized.to_ascii_lowercase();
        let is_database = enclosed
            .file_name()
            .and_then(|value| value.to_str())
            .is_some_and(|value| value.eq_ignore_ascii_case("quickclipboard.db"));
        let is_image = lower.contains("clipboard_images/");
        if !is_database && !is_image {
            continue;
        }
        extracted_files += 1;
        if extracted_files > MAX_EXTRACTED_FILES {
            return Err("QuickClipboard 导出包中图片数量过多".to_string());
        }
        if entry.size() > MAX_ZIP_ENTRY_BYTES {
            if is_database {
                return Err("QuickClipboard 数据库过大".to_string());
            }
            // Oversized image: skip it instead of failing the whole import.
            continue;
        }
        total_bytes = total_bytes.saturating_add(entry.size());
        if total_bytes > MAX_ZIP_TOTAL_BYTES {
            return Err("QuickClipboard 导出包解压后过大".to_string());
        }

        let destination = if is_database {
            found_database = true;
            prepared.db_path.clone()
        } else {
            // Keep only `clipboard_images/<file>` below the temp dir.
            let suffix = &normalized[lower.find("clipboard_images/").unwrap()..];
            temp_dir.join(suffix)
        };
        if let Some(parent) = destination.parent() {
            std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        let mut bytes = Vec::with_capacity(entry.size() as usize);
        entry
            .read_to_end(&mut bytes)
            .map_err(|error| format!("读取导出包文件失败：{error}"))?;
        std::fs::write(&destination, bytes).map_err(|error| error.to_string())?;
    }

    if !found_database {
        return Err("导出包里没有 quickclipboard.db".to_string());
    }
    Ok(prepared)
}

fn open_read_only(path: &Path) -> Result<Connection, String> {
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|error| format!("无法只读打开 {}：{error}", path.display()))?;
    conn.busy_timeout(std::time::Duration::from_secs(5))
        .map_err(|error| error.to_string())?;
    Ok(conn)
}

fn table_exists(conn: &Connection, table: &str) -> Result<bool, String> {
    conn.query_row(
        "SELECT EXISTS(
            SELECT 1 FROM sqlite_master
            WHERE type = 'table' AND name = ?1 COLLATE NOCASE
        )",
        [table],
        |row| row.get(0),
    )
    .map_err(|error| error.to_string())
}

fn table_columns(conn: &Connection, table: &str) -> Result<HashSet<String>, String> {
    let mut statement = conn
        .prepare(&format!("PRAGMA table_info(\"{table}\")"))
        .map_err(|error| error.to_string())?;
    let rows = statement
        .query_map([], |row| row.get::<_, String>(1))
        .map_err(|error| error.to_string())?;
    rows.map(|row| row.map(|name| name.to_ascii_lowercase()))
        .collect::<Result<HashSet<_>, _>>()
        .map_err(|error| error.to_string())
}

fn has_clipboard_table(conn: &Connection) -> Result<bool, String> {
    if !table_exists(conn, "clipboard")? {
        return Ok(false);
    }
    let columns = table_columns(conn, "clipboard")?;
    Ok(["content", "content_type", "created_at"]
        .iter()
        .all(|column| columns.contains(*column)))
}

/// `COALESCE(column, fallback)` when the column exists, else the fallback.
fn expr(columns: &HashSet<String>, column: &str, fallback: &str) -> String {
    if columns.contains(&column.to_ascii_lowercase()) {
        format!("COALESCE({column}, {fallback})")
    } else {
        fallback.to_string()
    }
}

fn visit_snapshot(
    conn: &Connection,
    source: &PreparedSource,
    visitor: &mut dyn FnMut(ImportedClip),
) -> Result<(), String> {
    let fallback_time = source_modified_ms(&source.db_path);
    // Favorites first: a favorite that duplicates a history row then lands
    // pinned (with its group tag) and the plain history copy is the duplicate.
    if table_exists(conn, "favorites")? {
        visit_table(conn, source, "favorites", true, fallback_time, visitor)?;
    }
    visit_table(conn, source, "clipboard", false, fallback_time, visitor)
}

fn visit_table(
    conn: &Connection,
    source: &PreparedSource,
    table: &str,
    is_favorite: bool,
    fallback_time: i64,
    visitor: &mut dyn FnMut(ImportedClip),
) -> Result<(), String> {
    let columns = table_columns(conn, table)?;
    let id_column = if columns.contains("id") {
        "id"
    } else {
        "rowid"
    };
    let sql = format!(
        "SELECT {id}, {content}, {html}, {ctype}, {image_id}, {item_order},
                {is_pinned}, {paste_count}, {source_app}, {created}, {updated},
                {title}, {group_name}
         FROM {table}
         ORDER BY {item_order} DESC, {updated} DESC
         LIMIT ?1 OFFSET ?2",
        id = id_column,
        content = expr(&columns, "content", "''"),
        html = expr(&columns, "html_content", "NULL"),
        ctype = expr(&columns, "content_type", "'text'"),
        image_id = expr(&columns, "image_id", "NULL"),
        item_order = expr(&columns, "item_order", "0"),
        is_pinned = expr(&columns, "is_pinned", "0"),
        paste_count = expr(&columns, "paste_count", "0"),
        source_app = expr(&columns, "source_app", "NULL"),
        created = expr(&columns, "created_at", "0"),
        updated = expr(&columns, "updated_at", "0"),
        title = expr(&columns, "title", "''"),
        group_name = expr(&columns, "group_name", "''"),
    );

    let mut offset = 0i64;
    loop {
        let rows = {
            let mut statement = conn
                .prepare(&sql)
                .map_err(|error| format!("读取 QuickClipboard {table} 表失败：{error}"))?;
            let mapped = statement
                .query_map([PAGE_SIZE, offset], |row| {
                    Ok(QcRow {
                        content: row.get::<_, Option<String>>(1)?.unwrap_or_default(),
                        html_content: row.get(2)?,
                        content_type: row
                            .get::<_, Option<String>>(3)?
                            .unwrap_or_else(|| "text".to_string()),
                        image_id: row.get(4)?,
                        item_order: row.get::<_, Option<i64>>(5)?.unwrap_or(0),
                        is_pinned: row.get::<_, Option<i64>>(6)?.unwrap_or(0) != 0,
                        paste_count: row.get::<_, Option<i64>>(7)?.unwrap_or(0),
                        source_app: row.get(8)?,
                        created_at: row.get::<_, Option<i64>>(9)?.unwrap_or(0),
                        updated_at: row.get::<_, Option<i64>>(10)?.unwrap_or(0),
                        title: row.get::<_, Option<String>>(11)?.unwrap_or_default(),
                        group_name: row.get::<_, Option<String>>(12)?.unwrap_or_default(),
                        is_favorite,
                    })
                })
                .map_err(|error| format!("遍历 QuickClipboard {table} 表失败：{error}"))?;
            mapped
                .collect::<Result<Vec<_>, _>>()
                .map_err(|error| format!("解析 QuickClipboard {table} 表失败：{error}"))?
        };
        if rows.is_empty() {
            break;
        }
        offset += rows.len() as i64;
        for row in rows {
            visitor(candidate_from_row(&row, source, fallback_time));
        }
    }
    Ok(())
}

/// QuickClipboard stores Unix seconds; tolerate milliseconds just in case.
fn to_unix_ms(value: i64, fallback: i64) -> i64 {
    if value <= 0 {
        return fallback;
    }
    if value > 100_000_000_000 {
        value
    } else {
        value.saturating_mul(1_000)
    }
}

fn source_modified_ms(path: &Path) -> i64 {
    path.metadata()
        .and_then(|metadata| metadata.modified())
        .ok()
        .and_then(|modified| modified.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or_else(|| {
            std::time::SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as i64
        })
}

fn candidate_from_row(row: &QcRow, source: &PreparedSource, fallback_time: i64) -> ImportedClip {
    let created_at = to_unix_ms(row.created_at, fallback_time);
    let sort_at = to_unix_ms(row.updated_at, created_at).max(created_at);
    let primary_type = row
        .content_type
        .split(',')
        .next()
        .unwrap_or("text")
        .trim()
        .to_ascii_lowercase();

    let make = |content_type: String,
                content: String,
                html_content: Option<String>,
                is_external: bool|
     -> ImportCandidate {
        let group = row.group_name.trim();
        let tags = if row.is_favorite && !group.is_empty() && group != "全部" {
            vec![group.to_string()]
        } else {
            Vec::new()
        };
        let title = row.title.trim();
        ImportCandidate {
            content_type,
            content,
            html_content,
            created_at,
            sort_at,
            source_app: row
                .source_app
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .unwrap_or("QuickClipboard")
                .to_string(),
            is_pinned: row.is_pinned,
            is_favorite: row.is_favorite,
            pinned_order: if row.is_pinned {
                // QuickClipboard sorts item_order DESC; keep that relative order.
                sort_at.saturating_add(row.item_order)
            } else {
                0
            },
            tags,
            note: if row.is_favorite && !title.is_empty() {
                title.to_string()
            } else {
                String::new()
            },
            use_count: row.paste_count.clamp(0, i32::MAX as i64) as i32,
            item_hotkey: String::new(),
            item_hotkey_global: false,
            last_used_at: 0,
            move_to_group_hotkey: String::new(),
            move_to_group_hotkey_global: false,
            is_external,
        }
    };

    match primary_type.as_str() {
        "image" => match image_data_url(row, source) {
            Some(data_url) => ImportedClip {
                candidates: vec![make("image".to_string(), data_url, None, false)],
                warning: None,
            },
            None => ImportedClip {
                candidates: Vec::new(),
                warning: Some(
                    "QuickClipboard 图片条目的图片文件缺失（请用导出 ZIP 导入以带上图片）"
                        .to_string(),
                ),
            },
        },
        "file" | "files" => {
            let paths = file_paths_from_content(&row.content);
            if paths.is_empty() {
                return ImportedClip {
                    candidates: Vec::new(),
                    warning: Some("QuickClipboard 文件条目没有可导入的路径".to_string()),
                };
            }
            ImportedClip {
                candidates: paths
                    .into_iter()
                    .map(|path| {
                        let content_type = file_content_type(&path);
                        make(content_type, path, None, true)
                    })
                    .collect(),
                warning: None,
            }
        }
        "rich_text" | "html" => {
            let html = row
                .html_content
                .clone()
                .filter(|value| !value.trim().is_empty());
            let mut text = row.content.clone();
            if text.trim().is_empty() {
                text = derive_rich_text_content("", html.as_deref());
            }
            if text.trim().is_empty() {
                return unsupported(row);
            }
            ImportedClip {
                candidates: vec![make("rich_text".to_string(), text, html, false)],
                warning: None,
            }
        }
        _ => {
            // text / link / code / unknown-with-text.
            let text = row.content.clone();
            if text.trim().is_empty() {
                // A text row whose payload is only an image still imports.
                if row
                    .image_id
                    .as_deref()
                    .is_some_and(|id| !id.trim().is_empty())
                {
                    if let Some(data_url) = image_data_url(row, source) {
                        return ImportedClip {
                            candidates: vec![make("image".to_string(), data_url, None, false)],
                            warning: None,
                        };
                    }
                }
                return unsupported(row);
            }
            let html = row
                .html_content
                .clone()
                .filter(|value| !value.trim().is_empty());
            if let Some(html) = html {
                return ImportedClip {
                    candidates: vec![make("rich_text".to_string(), text, Some(html), false)],
                    warning: None,
                };
            }
            let content_type = if primary_type == "link" {
                "url".to_string()
            } else {
                detect_content_type(&text)
            };
            ImportedClip {
                candidates: vec![make(content_type, text, None, false)],
                warning: None,
            }
        }
    }
}

fn unsupported(row: &QcRow) -> ImportedClip {
    ImportedClip {
        candidates: Vec::new(),
        warning: Some(format!(
            "不支持的 QuickClipboard 条目类型：{}",
            row.content_type.trim()
        )),
    }
}

/// File rows store `files:{json}` with a `files[].path` list; plain path
/// lines are accepted too.
fn file_paths_from_content(content: &str) -> Vec<String> {
    let trimmed = content.trim();
    if let Some(json) = trimmed.strip_prefix("files:") {
        if let Ok(value) = serde_json::from_str::<serde_json::Value>(json) {
            if let Some(files) = value.get("files").and_then(|files| files.as_array()) {
                return files
                    .iter()
                    .filter_map(|file| file.get("path").and_then(|path| path.as_str()))
                    .map(str::trim)
                    .filter(|path| !path.is_empty())
                    .map(str::to_string)
                    .collect();
            }
        }
        return Vec::new();
    }
    trimmed
        .lines()
        .map(str::trim)
        .filter(|path| !path.is_empty())
        .map(str::to_string)
        .collect()
}

fn file_content_type(path: &str) -> String {
    let extension = Path::new(path)
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if matches!(
        extension.as_str(),
        "mp4" | "mov" | "avi" | "mkv" | "webm" | "m4v"
    ) {
        "video".to_string()
    } else {
        "file".to_string()
    }
}

fn image_data_url(row: &QcRow, source: &PreparedSource) -> Option<String> {
    for candidate in image_path_candidates(row, source) {
        let Ok(metadata) = std::fs::metadata(&candidate) else {
            continue;
        };
        if !metadata.is_file() || metadata.len() > MAX_IMAGE_BYTES {
            continue;
        }
        let Ok(bytes) = std::fs::read(&candidate) else {
            continue;
        };
        if let Some(data_url) = image_bytes_to_png_data_url(&bytes) {
            return Some(data_url);
        }
    }
    None
}

fn image_path_candidates(row: &QcRow, source: &PreparedSource) -> Vec<PathBuf> {
    let mut names: Vec<String> = Vec::new();
    // Image rows copied from a file keep the `files:{json}` payload.
    for path in file_paths_from_content(&row.content) {
        names.push(path);
    }
    let content = row.content.trim();
    if !content.is_empty() && !content.starts_with("files:") && content.len() < 1024 {
        names.push(content.to_string());
    }
    if let Some(image_id) = &row.image_id {
        for id in image_id.split(',') {
            let id = id.trim();
            if !id.is_empty() {
                names.push(id.to_string());
            }
        }
    }

    let mut candidates = Vec::new();
    for name in names {
        let normalized = name.replace('\\', "/");
        let path = Path::new(&name);
        if path.is_absolute() {
            candidates.push(path.to_path_buf());
        }
        candidates.push(source.base_dir.join(&normalized));
        if let Some(file_name) = Path::new(&normalized).file_name() {
            candidates.push(source.base_dir.join("clipboard_images").join(file_name));
            // image_id may be a bare id without extension.
            if Path::new(file_name).extension().is_none() {
                for extension in ["png", "jpg", "jpeg", "webp", "gif", "bmp"] {
                    candidates.push(
                        source
                            .base_dir
                            .join("clipboard_images")
                            .join(file_name)
                            .with_extension(extension),
                    );
                }
            }
        }
    }
    candidates
}

fn image_bytes_to_png_data_url(bytes: &[u8]) -> Option<String> {
    let image = image::load_from_memory(bytes).ok()?;
    let mut output = std::io::Cursor::new(Vec::new());
    image.write_to(&mut output, image::ImageFormat::Png).ok()?;
    Some(format!(
        "data:image/png;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(output.into_inner())
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synthetic_db(root: &Path) -> PathBuf {
        std::fs::create_dir_all(root.join("clipboard_images")).expect("images dir");
        // 1x1 transparent PNG.
        let png = base64::engine::general_purpose::STANDARD
            .decode(
                "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=",
            )
            .expect("decode fixture");
        std::fs::write(root.join("clipboard_images").join("shot.png"), png).expect("write image");

        let db_path = root.join("quickclipboard.db");
        let conn = Connection::open(&db_path).expect("create db");
        conn.execute_batch(
            "CREATE TABLE clipboard (
                id INTEGER PRIMARY KEY, content TEXT NOT NULL, html_content TEXT,
                content_type TEXT NOT NULL DEFAULT 'text', image_id TEXT,
                item_order INTEGER NOT NULL DEFAULT 0, is_pinned INTEGER NOT NULL DEFAULT 0,
                uuid TEXT, source_device_id TEXT, is_remote INTEGER NOT NULL DEFAULT 0,
                paste_count INTEGER NOT NULL DEFAULT 0, source_app TEXT,
                created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
            );
            CREATE TABLE favorites (
                id TEXT PRIMARY KEY, title TEXT NOT NULL, content TEXT NOT NULL,
                html_content TEXT, content_type TEXT NOT NULL DEFAULT 'text',
                image_id TEXT, group_name TEXT NOT NULL DEFAULT '全部',
                item_order INTEGER NOT NULL DEFAULT 0,
                paste_count INTEGER NOT NULL DEFAULT 0,
                created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
            );
            INSERT INTO clipboard VALUES
                (1, 'hello from quickclipboard', NULL, 'text', NULL, 10, 1, 'u1', NULL, 0, 3, 'Notepad', 1700000000, 1700000100),
                (2, 'rich body', '<b>rich body</b>', 'rich_text', NULL, 9, 0, 'u2', NULL, 0, 0, NULL, 1700000200, 1700000200),
                (3, 'clipboard_images/shot.png', NULL, 'image', 'shot.png', 8, 0, 'u3', NULL, 0, 1, NULL, 1700000300, 1700000300),
                (4, 'files:{\"files\":[{\"path\":\"C:\\\\docs\\\\a.txt\"}],\"operation\":\"copy\"}', NULL, 'file', NULL, 7, 0, 'u4', NULL, 0, 0, NULL, 1700000400, 1700000400),
                (5, '', NULL, 'image', 'missing.png', 6, 0, 'u5', NULL, 0, 0, NULL, 1700000500, 1700000500);
            INSERT INTO favorites VALUES
                ('f1', '常用语', 'favorite text', NULL, 'text', NULL, '工作', 5, 7, 1700000600, 1700000700),
                ('f2', '', 'hello from quickclipboard', NULL, 'text', NULL, '全部', 4, 0, 1700000000, 1700000100);",
        )
        .expect("seed db");
        drop(conn);
        db_path
    }

    #[test]
    fn imports_quickclipboard_rows() {
        let root = std::env::temp_dir().join(format!("tiez-qc-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).expect("root");
        let db_path = synthetic_db(&root);

        let importer = QuickClipboardImporter;
        assert!(importer.can_import(&db_path).expect("probe"));
        let mut clips = Vec::new();
        importer
            .visit_clips(&db_path, &mut |clip| clips.push(clip))
            .expect("visit");

        // 2 favorites + 5 history rows.
        assert_eq!(clips.len(), 7);
        let all: Vec<&ImportCandidate> = clips
            .iter()
            .flat_map(|clip| clip.candidates.iter())
            .collect();
        // Missing image is unsupported, everything else imports.
        assert_eq!(all.len(), 6);
        assert!(clips.iter().any(|clip| clip.candidates.is_empty()
            && clip.warning.as_deref().is_some_and(|w| w.contains("图片"))));

        let favorite = all
            .iter()
            .find(|c| c.content == "favorite text")
            .expect("favorite");
        assert!(favorite.is_pinned);
        assert_eq!(favorite.tags, vec!["工作".to_string()]);
        assert_eq!(favorite.note, "常用语");
        assert_eq!(favorite.use_count, 7);
        assert_eq!(favorite.created_at, 1_700_000_600_000);
        assert_eq!(favorite.sort_at, 1_700_000_700_000);

        let text = all
            .iter()
            .find(|c| c.content == "hello from quickclipboard" && c.source_app == "Notepad")
            .expect("history text");
        assert!(text.is_pinned);
        assert_eq!(text.use_count, 3);
        assert_eq!(text.created_at, 1_700_000_000_000);

        let rich = all
            .iter()
            .find(|c| c.content_type == "rich_text")
            .expect("rich");
        assert_eq!(rich.html_content.as_deref(), Some("<b>rich body</b>"));

        let image = all
            .iter()
            .find(|c| c.content_type == "image")
            .expect("image");
        assert!(image.content.starts_with("data:image/png;base64,"));

        let file = all.iter().find(|c| c.content_type == "file").expect("file");
        assert_eq!(file.content, r"C:\docs\a.txt");
        assert!(file.is_external);

        std::fs::remove_dir_all(&root).expect("cleanup");
    }

    #[test]
    fn imports_quickclipboard_zip_export() {
        let root = std::env::temp_dir().join(format!("tiez-qc-zip-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).expect("root");
        let db_path = synthetic_db(&root);

        let zip_path = root.join("export.zip");
        {
            let file = std::fs::File::create(&zip_path).expect("zip file");
            let mut zip = zip::ZipWriter::new(file);
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            zip.start_file("quickclipboard.db", options)
                .expect("db entry");
            std::io::copy(
                &mut std::fs::File::open(&db_path).expect("open db"),
                &mut zip,
            )
            .expect("copy db");
            zip.start_file("clipboard_images/shot.png", options)
                .expect("image entry");
            std::io::copy(
                &mut std::fs::File::open(root.join("clipboard_images").join("shot.png"))
                    .expect("open image"),
                &mut zip,
            )
            .expect("copy image");
            zip.start_file("../evil.txt", options).expect("evil entry");
            std::io::Write::write_all(&mut zip, b"evil").expect("evil bytes");
            zip.finish().expect("finish zip");
        }

        let importer = QuickClipboardImporter;
        assert!(importer.can_import(&zip_path).expect("probe zip"));
        let mut clips = Vec::new();
        importer
            .visit_clips(&zip_path, &mut |clip| clips.push(clip))
            .expect("visit zip");
        let imported = clips
            .iter()
            .map(|clip| clip.candidates.len())
            .sum::<usize>();
        assert_eq!(imported, 6);
        assert!(!root.join("evil.txt").exists());

        std::fs::remove_dir_all(&root).expect("cleanup");
    }

    #[test]
    fn converts_second_timestamps() {
        assert_eq!(to_unix_ms(1_700_000_000, 9), 1_700_000_000_000);
        assert_eq!(to_unix_ms(1_700_000_000_000, 9), 1_700_000_000_000);
        assert_eq!(to_unix_ms(0, 9), 9);
    }
}
