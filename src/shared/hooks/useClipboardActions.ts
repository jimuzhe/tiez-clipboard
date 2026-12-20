import { useCallback } from "react";
import { failureText } from "../lib/errorMessage";
import { invoke } from "@tauri-apps/api/core";
import type { Dispatch, RefObject, SetStateAction } from "react";
import type { MouseEvent as ReactMouseEvent } from "react";
import type { ClipboardEntry } from "../types";
import type { VirtualClipboardListHandle } from "../../features/clipboard/types";
import { reconcileHistoryTags } from "../lib/historyState";
import {
  applyCopyPlugins,
  applyPastePlugins,
  hasCopyHooks,
  hasPasteHooks,
  TEXT_CONTENT_TYPES,
} from "../../features/plugins/pluginEngine";

/**
 * Run plugin transforms over the full text. Returns the transformed text
 * when a plugin changed it (sent as contentOverride so the backend does not
 * substitute the stored original), or undefined when unchanged.
 */
const pluginTransform = async (
  kind: "paste" | "copy",
  id: number,
  content: string,
  contentType: string
): Promise<string | undefined> => {
  if (!TEXT_CONTENT_TYPES.has(contentType)) return undefined;
  if (kind === "paste" ? !hasPasteHooks() : !hasCopyHooks()) return undefined;
  let full = content;
  if (id !== 0 && content.length >= 1990) {
    try {
      full = await invoke<string>("get_clipboard_content", { id });
    } catch {
      full = content;
    }
  }
  const meta = { id, contentType };
  const next = kind === "paste"
    ? await applyPastePlugins(full, meta)
    : await applyCopyPlugins(full, meta);
  return next !== full ? next : undefined;
};

interface UseClipboardActionsOptions {
  t: (key: string) => string;
  pushToast: (msg: string, duration?: number) => number;
  deleteAfterPaste: boolean;
  moveToTopAfterPaste: boolean;
  /** Clicking (or Enter on) an item only copies it; the user pastes (#175). */
  clickCopyOnly: boolean;
  isWindowPinned: boolean;
  setSearch: (val: string) => void;
  setHistory: Dispatch<SetStateAction<ClipboardEntry[]>>;
  virtualListRef: RefObject<VirtualClipboardListHandle | null>;
}

// Files and media are read by id on the backend; sending their content is waste.
const invokeContentFor = (id: number, content: string, contentType: string) =>
  id !== 0 && (contentType === "image" || contentType === "video" || contentType === "file")
    ? ""
    : content;

