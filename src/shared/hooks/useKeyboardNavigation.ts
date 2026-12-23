import { useEffect, useRef } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import type { RefObject } from "react";
import { matchesHotkey } from "./useHotkeyMatching";
import { isMacPlatform } from "../lib/platform";
import { isTauriRuntime } from "../lib/tauriRuntime";
import { notePointerPick } from "../lib/pointerPick";
import { hasOpenModal, isListCovered, isOtherTextField } from "../lib/listKeys";
import type { ClipboardEntry } from "../types";

interface UseKeyboardNavigationOptions {
  filteredHistory: ClipboardEntry[];
  selectedIndex: number;
  selectedItemId: number | null;
  setSelectedIndex: (val: number | ((prev: number) => number)) => void;
  setSelectedItemId: (val: number | null) => void;
  isKeyboardMode: boolean;
  setIsKeyboardMode: (val: boolean | ((prev: boolean) => boolean)) => void;
  showSettings: boolean;
  showTagManager: boolean;
  showEmojiPanel: boolean;
  chatMode: boolean;
  editingTagsId: number | null;
  editingNoteId: number | null;
  arrowKeySelection: boolean;
  plainPasteHotkey: string;
  searchInputRef: RefObject<HTMLInputElement | null>;
  copyToClipboard: (
    id: number,
    content: string,
    contentType: string,
    pasteWithFormat?: boolean,
    isPinned?: boolean,
    tags?: string[]
  ) => Promise<void>;
  /** Shift+Enter: copies an entry without pasting; the window stays open. */
  copyWithoutPaste: (item: ClipboardEntry) => Promise<void>;
  /** Tab / Shift+Tab: moves to the next / previous category tab. */
  cycleCategory: (step: 1 | -1) => void;
  setSearch: (val: string) => void;
  /** First search result: what Enter pastes before any row is picked. */
  searchTopHitId: number | null;
  /** Enter pastes like a left click; false when the user set that to plain text. */
  primaryPasteKeepsFormat: boolean;
  /** Deletes an entry from the keyboard; false if it was refused or failed. */
  deleteItem: (item: ClipboardEntry) => Promise<boolean>;
}

const hasOpenPopup = () =>
  Array.from(
    document.querySelectorAll<HTMLElement>('[role="menu"], [role="dialog"], [role="listbox"], .detail-action-popover')
  ).some((element) => element.getClientRects().length > 0);

