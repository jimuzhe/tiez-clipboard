//! Local JS plugins: single `.js` files in `<data_dir>/plugins/`.
//!
//! The backend only lists/reads plugin files and opens the folder; plugin
//! code itself runs in the frontend (see src/features/plugins). Plugins are
//! trusted local code the user placed there themselves, so the safety
//! boundary here is just: stay inside the plugins dir, `.js` only, size cap.

use crate::app_state::AppDataDir;
use crate::error::{AppError, AppResult};
use serde::Serialize;
use std::path::{Path, PathBuf};
use tauri::State;

const MAX_PLUGIN_BYTES: u64 = 1024 * 1024;
/// Only the header comment block is scanned for metadata.
const METADATA_SCAN_BYTES: usize = 8192;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginInfo {
    pub file_name: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub author: String,
    pub size_bytes: u64,
}

fn plugins_dir(state: &State<'_, AppDataDir>) -> PathBuf {
    state.0.lock().unwrap().join("plugins")
}

fn ensure_plugins_dir(state: &State<'_, AppDataDir>) -> AppResult<PathBuf> {
    let dir = plugins_dir(state);
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// Parse `// @key value` lines from the leading comment block.
fn parse_metadata(source: &str, fallback_name: &str) -> (String, String, String, String) {
    let mut name = String::new();
    let mut version = String::new();
    let mut description = String::new();
    let mut author = String::new();
    for line in source.lines().take(60) {
        let line = line.trim();
        let Some(rest) = line.strip_prefix("//") else {
            if line.is_empty() {
                continue;
            }
            break;
        };
        let rest = rest.trim();
        let Some(rest) = rest.strip_prefix('@') else {
            continue;
        };
        let (key, value) = match rest.split_once(char::is_whitespace) {
            Some((k, v)) => (k.trim(), v.trim().to_string()),
            None => continue,
        };
        match key {
            "name" => name = value,
            "version" => version = value,
            "description" => description = value,
            "author" => author = value,
            _ => {}
        }
    }
    if name.is_empty() {
        name = fallback_name.to_string();
    }
    (name, version, description, author)
}

fn read_plugin_info(path: &Path) -> Option<PluginInfo> {
    let file_name = path.file_name()?.to_string_lossy().to_string();
    let metadata = std::fs::metadata(path).ok()?;
    if !metadata.is_file() {
        return None;
    }
    // Read only the head for metadata; never execute anything here.
    let head = {
        use std::io::Read;
        let mut buf = vec![0u8; METADATA_SCAN_BYTES];
        let mut file = std::fs::File::open(path).ok()?;
        let read = file.read(&mut buf).ok()?;
        buf.truncate(read);
        String::from_utf8_lossy(&buf).to_string()
    };
    let fallback = file_name.trim_end_matches(".js");
    let (name, version, description, author) = parse_metadata(&head, fallback);
    Some(PluginInfo {
        file_name,
        name,
        version,
        description,
        author,
        size_bytes: metadata.len(),
    })
}

#[tauri::command]
pub fn list_plugins(state: State<'_, AppDataDir>) -> AppResult<Vec<PluginInfo>> {
    let dir = ensure_plugins_dir(&state)?;
    let mut plugins = Vec::new();
    for entry in std::fs::read_dir(&dir)?.flatten() {
        let path = entry.path();
        let is_js = path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("js"));
        if is_js {
            if let Some(info) = read_plugin_info(&path) {
                plugins.push(info);
            }
        }
    }
    plugins.sort_by(|a, b| a.file_name.cmp(&b.file_name));
    Ok(plugins)
}

/// Resolve a plugin file name inside the plugins dir, rejecting traversal.
fn resolve_plugin_path(dir: &Path, file_name: &str) -> AppResult<PathBuf> {
    let name = Path::new(file_name)
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|n| *n == file_name && n.to_ascii_lowercase().ends_with(".js"))
        .ok_or_else(|| AppError::Validation(format!("Invalid plugin file name: {file_name}")))?;
    Ok(dir.join(name))
}

#[tauri::command]
pub fn read_plugin(state: State<'_, AppDataDir>, file_name: String) -> AppResult<String> {
    let dir = ensure_plugins_dir(&state)?;
    let path = resolve_plugin_path(&dir, &file_name)?;
    let metadata = std::fs::metadata(&path)
        .map_err(|_| AppError::Validation(format!("Plugin not found: {file_name}")))?;
    if metadata.len() > MAX_PLUGIN_BYTES {
        return Err(AppError::Validation(format!(
            "Plugin too large ({} bytes, max {}): {file_name}",
            metadata.len(),
            MAX_PLUGIN_BYTES
        )));
    }
    Ok(std::fs::read_to_string(&path)?)
}

