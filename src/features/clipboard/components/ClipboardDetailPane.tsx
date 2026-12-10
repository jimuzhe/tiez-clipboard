import {
  memo,
  lazy,
  Suspense,
  useEffect,
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type ButtonHTMLAttributes,
  type MouseEvent,
  type ReactNode
} from "react";
import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import {
  Check,
  ClipboardPaste,
  Copy,
  ExternalLink,
  Eye,
  EyeOff,
  Globe,
  Link2,
  Loader2,
  Lock,
  Mail,
  MoreHorizontal,
  PictureInPicture2,
  Pin,
  PinOff,
  Sparkles,
  StickyNote,
  Tag,
  Trash2,
  ImageOff,
} from "lucide-react";
import type { ClipboardEntry } from "../../../shared/types";
import HtmlContent from "../../../shared/components/HtmlContent";
import FileTypeIcon from "../../../shared/components/FileTypeIcon";
import HighlightedCode from "../../../shared/components/HighlightedCode";
import { toTauriLocalImageSrc } from "../../../shared/lib/localImageSrc";
import { getFileIcon, peekFileIcon } from "../../../shared/lib/fileIcon";
import {
  describeFileKind,
  formatFileSize,
  getFilesMetadata,
  peekFileMetadata,
  splitFilePath,
  type FileMetadata
} from "../../../shared/lib/fileMeta";
import { parseStandaloneColor } from "../../../shared/lib/colorPreview";
import { parseLinkPreview } from "../../../shared/lib/urlPreview";
import { detectCodeLanguage } from "../../../shared/lib/codeHighlight";
import { getSourceAppIcon, peekSourceAppIcon } from "../../../shared/lib/sourceAppIcon";
import { isTauriRuntime } from "../../../shared/lib/tauriRuntime";
import { openPinStickerWindow } from "../lib/pinStickerControls";
import TextFilePreview, { isTextPreviewable } from "./TextFilePreview";
import DetailAnnotationEditor from "./DetailAnnotationEditor";
import type { AiDetail } from "../../../shared/hooks/useAiActions";

const DetailAIResult = lazy(() => import("./DetailAIResult"));

export interface DetailPaneActions {
  paste: (item: ClipboardEntry) => void;
  togglePin: (event: MouseEvent, item: ClipboardEntry) => void;
  setTagEditor: (item: ClipboardEntry, open: boolean) => void;
  setNoteEditor: (item: ClipboardEntry, open: boolean) => void;
  saveNote: (item: ClipboardEntry, note: string) => void;
  addTag: (item: ClipboardEntry, tag: string) => void;
  deleteTag: (item: ClipboardEntry, tag: string) => void;
  runAI: (item: ClipboardEntry, actionType: string) => void;
  supplementAI: (item: ClipboardEntry, input: string) => void;
  applyAI: (item: ClipboardEntry) => void;
  discardAI: (item: ClipboardEntry) => void;
  copyAIText: (content: string) => void;
  open: (item: ClipboardEntry) => void;
  toggleReveal: (item: ClipboardEntry) => void;
  remove: (event: MouseEvent, item: ClipboardEntry) => void;
}

interface ClipboardDetailPaneProps {
  item: ClipboardEntry | null;
  t: (key: string) => string;
  language: string;
  actions: DetailPaneActions;
  canReveal: boolean;
  isSensitiveHidden: boolean;
  isRevealed: boolean;
  isEditingTags: boolean;
  isEditingNote: boolean;
  aiEnabled: boolean;
  isAIProcessing: boolean;
  aiDetail?: AiDetail;
  showSourceAppIcon: boolean;
  enhancedPreview?: boolean;
  tagInput: string;
  tagSuggestions: string[];
  onTagInput: (value: string) => void;
  noteDraft?: string;
  onNoteDraftChange: (value: string) => void;
}

// The list receives at most ~2000 characters per entry; the pane fetches the
// full text once and keeps a small cache so hovering back and forth is instant.
const LIST_CONTENT_LIMIT = 1990;
const MAX_DISPLAY_CHARS = 100_000;
/** Files listed in the detail pane; the rest are summarised. */
const MAX_LISTED_FILES = 200;
/** Cap per-row native icon IPC lookups in multi-file clips; the rest use FileTypeIcon. */
const MAX_DETAIL_FILE_ICONS = 24;
// Keyed by id but checked against the list copy, which changes when an AI
// action rewrites the entry in place.
const fullContentCache = new Map<number, { source: string; text: string }>();

const TEXT_TYPES = new Set(["text", "code", "url", "link"]);
const AI_ACTION_TYPES = ["task", "mouthpiece", "translate"] as const;

const typeLabelKey = (type: string) => {
  switch (type) {
    case "code": return "type_code";
    case "link":
    case "url": return "type_url";
    case "file": return "type_file";
    case "image": return "type_image";
    case "video": return "type_video";
    case "rich_text": return "type_rich_text";
    default: return "type_text";
  }
};

const localeFor = (language: string) =>
  language === "en" ? "en-US" : language === "tw" ? "zh-TW" : "zh-CN";

const mediaSrc = (item: ClipboardEntry) =>
  item.content.startsWith("data:")
    ? item.content
    : toTauriLocalImageSrc(item.content) || (item.is_external ? convertFileSrc(item.content) : item.content);