export const useKeyboardNavigation = ({
  filteredHistory,
  selectedIndex,
  selectedItemId,
  setSelectedIndex,
  setSelectedItemId,
  isKeyboardMode,
  setIsKeyboardMode,
  showSettings,
  showTagManager,
  showEmojiPanel,
  chatMode,
  editingTagsId,
  editingNoteId,
  arrowKeySelection,
  plainPasteHotkey,
  searchInputRef,
  copyToClipboard,
  copyWithoutPaste,
  cycleCategory,
  setSearch,
  searchTopHitId,
  primaryPasteKeepsFormat,
  deleteItem
}: UseKeyboardNavigationOptions) => {
  const filteredHistoryRef = useRef(filteredHistory);
  const selectedIndexRef = useRef(selectedIndex);
  const selectedItemIdRef = useRef<number | null>(selectedItemId);
  const selectedItemSnapshotRef = useRef<ClipboardEntry | null>(null);
  const isKeyboardModeRef = useRef(isKeyboardMode);
  const showSettingsRef = useRef(showSettings);
  const showTagManagerRef = useRef(showTagManager);
  const showEmojiPanelRef = useRef(showEmojiPanel);
  const chatModeRef = useRef(chatMode);
  const editingTagsIdRef = useRef(editingTagsId);
  const editingNoteIdRef = useRef(editingNoteId);
  const arrowKeySelectionRef = useRef(arrowKeySelection);
  const copyToClipboardRef = useRef(copyToClipboard);
  const plainPasteHotkeyRef = useRef(plainPasteHotkey);
  const lastNavigationKeyRef = useRef<{ key: string; time: number }>({ key: "", time: 0 });
  const pasteInFlightRef = useRef(false);

  filteredHistoryRef.current = filteredHistory;
  isKeyboardModeRef.current = isKeyboardMode;
  showSettingsRef.current = showSettings;
  showTagManagerRef.current = showTagManager;
  showEmojiPanelRef.current = showEmojiPanel;
  chatModeRef.current = chatMode;
  editingTagsIdRef.current = editingTagsId;
  editingNoteIdRef.current = editingNoteId;
  arrowKeySelectionRef.current = arrowKeySelection;
  copyToClipboardRef.current = copyToClipboard;
  plainPasteHotkeyRef.current = plainPasteHotkey;
  const searchTopHitIdRef = useRef(searchTopHitId);
  searchTopHitIdRef.current = searchTopHitId;
  const primaryPasteKeepsFormatRef = useRef(primaryPasteKeepsFormat);
  primaryPasteKeepsFormatRef.current = primaryPasteKeepsFormat;

  useEffect(() => {
    selectedIndexRef.current = selectedIndex;
    selectedItemIdRef.current = selectedItemId;
    selectedItemSnapshotRef.current =
      filteredHistoryRef.current.find((entry) => entry.id === selectedItemId) ??
      filteredHistoryRef.current[selectedIndex] ??
      null;
  }, [selectedIndex, selectedItemId]);

  // macOS NSPanel is non-key on show; arrow DOM navigation works after make_key_window.
  // Native HID navigation is only needed on Windows (and legacy Mac non-key panels).
  const usesNativeNavigation = () =>
    isTauriRuntime() && arrowKeySelectionRef.current && !isMacPlatform();

  // Something on top of the list (a panel, an editor, a dialog, or a text
  // field other than the search box) owns Up/Down, Enter and Delete.
  const listIsCovered = (textFieldFocused: boolean) =>
    isListCovered({
      showSettings: showSettingsRef.current,
      showTagManager: showTagManagerRef.current,
      chatMode: chatModeRef.current,
      showEmojiPanel: showEmojiPanelRef.current,
      editingInline: editingTagsIdRef.current !== null || editingNoteIdRef.current !== null,
      dialogOpen: hasOpenModal(),
      textFieldFocused
    });

  const applySelection = (index: number, enableKeyboard = true) => {
    const history = filteredHistoryRef.current;
    const maxIndex = Math.max(0, history.length - 1);
    const nextIndex = Math.max(0, Math.min(index, maxIndex));
    const item = history[nextIndex];

    selectedIndexRef.current = nextIndex;
    selectedItemIdRef.current = item?.id ?? null;
    selectedItemSnapshotRef.current = item ?? null;
    notePointerPick(null);

    if (enableKeyboard) {
      setIsKeyboardMode(true);
    }
    setSelectedIndex(nextIndex);
    setSelectedItemId(item?.id ?? null);
  };

  const resolveSelectedItem = (history: ClipboardEntry[]) => {
    const snapshot = selectedItemSnapshotRef.current;
    if (snapshot) {
      const bySnapshotId = history.find((entry) => entry.id === snapshot.id);
      if (bySnapshotId) return bySnapshotId;
    }

    const itemId = selectedItemIdRef.current;
    if (itemId != null) {
      const byId = history.find((entry) => entry.id === itemId);
      if (byId) return byId;
    }

    const currentIndex = selectedIndexRef.current;
    if (currentIndex >= 0 && currentIndex < history.length) {
      return history[currentIndex];
    }

    const selectedElement = document.querySelector<HTMLElement>(
      ".history-item.selected[id^='clipboard-item-']"
    );
    const visualItemId = selectedElement
      ? Number(selectedElement.id.replace("clipboard-item-", ""))
      : NaN;
    if (!Number.isNaN(visualItemId)) {
      const visualItem = history.find((entry) => entry.id === visualItemId);
      if (visualItem) return visualItem;
    }

    return null;
  };

  const deleteInFlightRef = useRef(false);
  const deleteItemRef = useRef(deleteItem);
  deleteItemRef.current = deleteItem;

  // Delete the selected entry and keep the keyboard selection on the entry
  // that takes its place (the next one, or the previous one at the end).
  const deleteSelectedItem = async () => {
    if (deleteInFlightRef.current) return;
    const history = filteredHistoryRef.current;
    const item = resolveSelectedItem(history);
    if (!item) return;
    const index = history.findIndex((entry) => entry.id === item.id);
    const neighbour = history[index + 1] ?? history[index - 1] ?? null;

    deleteInFlightRef.current = true;
    try {
      if (!(await deleteItemRef.current(item))) return;
      const nextIndex = Math.max(0, Math.min(index, history.length - 2));
      selectedIndexRef.current = nextIndex;
      selectedItemIdRef.current = neighbour?.id ?? null;
      selectedItemSnapshotRef.current = neighbour;
      setSelectedIndex(nextIndex);
      setSelectedItemId(neighbour?.id ?? null);
    } finally {
      deleteInFlightRef.current = false;
    }
  };

  // Delete (any platform) or Command+Backspace (macOS, as in Finder). In the
  // search box only when it can't mean text editing: Delete with the caret at
  // the end, Command+Backspace with the box empty. Plain Backspace never
  // deletes an entry: it is how people correct the search.
  const isDeleteKey = (e: KeyboardEvent, target: HTMLElement) => {
    const isForwardDelete = e.key === "Delete" && !e.metaKey && !e.ctrlKey && !e.altKey;
    const isCommandBackspace = isMacPlatform() && e.metaKey && e.key === "Backspace";
    if (!isForwardDelete && !isCommandBackspace) return false;
    if (!(target instanceof HTMLInputElement)) return true;
    const { value, selectionStart, selectionEnd } = target;
    if (isForwardDelete) return selectionStart === value.length && selectionEnd === value.length;
    return value.length === 0;
  };

  const copyInFlightRef = useRef(false);
  const copyWithoutPasteRef = useRef(copyWithoutPaste);
  copyWithoutPasteRef.current = copyWithoutPaste;
  const cycleCategoryRef = useRef(cycleCategory);
  cycleCategoryRef.current = cycleCategory;

  // Shift+Enter: copy the selected entry and leave the window and the
  // selection as they are.
  const copySelectedItem = async (explicitItem?: ClipboardEntry) => {
    if (copyInFlightRef.current) return;
    const item = explicitItem ?? resolveSelectedItem(filteredHistoryRef.current);
    if (!item) return;
    copyInFlightRef.current = true;
    try {
      await copyWithoutPasteRef.current(item);
    } finally {
      copyInFlightRef.current = false;
    }
  };

  // Tab cycles the category tabs from the search box or from no field at all.
  // Other fields, and any open dialog or menu, keep their normal Tab focus.
  const isCategoryTab = (e: KeyboardEvent, target: HTMLElement, isEditable: boolean) => {
    if (e.key !== "Tab" || e.ctrlKey || e.altKey || e.metaKey) return false;
    if (showEmojiPanelRef.current) return false;
    if (isEditable && target !== searchInputRef.current) return false;
    if (hasOpenModal()) return false;
    return !target.closest("[role='dialog'], [role='menu'], [role='listbox']");
  };

  // The first search result while it is shown as selected (no row picked yet).
  const searchTopHitItem = (): ClipboardEntry | undefined => {
    const id = searchTopHitIdRef.current;
    const first = filteredHistoryRef.current[0];
    return id !== null && first?.id === id ? first : undefined;
  };

  const resetSelectionToTop = () => {
    const history = filteredHistoryRef.current;
    const firstId = history[0]?.id ?? null;
    selectedIndexRef.current = 0;
    selectedItemIdRef.current = firstId;
    selectedItemSnapshotRef.current = history[0] ?? null;
    isKeyboardModeRef.current = false;

    setIsKeyboardMode(false);
    setSelectedIndex(0);
    setSelectedItemId(firstId);
  };

  const pasteSelectedItem = async (isRich: boolean, explicitItem?: ClipboardEntry) => {
    if (pasteInFlightRef.current) return;

    const history = filteredHistoryRef.current;
    const item = explicitItem ?? resolveSelectedItem(history);
    if (!item) return;

    pasteInFlightRef.current = true;

    const { id, content, content_type, is_pinned, tags } = item;

    try {
      if (copyToClipboardRef.current) {
        await copyToClipboardRef.current(
          id,
          content,
          content_type,
          // The plain-paste hotkey is always plain; Enter follows the left click.
          isRich && primaryPasteKeepsFormatRef.current,
          is_pinned,
          tags || []
        );
      }
    } finally {
      resetSelectionToTop();
      window.setTimeout(() => {
        pasteInFlightRef.current = false;
      }, 500);
    }
  };

  useEffect(() => {
    if (!isTauriRuntime()) return;
    invoke("set_navigation_mode", { active: isKeyboardMode }).catch(console.error);
  }, [isKeyboardMode]);

  // The plain-paste hotkey is registered globally and never reaches keydown;
  // the backend sends it here instead while a top hit is showing.
  const topHitActive = searchTopHitId !== null;
  useEffect(() => {
    if (!isTauriRuntime()) return;
    invoke("set_search_top_hit", { active: topHitActive }).catch(console.error);
  }, [topHitActive]);

  // Windows' keyboard hook can't see the caret, so it leaves Delete to the
  // page while the search box has focus; isDeleteKey then tells editing the
  // text from deleting the entry. The box also gets these events when the
  // window itself gains or loses focus.
  const searchFocusedRef = useRef(false);
  useEffect(() => {
    if (!isTauriRuntime()) return;
    const setFocused = (focused: boolean) => {
      if (searchFocusedRef.current === focused) return;
      searchFocusedRef.current = focused;
      invoke("set_search_focused", { focused }).catch(console.error);
    };
    const isSearch = (event: FocusEvent) =>
      event.target !== null && event.target === searchInputRef.current;
    const onFocusIn = (event: FocusEvent) => setFocused(isSearch(event));
    const onFocusOut = (event: FocusEvent) => {
      if (isSearch(event)) setFocused(false);
    };

    setFocused(
      document.hasFocus() &&
        searchInputRef.current !== null &&
        document.activeElement === searchInputRef.current
    );
    document.addEventListener("focusin", onFocusIn);
    document.addEventListener("focusout", onFocusOut);
    return () => {
      document.removeEventListener("focusin", onFocusIn);
      document.removeEventListener("focusout", onFocusOut);
      setFocused(false);
    };
  }, [searchInputRef]);

  useEffect(() => {
    if (!isTauriRuntime()) return;
    const appWindow = getCurrentWindow();
    const resetKeyboardNavigation = () => {
      resetSelectionToTop();
    };

    const unlistenHide = appWindow.listen("tauri://hide", resetKeyboardNavigation);

    return () => {
      unlistenHide.then(f => f());
    };
  }, [setIsKeyboardMode, setSelectedIndex, setSelectedItemId]);

  useEffect(() => {
    const handleKeyDown = async (e: KeyboardEvent) => {
      // A real keydown already means this window is receiving input; do not gate
      // on Tauri isVisible() (NSPanel can report false while the panel is key).
      if (e.defaultPrevented) return;
      // Never steal IME / printable input from focused fields. WebKit sends the
      // Enter that confirms a composition after compositionend, with
      // isComposing already false; only keyCode 229 still marks it.
      if (e.isComposing || e.key === "Process" || e.keyCode === 229) return;

      if (
        showSettingsRef.current ||
        showTagManagerRef.current ||
        chatModeRef.current ||
        editingTagsIdRef.current !== null ||
        editingNoteIdRef.current !== null
      ) {
        return;
      }

      const target = e.target as HTMLElement;
      const tagName = target.tagName;
      // Only the search box itself: other fields share its look and class
      // (e.g. the AI follow-up answer) but keep their keys.
      const isSearchInput = target === searchInputRef.current;
      const isAnyInput = tagName === "INPUT" || tagName === "TEXTAREA";
      const isEditable = isAnyInput || target.isContentEditable === true;

      if (isCategoryTab(e, target, isEditable)) {
        e.preventDefault();
        e.stopPropagation();
        cycleCategoryRef.current(e.shiftKey ? -1 : 1);
        // The list changes under the selection: start again from the top.
        resetSelectionToTop();
        return;
      }

      if (e.key === "Escape") {
        // An open menu, dialog or popover closes on its own Escape handler;
        // this listener runs first and would hide the window as well.
        if (hasOpenPopup()) return;
        e.preventDefault();
        if (isEditable) {
          searchInputRef.current?.blur();
        } else if (usesNativeNavigation()) {
          return;
        } else {
          const isClipboardAtTop = !isKeyboardModeRef.current || selectedIndexRef.current <= 0;
          if (isClipboardAtTop) {
            resetSelectionToTop();
            if (isTauriRuntime()) {
              invoke("hide_window_cmd").catch(console.error);
            }
          } else {
            applySelection(0);
          }
        }
        return;
      }

      // The emoji panel or a dialog covers the list: its keys must not move,
      // paste or delete hidden entries. Enter presses the dialog's button.
      // Other text fields are handled below by their target.
      if (listIsCovered(false)) return;

      if (isKeyboardModeRef.current && (!isEditable || isSearchInput) && isDeleteKey(e, target)) {
        // Windows' keyboard hook sends this as a navigation action instead,
        // except while the search box has focus.
        if (usesNativeNavigation() && !searchFocusedRef.current) return;
        e.preventDefault();
        e.stopPropagation();
        // Still held down from deleting text: stop there, keep the entry.
        if (isSearchInput && e.repeat) return;
        await deleteSelectedItem();
        return;
      }

      // In inputs, only allow search ↑/↓ selection and search Enter-to-paste.
      // Printable keys / Backspace / IME must reach the field unchanged.
      if (isEditable) {
        const isSearchArrowNav =
          isSearchInput &&
          arrowKeySelectionRef.current &&
          (e.key === "ArrowDown" || e.key === "ArrowUp");
        const isSearchEnter = isSearchInput && e.key === "Enter";
        if (!isSearchArrowNav && !isSearchEnter) {
          return;
        }
      }

      if (arrowKeySelectionRef.current && (e.key === "ArrowDown" || e.key === "ArrowUp")) {
        if (usesNativeNavigation()) {
          e.preventDefault();
          e.stopPropagation();
          return;
        }

        e.preventDefault();
        e.stopPropagation();

        const now = performance.now();
        const lastNavigationKey = lastNavigationKeyRef.current;
        if (lastNavigationKey.key === e.key && now - lastNavigationKey.time < 90) {
          return;
        }
        lastNavigationKeyRef.current = { key: e.key, time: now };

        const maxIndex = Math.max(0, filteredHistoryRef.current.length - 1);
        // The first search result already shows as selected: Down goes on from it.
        const topHitShown = searchTopHitIdRef.current !== null;
        const current = isKeyboardModeRef.current ? selectedIndexRef.current : topHitShown ? 0 : -1;
        const nextIndex = e.key === "ArrowDown"
          ? Math.min(current + 1, maxIndex)
          : Math.max(current <= 0 ? 0 : current - 1, 0);

        isKeyboardModeRef.current = true;
        applySelection(nextIndex);
        return;
      }

      const matchesPlainHotkey = matchesHotkey(e, plainPasteHotkeyRef.current);

      // Enter right after a search pastes the first result, which is shown as
      // selected. This doesn't turn keyboard mode on: on Windows that would
      // hand Delete to the list while the user is still editing the search.
      const topHitId = searchTopHitIdRef.current;
      const isTopHitEnter =
        isSearchInput && e.key === "Enter" && !e.shiftKey && !e.ctrlKey && !e.altKey && !e.metaKey &&
        !matchesPlainHotkey && !isKeyboardModeRef.current && topHitId !== null;
      if (isTopHitEnter) {
        const item = filteredHistoryRef.current[0];
        if (!item || item.id !== topHitId) return;
        e.preventDefault();
        e.stopPropagation();
        if (e.repeat) return;
        await pasteSelectedItem(true, item);
        return;
      }

      const topHitItem = !isKeyboardModeRef.current && isSearchInput ? searchTopHitItem() : undefined;
      const isCopyEnter =
        e.key === "Enter" && e.shiftKey && !e.ctrlKey && !e.altKey && !e.metaKey &&
        !matchesPlainHotkey && (isKeyboardModeRef.current || topHitItem !== undefined);
      if (isCopyEnter) {
        e.preventDefault();
        e.stopPropagation();
        // In keyboard mode Windows' keyboard hook sends this as a "copy" navigation action.
        if ((isKeyboardModeRef.current && usesNativeNavigation()) || e.repeat) return;
        await copySelectedItem(topHitItem);
        return;
      }

      const shouldHandleEnter = e.key === "Enter" && isKeyboardModeRef.current;
      if (shouldHandleEnter || matchesPlainHotkey) {
        if (shouldHandleEnter && !matchesPlainHotkey && usesNativeNavigation()) {
          e.preventDefault();
          e.stopPropagation();
          return;
        }

        const isRich = !matchesPlainHotkey;
        e.preventDefault();
        e.stopPropagation();

        const history = filteredHistoryRef.current;
        const item = (!isKeyboardModeRef.current && topHitItem) || resolveSelectedItem(history);
        if (!item) return;

        await pasteSelectedItem(isRich, item);
        return;
      }
    };

    const handleInteraction = () => {
      isKeyboardModeRef.current = false;
      setIsKeyboardMode(false);
    };

    window.addEventListener("keydown", handleKeyDown, true);
    window.addEventListener("mousedown", handleInteraction);

    return () => {
      window.removeEventListener("keydown", handleKeyDown, true);
      window.removeEventListener("mousedown", handleInteraction);
    };
  }, [searchInputRef, setIsKeyboardMode, setSelectedIndex, setSelectedItemId]);

  useEffect(() => {
    if (!isTauriRuntime()) return;
    const unlisten = listen<string>("navigation-action", async (event) => {
      // Prefer document focus over Tauri isVisible — NSPanel visibility can lag.
      let windowLooksOpen = document.hasFocus() || document.visibilityState === "visible";
      if (!windowLooksOpen) {
        try {
          windowLooksOpen = await getCurrentWindow().isVisible();
        } catch (err) {
          console.warn("Failed to check window visibility:", err);
        }
      }
      if (!windowLooksOpen) return;

      // Windows: Esc while a menu is open over the list. The window may not
      // have keyboard focus, so hand the key to the menu's own Escape handler.
      if (event.payload === "close-menu") {
        if (hasOpenPopup()) {
          (document.activeElement ?? document.body).dispatchEvent(
            new KeyboardEvent("keydown", { key: "Escape", code: "Escape", bubbles: true, cancelable: true })
          );
        } else {
          // It closed in the meantime: Esc hides the window as usual.
          invoke("hide_window_cmd").catch(console.error);
        }
        return;
      }

      // Same rule as the keydown path. Normally the hook is off in these
      // cases (useNavigationSync); this covers events already on their way.
      if (listIsCovered(isOtherTextField(document.activeElement, searchInputRef.current))) {
        return;
      }

      const action = event.payload;
      const history = filteredHistoryRef.current;
      const currentIndex = selectedIndexRef.current;
      const isNavMode = isKeyboardModeRef.current;

      if ((action === "up" || action === "down") && !arrowKeySelectionRef.current) {
        return;
      }

      if (action === "up") {
        const now = performance.now();
        const lastNavigationKey = lastNavigationKeyRef.current;
        if (lastNavigationKey.key === action && now - lastNavigationKey.time < 90) {
          return;
        }
        lastNavigationKeyRef.current = { key: action, time: now };

        const nextIndex = isNavMode ? Math.max(currentIndex - 1, 0) : 0;
        isKeyboardModeRef.current = true;
        applySelection(nextIndex);
      } else if (action === "down") {
        const now = performance.now();
        const lastNavigationKey = lastNavigationKeyRef.current;
        if (lastNavigationKey.key === action && now - lastNavigationKey.time < 90) {
          return;
        }
        lastNavigationKeyRef.current = { key: action, time: now };

        const maxIndex = Math.max(0, history.length - 1);
        const firstStep = searchTopHitIdRef.current !== null ? Math.min(1, maxIndex) : 0;
        const nextIndex = isNavMode ? Math.min(currentIndex + 1, maxIndex) : firstStep;
        isKeyboardModeRef.current = true;
        applySelection(nextIndex);
      } else if (action === "enter") {
        if (!isNavMode) return;

        const now = performance.now();
        const lastNavigationKey = lastNavigationKeyRef.current;
        if (lastNavigationKey.key === action && now - lastNavigationKey.time < 350) {
          return;
        }
        lastNavigationKeyRef.current = { key: action, time: now };

        const item = resolveSelectedItem(history);
        if (!item) return;
        await pasteSelectedItem(true, item);
      } else if (action === "plain") {
        // The plain text hotkey, sent by the backend because a registered
        // hotkey never reaches this keydown handler: the picked row, or the
        // first search result while it shows as selected.
        const item = isNavMode ? resolveSelectedItem(history) : searchTopHitItem();
        if (!item) return;
        await pasteSelectedItem(false, item);
      } else if (action === "copy") {
        if (!isNavMode) return;
        const now = performance.now();
        const lastNavigationKey = lastNavigationKeyRef.current;
        if (lastNavigationKey.key === action && now - lastNavigationKey.time < 350) {
          return;
        }
        lastNavigationKeyRef.current = { key: action, time: now };
        await copySelectedItem();
      } else if (action === "delete") {
        if (!isNavMode) return;
        await deleteSelectedItem();
      } else if (action === "escape") {
        setSearch("");
        resetSelectionToTop();
      }
    });

    return () => { unlisten.then(f => f()); };
  }, [searchInputRef, setIsKeyboardMode, setSearch, setSelectedIndex, setSelectedItemId]);

  const selectItemByIndex = (index: number) => {
    // Remember the clicked paste target without leaving a persistent highlight.
    // Hover is purely visual and must not overwrite a keyboard-selected target.
    applySelection(index, false);
  };

  return {
    selectItemByIndex
  };
};