#[tauri::command]
pub fn open_plugins_dir(state: State<'_, AppDataDir>) -> AppResult<()> {
    let dir = ensure_plugins_dir(&state)?;
    super::system_cmd::open_path_in_file_manager(&dir)
}

const EXAMPLE_PLUGINS: &[(&str, &str)] = &[
    (
        "trim-blank-lines.js",
        r#"// @name 去除多余空行
// @version 1.0.0
// @description 粘贴时去掉首尾空白，并把连续空行压成一行
// @author TieZ 示例
TieZ.onPaste((text) => {
  return text.replace(/\n{3,}/g, "\n\n").trim();
});
"#,
    ),
    (
        "strip-tracking-params.js",
        r#"// @name 链接去跟踪参数
// @version 1.0.0
// @description 粘贴链接时删除 utm_*、spm、from 等跟踪参数
// @author TieZ 示例
TieZ.onPaste((text) => {
  return text.replace(/https?:\/\/[^\s]+/g, (raw) => {
    try {
      const url = new URL(raw);
      const drop = /^(utm_|spm$|from$|ref$|share_|fbclid$|gclid$)/;
      [...url.searchParams.keys()].forEach((k) => {
        if (drop.test(k)) url.searchParams.delete(k);
      });
      return url.toString();
    } catch {
      return raw;
    }
  });
});
"#,
    ),
    (
        "uppercase-action.js",
        r#"// @name 转大写
// @version 1.0.0
// @description 详情页动作：把条目文本转成大写并复制
// @author TieZ 示例
TieZ.registerAction({
  id: "uppercase",
  label: "转大写并复制",
  run: async (item, api) => {
    const text = await api.getText(item);
    await api.copyText(text.toUpperCase());
    api.toast("已复制大写文本");
  },
});
"#,
    ),
    (
        "word-count-panel.js",
        r#"// @name 字数统计面板
// @version 1.0.0
// @description 详情区面板：统计选中文本的字数/行数，并记住打开次数
// @author TieZ 示例
TieZ.addSetting({ key: "show_lines", label: "显示行数", type: "toggle", default: true });
TieZ.registerPanel({
  id: "word-count",
  title: "字数统计",
  render: async (container, item, api) => {
    const count = ((await TieZ.storage.get("open_count")) || 0) + 1;
    await TieZ.storage.set("open_count", count);
    const showLines = await TieZ.getSetting("show_lines");
    const text = item ? await api.getText(item) : "";
    const lines = text ? text.split(/\n/).length : 0;
    container.innerHTML =
      "<div>字符数：" + text.length + "</div>" +
      (showLines ? "<div>行数：" + lines + "</div>" : "") +
      "<div>面板打开次数：" + count + "</div>";
  },
});
"#,
    ),
];

/// Write example plugins when the folder has no `.js` files yet.
/// Returns how many were written. Examples start disabled (the enabled list
/// lives in settings and does not include them).
#[tauri::command]
pub fn ensure_example_plugins(state: State<'_, AppDataDir>) -> AppResult<usize> {
    let dir = ensure_plugins_dir(&state)?;
    let has_plugin = std::fs::read_dir(&dir)?.flatten().any(|entry| {
        entry
            .path()
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("js"))
    });
    if has_plugin {
        return Ok(0);
    }
    let mut written = 0;
    for (file_name, source) in EXAMPLE_PLUGINS {
        std::fs::write(dir.join(file_name), source)?;
        written += 1;
    }
    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_header_metadata() {
        let (name, version, description, author) = parse_metadata(
            "// @name 测试\n// @version 2.0\n// @description 说明\n// @author 我\nTieZ.onPaste(() => {});\n",
            "fallback",
        );
        assert_eq!(name, "测试");
        assert_eq!(version, "2.0");
        assert_eq!(description, "说明");
        assert_eq!(author, "我");
    }

    #[test]
    fn rejects_traversal_and_non_js() {
        let dir = Path::new("/tmp/plugins");
        assert!(resolve_plugin_path(dir, "../evil.js").is_err());
        assert!(resolve_plugin_path(dir, "sub/evil.js").is_err());
        assert!(resolve_plugin_path(dir, "evil.txt").is_err());
        assert!(resolve_plugin_path(dir, "ok.js").is_ok());
    }
}
