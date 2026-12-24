use std::thread;
use std::time::Duration;
use tauri::{AppHandle, Manager};

use crate::database::{DbState, SENSITIVE_TAGS};
use crate::infrastructure::encryption;
use crate::infrastructure::repository::settings_repo::SettingsRepository;

pub fn spawn_sensitive_alignment(app_handle: AppHandle) {
    thread::spawn(move || run_alignment(app_handle));
}

fn run_alignment(app_handle: AppHandle) {
    let db_state = app_handle.state::<DbState>();
    let done = db_state
        .settings_repo
        .get("db.sensitive_alignment_done")
        .unwrap_or(None)
        .unwrap_or_else(|| "false".to_string());
    if done == "true" {
        return;
    }

    let sensitive_tags_sql = {
        let parts: Vec<String> = SENSITIVE_TAGS
            .iter()
            .map(|t| format!("'{}'", t.replace('\'', "''")))
            .collect();
        format!("({})", parts.join(","))
    };

    let mut cursor_ts = i64::MAX;
    let mut cursor_id = i64::MAX;
    let batch_size = 200;
    let mut completed_cleanly = false;
    let mut had_errors = false;

    loop {
        let conn_guard = match db_state.conn.lock() {
            Ok(c) => c,
            Err(_) => {
                // Poisoned mutex: exit instead of spinning forever.
                break;
            }
        };

        let sql = format!(
            "SELECT ch.id, ch.sort_at, ch.content, ch.preview, ch.html_content,
                    EXISTS (
                        SELECT 1 FROM entry_tags se
                        WHERE se.entry_id = ch.id
                          AND se.tag COLLATE NOCASE IN {}
                    ) AS is_sensitive
             FROM clipboard_history ch
             WHERE (ch.sort_at < ?1) OR (ch.sort_at = ?1 AND ch.id < ?2)
             ORDER BY ch.sort_at DESC, ch.id DESC
             LIMIT ?3",
            sensitive_tags_sql
        );

        let mut batch: Vec<(i64, i64, String, String, Option<String>, bool)> = Vec::new();
        {
            let mut stmt = match conn_guard.prepare(&sql) {
                Ok(s) => s,
                Err(_) => break,
            };

            let rows = match stmt.query_map([cursor_ts, cursor_id, batch_size], |row| {
                let id: i64 = row.get(0)?;
                let ts: i64 = row.get(1)?;
                let content: String = row.get(2)?;
                let preview: String = row.get(3)?;
                let html: Option<String> = row.get(4)?;
                let is_sensitive: i32 = row.get(5)?;
                Ok((id, ts, content, preview, html, is_sensitive == 1))
            }) {
                Ok(r) => r,
                Err(_) => break,
            };

            for row in rows {
                if let Ok(item) = row {
                    batch.push(item);
                }
            }
        }

        if batch.is_empty() {
            completed_cleanly = true;
            break;
        }

        for (id, _ts, content, preview, html, is_sensitive) in batch.iter() {
            let content_encrypted = encryption::is_modern_ciphertext(content);
            let preview_encrypted = encryption::is_modern_ciphertext(preview);
            let html_encrypted = html
                .as_ref()
                .map(|h| encryption::is_modern_ciphertext(h))
                .unwrap_or(false);

            if *is_sensitive
                && (!content_encrypted || !preview_encrypted || (html.is_some() && !html_encrypted))
            {
                if db_state.repo.encrypt_entry_with_conn(&conn_guard, *id).is_err() {
                    had_errors = true;
                }
            } else if !*is_sensitive
                && (encryption::is_encrypted_value(content)
                    || encryption::is_encrypted_value(preview)
                    || html
                        .as_ref()
                        .map(|h| encryption::is_encrypted_value(h))
                        .unwrap_or(false))
            {
                if db_state.repo.decrypt_entry_with_conn(&conn_guard, *id).is_err() {
                    had_errors = true;
                }
            }
        }

        if let Some((id, ts, _, _, _, _)) = batch.last() {
            cursor_ts = *ts;
            cursor_id = *id;
        } else {
            completed_cleanly = true;
            break;
        }

        drop(conn_guard);
        thread::sleep(Duration::from_millis(50));
    }

    if completed_cleanly && !had_errors {
        let _ = db_state
            .settings_repo
            .set("db.sensitive_alignment_done", "true");
    }
}
