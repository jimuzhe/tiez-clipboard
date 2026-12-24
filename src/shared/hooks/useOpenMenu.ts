import { useEffect } from "react";
import { invoke } from "@tauri-apps/api/core";
import { isTauriRuntime } from "../lib/tauriRuntime";

let openMenus = 0;

const tellBackend = () => {
  if (!isTauriRuntime()) return;
  invoke("set_menu_open", { open: openMenus > 0 }).catch(console.error);
};

/**
 * Tells the backend that a small menu is open over the clipboard list.
 *
 * On Windows the window usually has no keyboard focus, so Esc only arrives
 * through the keyboard hook, which hides the window. While a menu is open the
 * hook asks the page to close it instead (the "close-menu" navigation action).
 * Every menu or popover shown over the list needs this, next to its own
 * Escape handler.
 */
export const useOpenMenu = (open: boolean) => {
  useEffect(() => {
    if (!open) return;
    openMenus += 1;
    tellBackend();
    return () => {
      openMenus -= 1;
      tellBackend();
    };
  }, [open]);
};