export const useClipboardActions = ({
  t,
  pushToast,
  deleteAfterPaste,
  moveToTopAfterPaste,
  clickCopyOnly,
  isWindowPinned,
  setSearch,
  setHistory,
  virtualListRef
}: UseClipboardActionsOptions) => {
  const copyToClipboard = useCallback(
    async (
      id: number,
      content: string,
      contentType: string,
      pasteWithFormat = true,
      isPinned = false,
      tags: string[] = []
    ) => {
      try {
        if (document.activeElement instanceof HTMLElement) {
          document.activeElement.blur();
        }

        const invokeContent = invokeContentFor(id, content, contentType);

        if (clickCopyOnly) {
          const contentOverride = await pluginTransform("copy", id, content, contentType);
          await invoke("copy_to_clipboard", {
            content: invokeContent,
            contentOverride,
            contentType,
            paste: false,
            id: id,
            deleteAfterUse: false,
            pasteWithFormat,
            moveToTop: false
          });
          setSearch("");
          // Out of the way so the user can paste where they want; a pinned
          // window stays, so confirm instead.
          if (isWindowPinned) {
            pushToast(t("copied_to_clipboard"), 1500);
          } else {
            await invoke("hide_window_cmd");
          }
          return;
        }

        const shouldDelete = deleteAfterPaste && !isPinned && tags.length === 0;
        const contentOverride = await pluginTransform("paste", id, content, contentType);
        await invoke("copy_to_clipboard", {
          content: invokeContent,
          contentOverride,
          contentType,
          paste: true,
          id: id,
          deleteAfterUse: shouldDelete,
          pasteWithFormat,
          moveToTop: moveToTopAfterPaste
        });

        if (moveToTopAfterPaste && !shouldDelete) {
          const now = Date.now();
          setHistory((prev) =>
            prev.map((item) =>
              item.id === id
                ? { ...item, timestamp: now, sort_at: now, last_used_at: now }
                : item
            )
          );
        }

        setSearch("");
      } catch (err) {
        // The backend event opens the actionable permission dialog.
        if (String(err).includes("accessibility_permission_required")) return;
        const errorMsg = failureText(t("copy_failed"), err);
        pushToast(errorMsg, 3000);
      }
    },
    [clickCopyOnly, deleteAfterPaste, isWindowPinned, moveToTopAfterPaste, pushToast, setHistory, setSearch, t]
  );

  // Shift+Enter: put the entry on the clipboard and keep the window open, so
  // the user can go on browsing (unlike 「点击只复制」, which hides it).
  const copyWithoutPaste = useCallback(
    async ({ id, content, content_type }: ClipboardEntry) => {
      try {
        const contentOverride = await pluginTransform("copy", id, content, content_type);
        await invoke("copy_to_clipboard", {
          content: invokeContentFor(id, content, content_type),
          contentOverride,
          contentType: content_type,
          paste: false,
          id,
          deleteAfterUse: false,
          pasteWithFormat: true,
          moveToTop: false
        });
        pushToast(t("copied_to_clipboard"), 1500);
      } catch (err) {
        pushToast(failureText(t("copy_failed"), err), 3000);
      }
    },
    [pushToast, t]
  );

  const openContent = useCallback(
    async (item: ClipboardEntry) => {
      try {
        await invoke("open_content", {
          id: item.id,
          content: item.content,
          contentType: item.content_type
        });
      } catch (err) {
        const errorMsg = String(err).includes("file_missing")
          ? t("open_file_missing")
          : failureText(t("open_failed"), err);
        pushToast(errorMsg, 3000);
      }
    },
    [pushToast, t]
  );

  const deleteEntryById = useCallback(
    async (id: number): Promise<boolean> => {
      try {
        await invoke("delete_clipboard_entry", { id });
        setHistory((prev) => prev.filter((item) => item.id !== id));
        return true;
      } catch (err) {
        const errorMsg = failureText(t("delete_failed"), err);
        pushToast(errorMsg, 3000);
        return false;
      }
    },
    [pushToast, setHistory, t]
  );

  const deleteEntry = useCallback(
    async (e: ReactMouseEvent, id: number) => {
      e.stopPropagation();
      await deleteEntryById(id);
    },
    [deleteEntryById]
  );

  const togglePin = useCallback(
    async (e: ReactMouseEvent, id: number, currentPinned: boolean) => {
      e.stopPropagation();
      try {
        await invoke("toggle_clipboard_pin", { id, isPinned: !currentPinned });
        const now = Date.now();
        setHistory((prev) =>
          prev
            .map((item) =>
              item.id === id
                ? { ...item, is_pinned: !currentPinned, timestamp: now, sort_at: now }
                : item
            )
            .sort((a, b) => {
              if (a.is_pinned === b.is_pinned) {
                return (b.sort_at || b.timestamp) - (a.sort_at || a.timestamp);
              }
              return a.is_pinned ? -1 : 1;
            })
        );
      } catch (err) {
        const errorMsg =
          failureText(currentPinned ? t("unpin_failed") : t("pin_failed"), err);
        pushToast(errorMsg, 3000);
      }
    },
    [pushToast, setHistory, t]
  );

  const toggleFavorite = useCallback(
    async (e: ReactMouseEvent, id: number, currentFavorite: boolean) => {
      e.stopPropagation();
      try {
        await invoke("toggle_clipboard_favorite", { id, isFavorite: !currentFavorite });
        setHistory((prev) =>
          prev.map((item) =>
            item.id === id ? { ...item, is_favorite: !currentFavorite } : item
          )
        );
      } catch (err) {
        pushToast(failureText(currentFavorite ? t("unfavorite_failed") : t("favorite_failed"), err), 3000);
      }
    },
    [pushToast, setHistory, t]
  );

  const handleUpdateTags = useCallback(
    async (id: number, newTags: string[]) => {
      try {
        const newId = await invoke<number>("update_tags", { id, tags: newTags });
        setHistory((prev) =>
          reconcileHistoryTags(prev, id, newId, newTags)
        );

        setTimeout(() => {
          if (virtualListRef.current) {
            virtualListRef.current.resetAfterIndex(0);
          }
        }, 0);
      } catch (err) {
        console.error("更新标签失败", err);
        pushToast(failureText(t("save_tags_failed"), err), 4000);
      }
    },
    [pushToast, setHistory, t, virtualListRef]
  );

  const handleUpdateNote = useCallback(
    async (id: number, note: string) => {
      const cleaned = note.trim();
      try {
        await invoke("update_entry_note", { id, note: cleaned });
        setHistory((prev) =>
          prev.map((item) => (item.id === id ? { ...item, note: cleaned } : item))
        );
        setTimeout(() => {
          if (virtualListRef.current) {
            virtualListRef.current.resetAfterIndex(0);
          }
        }, 0);
      } catch (err) {
        console.error("更新备注失败", err);
        pushToast(failureText(t("save_note_failed"), err), 4000);
      }
    },
    [pushToast, setHistory, t, virtualListRef]
  );

  return {
    copyToClipboard,
    copyWithoutPaste,
    openContent,
    deleteEntry,
    deleteEntryById,
    togglePin,
    toggleFavorite,
    handleUpdateTags,
    handleUpdateNote
  };
};