const useFullContent = (item: ClipboardEntry | null, enabled: boolean) => {
  const [fetched, setFetched] = useState<{ id: number; source: string; text: string } | null>(null);
  const needsFetch = !!item && enabled && TEXT_TYPES.has(item.content_type)
    && item.content.length >= LIST_CONTENT_LIMIT && isTauriRuntime();

  useEffect(() => {
    if (!item || !needsFetch) return;
    const source = item.content;
    const cached = fullContentCache.get(item.id);
    if (cached?.source === source) {
      setFetched({ id: item.id, source, text: cached.text });
      return;
    }
    let alive = true;
    invoke<string>("get_clipboard_content", { id: item.id })
      .then((text) => {
        if (fullContentCache.size >= 50) {
          const oldest = fullContentCache.keys().next().value;
          if (oldest !== undefined) fullContentCache.delete(oldest);
        }
        fullContentCache.set(item.id, { source, text });
        if (alive) setFetched({ id: item.id, source, text });
      })
      .catch(() => { /* keep showing the list's copy */ });
    return () => {
      alive = false;
    };
  }, [item, needsFetch]);

  if (!item) return "";
  return fetched?.id === item.id && fetched.source === item.content ? fetched.text : item.content;
};

type IconActionProps = ButtonHTMLAttributes<HTMLButtonElement> & { label: string; active?: boolean };

const IconAction = ({ label, active, className, children, ...rest }: IconActionProps) => (
  <button
    type="button"
    className={`btn-icon detail-action${active ? " active" : ""}${className ? ` ${className}` : ""}`}
    title={label}
    aria-label={label}
    {...rest}
  >
    {children}
  </button>
);

type DetailActionBarProps = Omit<ClipboardDetailPaneProps, "item" | "language" | "isSensitiveHidden" | "showSourceAppIcon" | "enhancedPreview" | "tagInput" | "tagSuggestions" | "onTagInput" | "noteDraft" | "onNoteDraftChange"> & {
  item: ClipboardEntry;
};

