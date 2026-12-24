import { useEffect } from "react";
import { invoke } from "@tauri-apps/api/core";
import { isTauriRuntime } from "../lib/tauriRuntime";
import { isWindowsPlatform } from "../lib/platform";

/** Keep below REPORT_VALID_MS in src-tauri/src/app/hooks/wheel.rs. */
const REPORT_EVERY_MS = 500;

/**
 * Tells the Windows mouse hook that wheel steps reach this page. TieZ opens
 * without focus, and some apps in front keep the wheel to themselves; without
 * these reports the hook hands the steps over itself.
 */
export const useWheelReport = () => {
  useEffect(() => {
    if (!isTauriRuntime() || !isWindowsPlatform()) return;
    let reportedAt = -Infinity;
    const onWheel = () => {
      const now = performance.now();
      if (now - reportedAt < REPORT_EVERY_MS) return;
      reportedAt = now;
      invoke("wheel_reached_page").catch(console.error);
    };
    window.addEventListener("wheel", onWheel, { capture: true, passive: true });
    return () => window.removeEventListener("wheel", onWheel, { capture: true });
  }, []);
};
