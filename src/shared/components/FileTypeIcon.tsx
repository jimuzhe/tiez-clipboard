import { memo } from "react";
import { splitFilePath } from "../lib/fileMeta";

interface BadgeSpec {
  label: string;
  accent: string;
  fold: string;
}

const badgeSpecFor = (extension: string): BadgeSpec => {
  const ext = extension.toLowerCase();
  if (ext === "pdf") {
    return { label: "PDF", accent: "#EF4444", fold: "#FEE2E2" };
  }
  if (ext === "doc" || ext === "docx") {
    return { label: "DOC", accent: "#2563EB", fold: "#DBEAFE" };
  }
  if (ext === "xls" || ext === "xlsx" || ext === "csv" || ext === "tsv" || ext === "numbers") {
    return { label: ext === "csv" ? "CSV" : "XLS", accent: "#16A34A", fold: "#DCFCE7" };
  }
  if (ext === "ppt" || ext === "pptx" || ext === "key") {
    return { label: "PPT", accent: "#EA580C", fold: "#FFEDD5" };
  }
  if (["zip", "rar", "7z", "tar", "gz", "bz2", "xz", "dmg", "iso"].includes(ext)) {
    return { label: ext === "dmg" ? "DMG" : "ZIP", accent: "#D97706", fold: "#FEF3C7" };
  }
  if (["png", "jpg", "jpeg", "webp", "gif", "svg", "heic", "bmp", "ico", "psd", "fig"].includes(ext)) {
    return { label: "IMG", accent: "#7C3AED", fold: "#EDE9FE" };
  }
  if (["mp4", "mov", "mkv", "webm", "avi"].includes(ext)) {
    return { label: "VID", accent: "#DB2777", fold: "#FCE7F3" };
  }
  if (["mp3", "wav", "flac", "m4a", "aac", "ogg"].includes(ext)) {
    return { label: "AUD", accent: "#EC4899", fold: "#FCE7F3" };
  }
  if (ext === "md" || ext === "markdown") {
    return { label: "MD", accent: "#0284C7", fold: "#E0F2FE" };
  }
  if (["js", "jsx", "ts", "tsx", "py", "rs", "go", "java", "c", "cpp", "h", "cs", "swift", "kt", "html", "css", "json", "yaml", "yml", "toml", "sql", "sh"].includes(ext)) {
    const short = ext.length <= 4 ? ext.toUpperCase() : "CODE";
    return { label: short, accent: "#4F46E5", fold: "#E0E7FF" };
  }
  if (ext === "txt" || ext === "log") {
    return { label: "TXT", accent: "#475569", fold: "#E2E8F0" };
  }
  if (["exe", "msi", "app", "pkg"].includes(ext)) {
    return { label: "APP", accent: "#0EA5E9", fold: "#E0F2FE" };
  }
  const fallback = ext && ext.length <= 4 ? ext.toUpperCase() : "FILE";
  return { label: fallback, accent: "#64748B", fold: "#E2E8F0" };
};

interface FileTypeIconProps {
  filePath: string;
  isDir?: boolean;
  size?: number;
  className?: string;
}

const FileTypeIcon = memo(({ filePath, isDir = false, size = 32, className }: FileTypeIconProps) => {
  if (isDir) {
    return (
      <svg
        className={className ? `file-type-svg ${className}` : "file-type-svg"}
        width={size}
        height={size}
        viewBox="0 0 36 36"
        aria-hidden="true"
      >
        <path
          d="M3 9.5A3.5 3.5 0 0 1 6.5 6h7.2a2.5 2.5 0 0 1 1.9.9l1.8 2.1H29.5A3.5 3.5 0 0 1 33 12.5v15A3.5 3.5 0 0 1 29.5 31h-23A3.5 3.5 0 0 1 3 27.5v-18z"
          fill="#60A5FA"
        />
        <path
          d="M3 13.5A2.5 2.5 0 0 1 5.5 11h25a2.5 2.5 0 0 1 2.5 2.5v14A3.5 3.5 0 0 1 29.5 31h-23A3.5 3.5 0 0 1 3 27.5v-14z"
          fill="#3B82F6"
        />
      </svg>
    );
  }

  const { extension } = splitFilePath(filePath);
  const spec = badgeSpecFor(extension);
  const fontSize = spec.label.length >= 4 ? 6.4 : 7.4;

  return (
    <svg
      className={className ? `file-type-svg ${className}` : "file-type-svg"}
      width={size}
      height={Math.round((size * 38) / 34)}
      viewBox="0 0 34 38"
      aria-hidden="true"
    >
      <path
        d="M5 3.5A2.5 2.5 0 0 1 7.5 1H22l11 11v22.5A2.5 2.5 0 0 1 30.5 37h-23A2.5 2.5 0 0 1 5 34.5v-31z"
        fill="#FFFFFF"
        stroke="#CBD5E1"
        strokeWidth="1.4"
      />
      <path d="M22 1l11 11h-8.5A2.5 2.5 0 0 1 22 9.5V1z" fill={spec.fold} />
      <rect x="1.5" y="20" width="24" height="11" rx="3" fill={spec.accent} />
      <text
        x="13.5"
        y="27.8"
        textAnchor="middle"
        fill="#FFFFFF"
        fontSize={fontSize}
        fontWeight="700"
        fontFamily="-apple-system, BlinkMacSystemFont, sans-serif"
      >
        {spec.label}
      </text>
    </svg>
  );
});

FileTypeIcon.displayName = "FileTypeIcon";

export default FileTypeIcon;
