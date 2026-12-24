use crate::app_state::SessionHistory;
use crate::database::DbState;
use crate::infrastructure::repository::clipboard_repo::ClipboardRepository;
use crate::services::clipboard::{
    split_rich_html_and_image_fallback, split_rich_html_and_named_formats,
};
use serde::Deserialize;
use tauri::{Manager, WebviewWindow};

/// What a native drag carries out of TieZ, and its preview.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeDragRequest {
    /// Files dropped as files (an image or file entry).
    pub files: Vec<String>,
    pub text: Option<String>,
    pub html: Option<String>,
    pub url: Option<String>,
    /// The preview badge as base64 PNG, drawn at a higher scale for Retina.
    pub preview: String,
    /// Badge size in points, and where the pointer holds it.
    pub preview_width: f64,
    pub preview_height: f64,
    pub grab_x: f64,
    pub grab_y: f64,
    /// Pixels per point the preview was drawn at.
    pub scale: f64,
    /// Set when the list only had a shortened copy of the entry: its full
    /// text and HTML are read here, so the drop never gets the cut-off copy.
    #[serde(default)]
    pub entry_id: Option<i64>,
}

/// Starts a system drag for an entry (macOS and Windows); its end arrives as
/// the `native-drag-ended` event. Elsewhere the page keeps its own drag.
#[tauri::command]
pub fn start_native_drag(
    window: WebviewWindow,
    mut request: NativeDragRequest,
) -> Result<(), String> {
    if let Some(id) = request.entry_id.filter(|id| *id != 0) {
        use_full_entry(&window, id, &mut request);
    }
    #[cfg(target_os = "macos")]
    {
        crate::infrastructure::macos_api::native_drag::start(&window, request)
    }
    #[cfg(target_os = "windows")]
    {
        crate::infrastructure::windows_api::native_drag::start(&window, request)
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = (window, request);
        Err("native drag is not available here".to_string())
    }
}

/// Replaces the list's shortened text/HTML with the stored entry's.
fn use_full_entry(window: &WebviewWindow, id: i64, request: &mut NativeDragRequest) {
    let full = if id > 0 {
        window
            .state::<DbState>()
            .repo
            .get_entry_content_with_html(id)
            .ok()
            .flatten()
    } else {
        let session = window.state::<SessionHistory>();
        let items = session.0.lock().unwrap();
        items.iter().find(|item| item.id == id).map(|item| {
            (
                item.content.clone(),
                item.content_type.clone(),
                item.html_content.clone(),
            )
        })
    };
    let Some((content, content_type, html)) = full else {
        return;
    };
    if let Some((text, html)) = full_drag_payload(content, &content_type, html) {
        request.text = Some(text);
        if html.is_some() {
            request.html = html;
        }
    }
}

/// Text and HTML a drag carries for a stored entry; None for types whose list
/// copy is never shortened (files, images, links).
fn full_drag_payload(
    content: String,
    content_type: &str,
    html: Option<String>,
) -> Option<(String, Option<String>)> {
    match content_type {
        "rich_text" => {
            let html = html.map(|html| {
                let (without_formats, _) = split_rich_html_and_named_formats(&html);
                split_rich_html_and_image_fallback(&without_formats).0
            });
            Some((content, html))
        }
        "code" => {
            let escaped = content
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;");
            Some((content, Some(format!("<pre><code>{escaped}</code></pre>"))))
        }
        "text" => Some((content, None)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::full_drag_payload;

    #[test]
    fn rich_text_drags_its_stored_html_without_storage_markers() {
        let html = "<p>full</p><!--TIEZ_RICH_IMAGE:/tmp/a.png-->".to_string();
        let (text, html) = full_drag_payload("full".into(), "rich_text", Some(html)).unwrap();
        assert_eq!(text, "full");
        let html = html.unwrap();
        assert!(html.contains("<p>full</p>"));
        assert!(!html.contains("TIEZ_RICH_IMAGE"));
    }

    #[test]
    fn code_is_escaped_and_files_are_left_alone() {
        let (_, html) = full_drag_payload("a<b".into(), "code", None).unwrap();
        assert_eq!(html.unwrap(), "<pre><code>a&lt;b</code></pre>");
        assert!(full_drag_payload("/tmp/a".into(), "file", None).is_none());
    }
}