const DetailActionBar = ({
  item,
  t,
  actions,
  canReveal,
  isRevealed,
  isEditingTags,
  isEditingNote,
  aiEnabled,
  isAIProcessing
}: DetailActionBarProps) => {
  const [popover, setPopover] = useState<{ id: number; type: "ai" | "more" } | null>(null);
  const toolbarRef = useRef<HTMLDivElement>(null);
  const popoverId = useId();
  // Pressing a pane button already closes an open editor before `click`
  // (outside-click cancel for tags, blur-save for notes), so toggle on the
  // state at press time. Keyboard activation has no press and reads it live.
  const pressedRef = useRef<{ tags: boolean; note: boolean } | null>(null);
  const wasOpen = (key: "tags" | "note", current: boolean) => {
    const pressed = pressedRef.current;
    pressedRef.current = null;
    return pressed ? pressed[key] : current;
  };

  const supportsAI = aiEnabled && (item.content_type === "text" || item.content_type === "rich_text");
  const closeAndRun = (action: () => void) => {
    setPopover(null);
    action();
  };
  const openType = popover?.id === item.id ? popover.type : null;
  const aiOpen = supportsAI && openType === "ai";

  const toolbarActions: Array<IconActionProps & { id: string; icon: ReactNode }> = [
    ...(canReveal ? [{
      id: "reveal",
      label: isRevealed ? t("hide") : t("reveal"),
      active: isRevealed,
      icon: isRevealed ? <EyeOff size={14} /> : <Eye size={14} />,
      onClick: () => closeAndRun(() => actions.toggleReveal(item))
    }] : []),
    {
      id: "pin",
      label: item.is_pinned ? t("unpin") : t("pin"),
      active: item.is_pinned,
      "aria-pressed": item.is_pinned,
      icon: item.is_pinned ? <PinOff size={14} /> : <Pin size={14} />,
      onClick: (e) => closeAndRun(() => actions.togglePin(e, item))
    },
    {
      id: "tags",
      label: t("edit_tags"),
      active: isEditingTags,
      "aria-pressed": isEditingTags,
      icon: <Tag size={14} />,
      onClick: () => closeAndRun(() => actions.setTagEditor(item, !wasOpen("tags", isEditingTags)))
    },
    {
      id: "note",
      label: item.note ? t("edit_note") : t("add_note"),
      active: isEditingNote,
      "aria-pressed": isEditingNote,
      icon: <StickyNote size={14} />,
      onClick: () => closeAndRun(() => actions.setNoteEditor(item, !wasOpen("note", isEditingNote)))
    },
    ...(supportsAI ? [{
      id: "ai",
      label: t("ai_assistant"),
      active: aiOpen || isAIProcessing,
      disabled: isAIProcessing,
      icon: isAIProcessing ? <Loader2 size={14} className="animate-spin" /> : <Sparkles size={14} />,
      onClick: () => setPopover(aiOpen ? null : { id: item.id, type: "ai" })
    }] : []),
    {
      id: "open",
      label: t("open"),
      icon: <ExternalLink size={14} />,
      onClick: () => closeAndRun(() => actions.open(item))
    },
    // A sticker floats on top unblurred: only once the image is revealed.
    ...(item.content_type === "image" && !(canReveal && !isRevealed) ? [{
      id: "sticker",
      label: t("pin_sticker"),
      icon: <PictureInPicture2 size={14} />,
      onClick: () => closeAndRun(() => void openPinStickerWindow(item))
    }] : []),
    {
      id: "delete",
      label: t("delete"),
      className: "is-danger",
      icon: <Trash2 size={14} />,
      onClick: (e) => closeAndRun(() => actions.remove(e, item))
    }
  ];
  const [visibleCount, setVisibleCount] = useState(toolbarActions.length);
  const actionCount = toolbarActions.length;
  const pasteLabel = t("detail_paste");

  useLayoutEffect(() => {
    const toolbar = toolbarRef.current?.querySelector<HTMLElement>(".detail-actions");
    const paste = toolbar?.querySelector<HTMLElement>(".is-primary");
    if (!toolbar || !paste) return;

    const measure = () => {
      const width = toolbar.getBoundingClientRect().width;
      const pasteWidth = paste.getBoundingClientRect().width;
      const iconWidth = toolbar.querySelector<HTMLElement>(".detail-action:not(.is-primary)")?.getBoundingClientRect().width || 0;
      const gap = parseFloat(getComputedStyle(toolbar).columnGap) || 0;
      if (!width || !iconWidth) return;
      // Every icon has the same width. Reserve a slot for More only if the
      // complete row does not fit; Paste always stays directly available.
      const fitsAll = pasteWidth + actionCount * (iconWidth + gap) <= width;
      const slots = Math.floor((width - pasteWidth) / (iconWidth + gap));
      setVisibleCount(fitsAll ? actionCount : Math.max(0, slots - 1));
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(toolbar);
    observer.observe(paste);
    return () => observer.disconnect();
  }, [actionCount, pasteLabel]);

  const visibleActions = toolbarActions.slice(0, visibleCount);
  const overflowActions = toolbarActions.slice(visibleCount);
  const aiVisible = visibleActions.some((action) => action.id === "ai");
  const moreOpen = overflowActions.length > 0 && openType === "more";
  const aiInMore = aiOpen && !aiVisible;

  useEffect(() => {
    if (openType === "more" && overflowActions.length === 0) setPopover(null);
  }, [openType, overflowActions.length]);

  useEffect(() => {
    if (!openType) return;
    const onPointerDown = (event: PointerEvent) => {
      if (!toolbarRef.current?.contains(event.target as Node)) setPopover(null);
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      event.preventDefault();
      event.stopPropagation();
      setPopover(null);
      const trigger = openType === "ai" && !aiVisible ? "more" : openType;
      toolbarRef.current?.querySelector<HTMLButtonElement>(`[data-detail-popup="${trigger}"]`)?.focus();
    };
    document.addEventListener("pointerdown", onPointerDown);
    document.addEventListener("keydown", onKeyDown, true);
    return () => {
      document.removeEventListener("pointerdown", onPointerDown);
      document.removeEventListener("keydown", onKeyDown, true);
    };
  }, [openType, aiVisible]);

  const aiMenu = aiOpen && (
    <div id={`${popoverId}-ai`} className="detail-action-popover" role="group" aria-label={t("ai_assistant")}>
      {AI_ACTION_TYPES.map((type) => (
        <button key={type} type="button" onClick={() => closeAndRun(() => actions.runAI(item, type))}>
          <Sparkles size={14} />
          <span>{t(`ai_${type}`)}</span>
        </button>
      ))}
    </div>
  );

  return (
    <div className="detail-actions-wrap" ref={toolbarRef}>
      <div
        className="detail-actions"
        role="toolbar"
        aria-label={t("detail_actions")}
        onPointerDownCapture={() => {
          pressedRef.current = { tags: isEditingTags, note: isEditingNote };
        }}
      >
        {visibleActions.map(({ id, icon, ...props }) => id === "ai" ? (
          <div key={id} className="detail-action-disclosure">
            <IconAction
              {...props}
              aria-expanded={aiOpen}
              aria-controls={aiOpen ? `${popoverId}-ai` : undefined}
              data-detail-popup="ai"
            >
              {icon}
            </IconAction>
            {aiMenu}
          </div>
        ) : (
          <IconAction key={id} {...props}>{icon}</IconAction>
        ))}
        {overflowActions.length > 0 && (
          <div className="detail-action-disclosure">
            <IconAction
              label={t("more_actions")}
              active={moreOpen || aiInMore}
              aria-expanded={moreOpen || aiInMore}
              aria-controls={moreOpen ? `${popoverId}-more` : aiInMore ? `${popoverId}-ai` : undefined}
              data-detail-popup="more"
              onClick={() => setPopover(moreOpen || aiInMore ? null : { id: item.id, type: "more" })}
            >
              <MoreHorizontal size={16} />
            </IconAction>
            {moreOpen && (
              <div id={`${popoverId}-more`} className="detail-action-popover" role="group" aria-label={t("more_actions")}>
                {overflowActions.map(({ id, label, icon, active: _active, ...props }) => (
                  <button key={id} type="button" {...props}>
                    {icon}<span>{label}</span>
                  </button>
                ))}
              </div>
            )}
            {aiInMore && aiMenu}
          </div>
        )}
        <button type="button" className="btn-icon detail-action is-primary" onClick={() => closeAndRun(() => actions.paste(item))}>
          <ClipboardPaste size={14} />
          <span>{pasteLabel}</span>
        </button>
      </div>
    </div>
  );
};

const ClipboardDetailPane = ({
  item,
  t,
  language,
  actions,
  canReveal,
  isSensitiveHidden,
  isRevealed,
  isEditingTags,
  isEditingNote,
  aiEnabled,
  isAIProcessing,
  aiDetail,
  showSourceAppIcon,
  enhancedPreview = true,
  tagInput,
  tagSuggestions,
  onTagInput,
  noteDraft,
  onNoteDraftChange
}: ClipboardDetailPaneProps) => {
  const originalItem = useMemo(() => item && aiDetail ? { ...item, ...aiDetail.original } : item, [item, aiDetail]);
  const fetchedText = useFullContent(originalItem, !isSensitiveHidden && !aiDetail);
  const text = aiDetail?.original.content ?? fetchedText;
  const [imageSize, setImageSize] = useState<{ id: number; w: number; h: number } | null>(null);
  const [imageFailedId, setImageFailedId] = useState<number | null>(null);
  const [appIcon, setAppIcon] = useState<string | null>(null);
  const [copiedCellKey, setCopiedCellKey] = useState<string | null>(null);
  const [previewModeOverride, setPreviewModeOverride] = useState<{ id: number; enhanced: boolean } | null>(null);
  const copiedTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);

  useEffect(() => {
    setPreviewModeOverride(null);
  }, [enhancedPreview]);

  useEffect(() => {
    setCopiedCellKey(null);
    if (copiedTimerRef.current) {
      clearTimeout(copiedTimerRef.current);
      copiedTimerRef.current = null;
    }
  }, [item?.id]);

  useEffect(() => () => {
    if (copiedTimerRef.current) clearTimeout(copiedTimerRef.current);
  }, []);

  const copyDetailSnippet = (key: string, value: string) => {
    actions.copyAIText(value);
    setCopiedCellKey(key);
    if (copiedTimerRef.current) clearTimeout(copiedTimerRef.current);
    copiedTimerRef.current = setTimeout(() => {
      setCopiedCellKey((current) => (current === key ? null : current));
      copiedTimerRef.current = null;
    }, 1200);
  };

  const sourcePath = item?.source_app_path?.trim() || null;
  useEffect(() => {
    if (!showSourceAppIcon || !sourcePath) {
      setAppIcon(null);
      return;
    }
    const cached = peekSourceAppIcon(sourcePath);
    if (cached !== undefined) {
      setAppIcon(cached ?? null);
      return;
    }
    let alive = true;
    setAppIcon(null);
    void getSourceAppIcon(sourcePath).then((icon) => {
      if (alive) setAppIcon(icon);
    });
    return () => {
      alive = false;
    };
  }, [sourcePath, showSourceAppIcon]);

  const filePaths = useMemo(
    () => (item?.content_type === "file" ? item.content.split("\n").map((p) => p.trim()).filter(Boolean) : []),
    [item]
  );
  const listedFilePaths = useMemo(() => filePaths.slice(0, MAX_LISTED_FILES), [filePaths]);
  const [fileMetaMap, setFileMetaMap] = useState<Map<string, FileMetadata | null>>(() => {
    const map = new Map<string, FileMetadata | null>();
    for (const p of listedFilePaths) {
      const cached = peekFileMetadata(p);
      if (cached !== undefined) map.set(p, cached);
    }
    return map;
  });
  const [fileIconMap, setFileIconMap] = useState<Map<string, string | null>>(() => {
    const map = new Map<string, string | null>();
    for (const p of listedFilePaths.slice(0, MAX_DETAIL_FILE_ICONS)) {
      const cached = peekFileIcon(p);
      if (cached !== undefined) map.set(p, cached);
    }
    return map;
  });

  useEffect(() => {
    if (!item || item.content_type !== "file" || isSensitiveHidden || listedFilePaths.length === 0) {
      setFileMetaMap(new Map());
      return;
    }
    const cached = new Map<string, FileMetadata | null>();
    for (const p of listedFilePaths) {
      const hit = peekFileMetadata(p);
      if (hit !== undefined) cached.set(p, hit);
    }
    setFileMetaMap(cached);
    if (cached.size === listedFilePaths.length) return;

    let alive = true;
    void getFilesMetadata(listedFilePaths).then((resolved) => {
      if (alive) setFileMetaMap(resolved);
    });
    return () => {
      alive = false;
    };
  }, [item, isSensitiveHidden, listedFilePaths]);

  useEffect(() => {
    if (!item || item.content_type !== "file" || isSensitiveHidden || listedFilePaths.length === 0) {
      setFileIconMap(new Map());
      return;
    }
    const targets = listedFilePaths.slice(0, MAX_DETAIL_FILE_ICONS);
    const cached = new Map<string, string | null>();
    const pending: string[] = [];
    for (const p of targets) {
      const hit = peekFileIcon(p);
      if (hit !== undefined) cached.set(p, hit);
      else pending.push(p);
    }
    setFileIconMap(cached);
    if (pending.length === 0) return;

    let alive = true;
    void Promise.all(pending.map((p) => getFileIcon(p).then((icon) => [p, icon] as const))).then((entries) => {
      if (!alive) return;
      setFileIconMap((prev) => {
        const next = new Map(prev);
        for (const [p, icon] of entries) next.set(p, icon);
        return next;
      });
    });
    return () => {
      alive = false;
    };
  }, [item, isSensitiveHidden, listedFilePaths]);

  // The file shown below the list; the first previewable one until another is picked.
  const [pickedFile, setPickedFile] = useState<{ id: number; path: string } | null>(null);
  const previewPath = (pickedFile?.id === item?.id ? pickedFile?.path : undefined)
    ?? filePaths.find(isTextPreviewable);
  const originalType = originalItem?.content_type ?? item?.content_type ?? "";
  const parsedColor = useMemo(
    () => (item ? parseStandaloneColor(originalType, text) : null),
    [item, originalType, text]
  );
  const parsedLink = useMemo(
    () => (item && (originalType === "url" || originalType === "link")
      ? parseLinkPreview(text)
      : null),
    [item, originalType, text]
  );
  const codeLang = useMemo(
    () => (item && originalType === "code" && !parsedColor ? detectCodeLanguage(text) : null),
    [item, originalType, parsedColor, text]
  );

  if (!item) {
    return <div className="detail-empty">{t("detail_empty")}</div>;
  }

  const locale = localeFor(language);
  const supportsEnhancedPreview = !isSensitiveHidden && (
    item.content_type === "file" ||
    !!parsedColor ||
    !!parsedLink ||
    originalType === "code"
  );
  const effectiveEnhanced = previewModeOverride?.id === item.id
    ? previewModeOverride.enhanced
    : enhancedPreview;
  const formatTime = (ms?: number) => (ms
    ? new Date(ms).toLocaleString(locale, {
        month: "short",
        day: "numeric",
        hour: "2-digit",
        minute: "2-digit"
      })
    : "");
  const copiedAt = item.created_at || item.timestamp;
  const displayText = text.length > MAX_DISPLAY_CHARS ? text.slice(0, MAX_DISPLAY_CHARS) : text;

  const missingLabel = language === "en"
    ? "File unavailable"
    : language === "tw"
      ? "檔案不存在"
      : "文件不存在";

  const colorLabels = language === "en"
    ? {
        copyHint: "Click to copy",
        copied: "Copied",
        whiteBg: "On white",
        blackBg: "On black",
      }
    : language === "tw"
      ? {
          copyHint: "點擊複製",
          copied: "已複製",
          whiteBg: "白底對比",
          blackBg: "黑底對比",
        }
      : {
          copyHint: "点击复制",
          copied: "已复制",
          whiteBg: "白底对比",
          blackBg: "黑底对比",
        };

  const linkLabels = language === "en"
    ? {
        openLink: "Open link",
        paramsTitle: "Query parameters",
        moreParams: (n: number) => `+${n} more parameters`,
      }
    : language === "tw"
      ? {
          openLink: "開啟連結",
          paramsTitle: "查詢參數",
          moreParams: (n: number) => `另有 ${n} 個參數`,
        }
      : {
          openLink: "打开链接",
          paramsTitle: "查询参数",
          moreParams: (n: number) => `另有 ${n} 个参数`,
        };

  let detailHeaderInfo = "";
  if (item.content_type === "file" && !isSensitiveHidden) {
    if (filePaths.length === 1 && effectiveEnhanced) {
      const singleMeta = fileMetaMap.get(filePaths[0]);
      if (singleMeta?.exists) {
        detailHeaderInfo = singleMeta.is_dir
          ? describeFileKind("", true, language)
          : formatFileSize(singleMeta.size);
      }
    } else if (filePaths.length > 1) {
      let totalBytes = 0;
      let sizedCount = 0;
      if (effectiveEnhanced) {
        for (const p of listedFilePaths) {
          const m = fileMetaMap.get(p);
          if (m?.exists && !m.is_dir && typeof m.size === "number") {
            totalBytes += m.size;
            sizedCount += 1;
          }
        }
      }
      const totalLabel = sizedCount > 0 ? formatFileSize(totalBytes) : "";
      detailHeaderInfo = totalLabel
        ? `${t("detail_files")}: ${filePaths.length} · ${totalLabel}`
        : `${t("detail_files")}: ${filePaths.length}`;
    }
  } else if (parsedColor && effectiveEnhanced && !isSensitiveHidden) {
    detailHeaderInfo = parsedColor.hasAlpha && parsedColor.alphaPercent
      ? `${parsedColor.format} · ${parsedColor.alphaPercent}`
      : "HEX · RGB · HSL";
  } else if (parsedLink && effectiveEnhanced && !isSensitiveHidden) {
    detailHeaderInfo = parsedLink.host || parsedLink.protocol;
  } else if (codeLang && effectiveEnhanced && !isSensitiveHidden) {
    const lineCount = text.split(/\r?\n/).length;
    const lineUnit = language === "en" ? (lineCount === 1 ? "line" : "lines") : "行";
    detailHeaderInfo = `${codeLang.label} · ${lineCount} ${lineUnit}`;
  }

  let preview: ReactNode;
  if (isSensitiveHidden) {
    preview = (
      <div className="detail-sensitive">
        <EyeOff size={20} />
        <span>{t("detail_sensitive_hidden")}</span>
      </div>
    );
  } else if (item.content_type === "image") {
    // The list row and compact preview already show a placeholder for a
    // missing image; the detail pane showed the browser's broken-image icon.
    preview = (item.is_external && item.file_preview_exists === false) || imageFailedId === item.id ? (
      <div className="detail-sensitive">
        <ImageOff size={20} />
        <span>{t("image_deleted")}</span>
      </div>
    ) : (
      <img
        className="detail-image"
        src={mediaSrc(item)}
        alt={t("image_preview")}
        draggable={false}
        decoding="async"
        onLoad={(e) => setImageSize({ id: item.id, w: e.currentTarget.naturalWidth, h: e.currentTarget.naturalHeight })}
        onError={() => setImageFailedId(item.id)}
      />
    );
  } else if (item.content_type === "video") {
    preview = <video className="detail-image" src={mediaSrc(item)} controls muted preload="metadata" />;
  } else if (item.content_type === "file") {
    const choosable = filePaths.length > 1;
    if (!effectiveEnhanced) {
      preview = (
        <>
          <ul className={`detail-files${choosable && previewPath ? " has-preview" : ""}`}>
            {listedFilePaths.map((path) => (
              <li key={path}>
                {choosable && isTextPreviewable(path) ? (
                  <button
                    type="button"
                    className="detail-file-raw-btn"
                    aria-pressed={path === previewPath}
                    onClick={() => setPickedFile({ id: item.id, path })}
                  >
                    {path}
                  </button>
                ) : (
                  <div className="detail-file-raw-path">{path}</div>
                )}
              </li>
            ))}
            {filePaths.length > MAX_LISTED_FILES && (
              <li className="detail-files-more">
                {t("detail_more_files").replace("{count}", String(filePaths.length - MAX_LISTED_FILES))}
              </li>
            )}
          </ul>
          <TextFilePreview path={previewPath} language={language} enhanced={false} />
        </>
      );
    } else if (!choosable && filePaths.length === 1) {
      const path = filePaths[0];
      const { fileName, dirPath, extension } = splitFilePath(path);
      const meta = fileMetaMap.get(path);
      const nativeIcon = fileIconMap.get(path);
      const isMissing = item.file_preview_exists === false || meta?.exists === false;
      const isDir = meta?.is_dir ?? false;
      const kindLabel = describeFileKind(extension, isDir, language);
      const sizeLabel = meta?.exists && !isDir ? formatFileSize(meta.size) : "";
      const metaSummary = isMissing
        ? missingLabel
        : sizeLabel
          ? `${sizeLabel} · ${kindLabel}`
          : kindLabel;

      preview = (
        <>
          <div className={`detail-file-card${isMissing ? " is-missing" : ""}`} title={path}>
            <div className="detail-file-icon">
              {nativeIcon ? (
                <img src={nativeIcon} alt="" className="detail-file-icon-img" draggable={false} />
              ) : (
                <FileTypeIcon filePath={path} isDir={isDir} size={34} />
              )}
            </div>
            <div className="detail-file-info">
              <strong className="detail-file-name">{fileName}</strong>
              {dirPath && <span className="detail-file-dir">{dirPath}</span>}
              <span className="detail-file-meta">{metaSummary}</span>
            </div>
          </div>
          <TextFilePreview path={previewPath} language={language} enhanced onCopy={actions.copyAIText} />
        </>
      );
    } else {
      // With several files, the list comes first and each previewable one can be
      // picked; the preview sits below showing whichever file is selected.
      preview = (
        <>
          <ul className={`detail-files${choosable && previewPath ? " has-preview" : ""}`}>
            {listedFilePaths.map((path) => {
              const { fileName, dirPath, extension } = splitFilePath(path);
              const meta = fileMetaMap.get(path);
              const nativeIcon = fileIconMap.get(path);
              const isMissing = meta?.exists === false;
              const isDir = meta?.is_dir ?? false;
              const kindLabel = describeFileKind(extension, isDir, language);
              const badgeText = isMissing
                ? missingLabel
                : isDir
                  ? kindLabel
                  : formatFileSize(meta?.size);
              const subLine = dirPath ? `${dirPath} · ${kindLabel}` : kindLabel;

              const rowContent = (
                <>
                  <div className="detail-file-icon is-compact">
                    {nativeIcon ? (
                      <img src={nativeIcon} alt="" className="detail-file-icon-img" draggable={false} />
                    ) : (
                      <FileTypeIcon filePath={path} isDir={isDir} size={24} />
                    )}
                  </div>
                  <div className="detail-file-row-body">
                    <div className="detail-file-row-head">
                      <strong className="detail-file-name">{fileName}</strong>
                      {badgeText && (
                        <span className={`file-size-badge${isMissing ? " is-missing" : ""}`}>
                          {badgeText}
                        </span>
                      )}
                    </div>
                    <span className="detail-file-row-sub">{subLine}</span>
                  </div>
                </>
              );

              return (
                <li key={path}>
                  {isTextPreviewable(path) ? (
                    <button
                      type="button"
                      className="detail-file-row"
                      aria-pressed={path === previewPath}
                      title={path}
                      onClick={() => setPickedFile({ id: item.id, path })}
                    >
                      {rowContent}
                    </button>
                  ) : (
                    <div className="detail-file-row" title={path}>{rowContent}</div>
                  )}
                </li>
              );
            })}
            {filePaths.length > MAX_LISTED_FILES && (
              <li className="detail-files-more">
                {t("detail_more_files").replace("{count}", String(filePaths.length - MAX_LISTED_FILES))}
              </li>
            )}
          </ul>
          <TextFilePreview path={previewPath} language={language} enhanced onCopy={actions.copyAIText} />
        </>
      );
    }
  } else if (originalItem?.content_type === "rich_text" && originalItem.html_content) {
    preview = <HtmlContent htmlContent={originalItem.html_content} fallbackText={text} className="detail-rich" eager />;
  } else if (parsedColor && effectiveEnhanced) {
    const colorCells = [
      { key: "hex", label: parsedColor.hasAlpha ? "HEXA" : "HEX", display: parsedColor.hex, copy: parsedColor.hex },
      { key: "rgb", label: parsedColor.hasAlpha ? "RGBA" : "RGB", display: parsedColor.rgbDisplay, copy: parsedColor.rgbCopy },
      { key: "hsl", label: parsedColor.hasAlpha ? "HSLA" : "HSL", display: parsedColor.hslDisplay, copy: parsedColor.hslCopy },
    ];
    const heroPill = parsedColor.alphaPercent
      ? `${parsedColor.format} · ${parsedColor.alphaPercent}`
      : parsedColor.format;
    const wcagBadge = (ratio: number) => (ratio >= 7 ? "AAA" : ratio >= 4.5 ? "AA" : null);
    const whiteGrade = wcagBadge(parsedColor.contrastWhite);
    const blackGrade = wcagBadge(parsedColor.contrastBlack);

    preview = (
      <div className="detail-color-card">
        <div className={`detail-color-hero${parsedColor.hasAlpha ? " has-alpha" : ""}`}>
          <div className="detail-color-hero-fill" style={{ background: parsedColor.cssColor }} />
          <div className={`detail-color-hero-content ${parsedColor.heroTextTone === "light" ? "is-light-text" : "is-dark-text"}`}>
            <strong className="detail-color-hero-value">{parsedColor.raw}</strong>
            <span className="detail-color-hero-pill">{heroPill}</span>
          </div>
        </div>
        <div className="detail-color-grid">
          {colorCells.map((cell) => {
            const isCopied = copiedCellKey === `color:${cell.key}`;
            return (
              <button
                key={cell.key}
                type="button"
                className={`detail-color-cell${isCopied ? " is-copied" : ""}`}
                title={isCopied ? colorLabels.copied : `${colorLabels.copyHint}: ${cell.copy}`}
                onClick={() => copyDetailSnippet(`color:${cell.key}`, cell.copy)}
              >
                <span className="detail-color-cell-head">
                  <small>{cell.label}</small>
                  {isCopied ? <Check size={11} aria-hidden="true" /> : <Copy size={11} aria-hidden="true" />}
                </span>
                <code>{cell.display}</code>
              </button>
            );
          })}
        </div>
        <div className="detail-color-contrast">
          <span className="detail-color-contrast-item">
            <span>{colorLabels.whiteBg}</span>
            <strong>{`${parsedColor.contrastWhite.toFixed(1)}:1`}</strong>
            {whiteGrade && <em className="detail-color-wcag">{whiteGrade}</em>}
          </span>
          <span className="detail-color-contrast-item">
            <span>{colorLabels.blackBg}</span>
            <strong>{`${parsedColor.contrastBlack.toFixed(1)}:1`}</strong>
            {blackGrade && <em className="detail-color-wcag">{blackGrade}</em>}
          </span>
        </div>
      </div>
    );
  } else if (parsedLink && effectiveEnhanced) {
    const linkPathLine = `${parsedLink.pathname}${parsedLink.hash}`;
    preview = (
      <div className="detail-link-stack">
        <div className="detail-link-card">
          <div className="detail-link-icon" aria-hidden="true">
            {parsedLink.isMailto ? (
              <Mail size={20} />
            ) : parsedLink.isHttp ? (
              <Globe size={20} />
            ) : (
              <Link2 size={20} />
            )}
          </div>
          <div className="detail-link-body">
            <div className="detail-link-head">
              <span className={`link-protocol-badge${parsedLink.isSecure ? " is-secure" : ""}`}>
                {parsedLink.isSecure ? <Lock size={10} aria-hidden="true" /> : <Globe size={10} aria-hidden="true" />}
                <span>{parsedLink.protocol}</span>
              </span>
              {parsedLink.host && <strong className="detail-link-host">{parsedLink.host}</strong>}
            </div>
            <div className="detail-link-url-row">
              <span className="detail-link-url-text">{parsedLink.raw}</span>
              <button
                type="button"
                className="detail-link-open-btn"
                title={linkLabels.openLink}
                aria-label={linkLabels.openLink}
                onClick={() => actions.open(item)}
              >
                <ExternalLink size={13} aria-hidden="true" />
              </button>
            </div>
            {linkPathLine && (
              <div className="detail-link-path" title={linkPathLine}>{linkPathLine}</div>
            )}
          </div>
        </div>
        {parsedLink.params.length > 0 && (
          <div className="detail-link-params">
            <div className="detail-link-params-head">
              <span>{linkLabels.paramsTitle}</span>
              <span className="detail-link-params-badge">{parsedLink.totalParams}</span>
            </div>
            <div className="detail-link-params-list">
              {parsedLink.params.map((param, idx) => {
                const cellKey = `param:${idx}:${param.key}`;
                const isCopied = copiedCellKey === cellKey;
                return (
                  <button
                    key={cellKey}
                    type="button"
                    className={`detail-link-param-row${isCopied ? " is-copied" : ""}`}
                    title={isCopied ? colorLabels.copied : `${colorLabels.copyHint}: ${param.value || param.key}`}
                    onClick={() => copyDetailSnippet(cellKey, param.value || param.key)}
                  >
                    <span className="detail-link-param-key">{param.key}</span>
                    <span className="detail-link-param-val">{param.value || "—"}</span>
                    <span className="detail-link-param-copy" aria-hidden="true">
                      {isCopied ? <Check size={11} /> : <Copy size={11} />}
                    </span>
                  </button>
                );
              })}
              {parsedLink.moreParamsCount > 0 && (
                <div className="detail-link-params-more">
                  {linkLabels.moreParams(parsedLink.moreParamsCount)}
                </div>
              )}
            </div>
          </div>
        )}
      </div>
    );
  } else if (originalType === "code" && effectiveEnhanced) {
    preview = (
      <HighlightedCode
        code={displayText}
        language={language}
        onCopy={actions.copyAIText}
        truncatedHint={
          text.length > MAX_DISPLAY_CHARS
            ? t("detail_truncated").replace("{n}", MAX_DISPLAY_CHARS.toLocaleString(locale))
            : undefined
        }
      />
    );
  } else {
    preview = (
      <pre className={`detail-text${originalItem?.content_type === "code" ? " is-code" : ""}`}>
        {displayText}
        {text.length > MAX_DISPLAY_CHARS && (
          <span className="detail-truncated">{t("detail_truncated").replace("{n}", MAX_DISPLAY_CHARS.toLocaleString(locale))}</span>
        )}
      </pre>
    );
  }

  return (
    <>
      <div className="detail-header">
        <div className="detail-context">
          {showSourceAppIcon && appIcon && <img className="detail-app-icon" src={appIcon} alt="" />}
          <span
            className="detail-source-name"
            title={item.source_app || undefined}
            aria-label={`${t("detail_source")}: ${item.source_app || "—"}`}
          >
            {item.source_app || t(typeLabelKey(originalType))}
          </span>
          {item.source_app && <span className="detail-content-type">{t(typeLabelKey(originalType))}</span>}
          {item.content_type === "image" && imageSize?.id === item.id && (
            <span className="detail-media-info">{`${imageSize.w} × ${imageSize.h}`}</span>
          )}
          {detailHeaderInfo && <span className="detail-media-info">{detailHeaderInfo}</span>}
        </div>
        <div className="detail-header-right">
          {supportsEnhancedPreview && (
            <button
              type="button"
              className={`detail-mode-toggle${!effectiveEnhanced ? " is-raw" : ""}`}
              aria-pressed={!effectiveEnhanced}
              title={effectiveEnhanced ? t("detail_view_raw") : t("detail_view_enhanced")}
              onClick={() => setPreviewModeOverride({ id: item.id, enhanced: !effectiveEnhanced })}
            >
              {effectiveEnhanced ? t("detail_view_raw") : t("detail_view_enhanced")}
            </button>
          )}
          {!!copiedAt && (
            <time
              className="detail-timestamp"
              dateTime={new Date(copiedAt).toISOString()}
              title={`${t("detail_copied_at")}: ${new Date(copiedAt).toLocaleString(locale)}`}
            >
              {formatTime(copiedAt)}
            </time>
          )}
        </div>
      </div>
      {/* Keyed by id so switching entries resets scroll. */}
      <div className="detail-preview" key={`preview-${item.id}`}>
        {aiDetail && !isSensitiveHidden && (
          <div className="detail-ai-heading">
            <h3>{t("ai_original")}</h3>
            <button type="button" className="detail-ai-copy" onClick={() => actions.copyAIText(text)}>{t("ai_copy_original")}</button>
          </div>
        )}
        {preview}
        {aiDetail && !isSensitiveHidden && (
          <Suspense fallback={<p className="detail-ai-hint">{t("ai_processing")}</p>}>
            <DetailAIResult key={`ai-${item.id}`} detail={aiDetail} t={t} onCopy={actions.copyAIText}
              onSupplement={(input) => actions.supplementAI(item, input)}
              onApply={() => actions.applyAI(item)} onDiscard={() => actions.discardAI(item)} />
          </Suspense>
        )}
        {!!(item.tags?.length || item.note || isEditingTags || isEditingNote) && (
          <section className="detail-annotations" aria-label={t("detail_information")}>
            {!!item.tags?.length && !isEditingTags && (
              <div className="detail-tags" aria-label={t("detail_tags")}>
                {item.tags.map((tag) => <span className="detail-tag" key={tag}>#{tag}</span>)}
              </div>
            )}
            {item.note && !isEditingNote && (
              <div className="detail-note" aria-label={t("detail_note")}>
                <StickyNote size={13} aria-hidden="true" />
                <p>{item.note}</p>
              </div>
            )}
            {(isEditingTags || isEditingNote) && (
              <DetailAnnotationEditor
                item={item}
                t={t}
                actions={actions}
                isEditingTags={isEditingTags}
                tagInput={tagInput}
                tagSuggestions={tagSuggestions}
                onTagInput={onTagInput}
                noteDraft={noteDraft}
                onNoteDraftChange={onNoteDraftChange}
              />
            )}
          </section>
        )}
      </div>
      <DetailActionBar
        key={`actions-${item.id}`}
        item={item}
        t={t}
        actions={actions}
        canReveal={canReveal}
        isRevealed={isRevealed}
        isEditingTags={isEditingTags}
        isEditingNote={isEditingNote}
        aiEnabled={aiEnabled}
        isAIProcessing={isAIProcessing}
      />
    </>
  );
};

export default memo(ClipboardDetailPane);
