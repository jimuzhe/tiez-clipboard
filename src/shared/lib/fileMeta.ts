import { invoke } from "@tauri-apps/api/core";
import { isTauriRuntime } from "./tauriRuntime";

export interface FileMetadata {
  path: string;
  exists: boolean;
  is_dir: boolean;
  size: number | null;
}

const MAX_FILE_META_CACHE = 512;
const fileMetaCache = new Map<string, FileMetadata | null>();
const fileMetaPending = new Map<string, Promise<FileMetadata | null>>();

const normalizePathKey = (filePath?: string | null) => filePath?.trim() || "";

const setBoundedMeta = (key: string, value: FileMetadata | null) => {
  if (fileMetaCache.has(key)) {
    fileMetaCache.delete(key);
  } else if (fileMetaCache.size >= MAX_FILE_META_CACHE) {
    const oldest = fileMetaCache.keys().next().value;
    if (oldest !== undefined) fileMetaCache.delete(oldest);
  }
  fileMetaCache.set(key, value);
};

export const peekFileMetadata = (filePath?: string | null): FileMetadata | null | undefined => {
  const key = normalizePathKey(filePath);
  if (!key) return undefined;
  return fileMetaCache.get(key);
};

export const getFilesMetadata = async (
  paths: readonly string[]
): Promise<Map<string, FileMetadata | null>> => {
  const result = new Map<string, FileMetadata | null>();
  const toFetch: string[] = [];
  const waiters: Array<{ key: string; promise: Promise<FileMetadata | null> }> = [];

  for (const raw of paths) {
    const key = normalizePathKey(raw);
    if (!key || result.has(key)) continue;

    const cached = fileMetaCache.get(key);
    if (cached !== undefined) {
      setBoundedMeta(key, cached);
      result.set(key, cached);
      continue;
    }

    const pending = fileMetaPending.get(key);
    if (pending) {
      waiters.push({ key, promise: pending });
      continue;
    }

    if (!toFetch.includes(key)) {
      toFetch.push(key);
    }
  }

  if (toFetch.length > 0 && isTauriRuntime()) {
    const batchPromise = invoke<FileMetadata[]>("get_files_metadata", { paths: toFetch })
      .then((items) => {
        const byPath = new Map<string, FileMetadata>();
        for (const item of items) {
          byPath.set(normalizePathKey(item.path), item);
        }
        return byPath;
      })
      .catch(() => new Map<string, FileMetadata>());

    for (const key of toFetch) {
      const singlePromise = batchPromise
        .then((byPath) => {
          const meta = byPath.get(key) ?? null;
          setBoundedMeta(key, meta);
          return meta;
        })
        .finally(() => {
          fileMetaPending.delete(key);
        });
      fileMetaPending.set(key, singlePromise);
      waiters.push({ key, promise: singlePromise });
    }
  } else {
    for (const key of toFetch) {
      result.set(key, null);
    }
  }

  if (waiters.length > 0) {
    const settled = await Promise.all(waiters.map((w) => w.promise));
    for (let i = 0; i < waiters.length; i++) {
      result.set(waiters[i].key, settled[i]);
    }
  }

  return result;
};

export const formatFileSize = (bytes: number | null | undefined): string => {
  if (bytes == null || !Number.isFinite(bytes) || bytes < 0) return "";
  if (bytes < 1024) return `${Math.round(bytes)} B`;
  const units = ["KB", "MB", "GB", "TB"];
  let value = bytes / 1024;
  let unitIdx = 0;
  while (value >= 1024 && unitIdx < units.length - 1) {
    value /= 1024;
    unitIdx += 1;
  }
  const decimals = value >= 100 ? 0 : value >= 10 ? 1 : 1;
  const formatted = value.toFixed(decimals).replace(/\.0$/, "");
  return `${formatted} ${units[unitIdx]}`;
};

export const splitFilePath = (fullPath: string): { fileName: string; dirPath: string; extension: string } => {
  const trimmed = fullPath.trim().replace(/[\\/]+$/, "");
  const separator = trimmed.includes("\\") ? "\\" : "/";
  const parts = trimmed.split(/[\\/]/);
  const fileName = parts.pop() || trimmed;
  const dirPath = parts.join(separator);
  const dotIdx = fileName.lastIndexOf(".");
  const extension = dotIdx > 0 && dotIdx < fileName.length - 1
    ? fileName.slice(dotIdx + 1).toLowerCase()
    : "";
  return { fileName, dirPath, extension };
};

export const describeFileKind = (
  extension: string,
  isDir: boolean,
  language: string
): string => {
  const isEn = language === "en";
  const isTw = language === "tw";

  if (isDir) {
    return isEn ? "Folder" : isTw ? "資料夾" : "文件夹";
  }

  const ext = extension.toLowerCase();
  switch (ext) {
    case "pdf":
      return isEn ? "PDF Document" : isTw ? "PDF 文件" : "PDF 文档";
    case "doc":
    case "docx":
      return isEn ? "Word Document" : isTw ? "Word 文件" : "Word 文档";
    case "xls":
    case "xlsx":
    case "numbers":
      return isEn ? "Spreadsheet" : isTw ? "試算表" : "Excel 表格";
    case "csv":
    case "tsv":
      return isEn ? "CSV Table" : isTw ? "CSV 表格" : "CSV 表格";
    case "ppt":
    case "pptx":
    case "key":
      return isEn ? "Presentation" : isTw ? "簡報" : "演示文稿";
    case "md":
    case "markdown":
      return isEn ? "Markdown" : isTw ? "Markdown 文件" : "Markdown 文档";
    case "txt":
    case "log":
      return isEn ? "Plain Text" : isTw ? "純文字文件" : "文本文档";
    case "zip":
    case "rar":
    case "7z":
    case "tar":
    case "gz":
    case "bz2":
    case "xz":
      return isEn ? "Archive" : isTw ? "壓縮檔" : "压缩包";
    case "dmg":
    case "iso":
      return isEn ? "Disk Image" : isTw ? "磁碟映像" : "磁盘映像";
    case "png":
    case "jpg":
    case "jpeg":
    case "webp":
    case "gif":
    case "svg":
    case "heic":
    case "bmp":
    case "ico":
    case "psd":
    case "fig":
      return isEn ? `${ext.toUpperCase()} Image` : isTw ? `${ext.toUpperCase()} 圖片` : `${ext.toUpperCase()} 图片`;
    case "mp4":
    case "mov":
    case "mkv":
    case "webm":
    case "avi":
      return isEn ? `${ext.toUpperCase()} Video` : isTw ? `${ext.toUpperCase()} 影片` : `${ext.toUpperCase()} 视频`;
    case "mp3":
    case "wav":
    case "flac":
    case "m4a":
    case "aac":
    case "ogg":
      return isEn ? `${ext.toUpperCase()} Audio` : isTw ? `${ext.toUpperCase()} 音訊` : `${ext.toUpperCase()} 音频`;
    case "json":
    case "yaml":
    case "yml":
    case "toml":
    case "xml":
    case "ini":
    case "env":
      return isEn ? `${ext.toUpperCase()} Config` : isTw ? `${ext.toUpperCase()} 設定檔` : `${ext.toUpperCase()} 配置文件`;
    case "js":
    case "jsx":
    case "ts":
    case "tsx":
    case "mjs":
    case "cjs":
    case "py":
    case "rs":
    case "go":
    case "java":
    case "kt":
    case "swift":
    case "c":
    case "h":
    case "cpp":
    case "hpp":
    case "cs":
    case "css":
    case "scss":
    case "html":
    case "sql":
    case "sh":
    case "bash":
    case "zsh":
      return isEn ? `${ext.toUpperCase()} Source` : isTw ? `${ext.toUpperCase()} 程式碼` : `${ext.toUpperCase()} 源码`;
    case "app":
    case "exe":
    case "msi":
    case "pkg":
      return isEn ? "Application" : isTw ? "應用程式" : "应用程序";
    default:
      if (ext && ext.length <= 6) {
        return isEn ? `${ext.toUpperCase()} File` : isTw ? `${ext.toUpperCase()} 檔案` : `${ext.toUpperCase()} 文件`;
      }
      return isEn ? "File" : isTw ? "檔案" : "文件";
  }
};
