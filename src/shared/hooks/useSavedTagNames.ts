import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { isTauriRuntime } from "../lib/tauriRuntime";

const NO_TAGS: string[] = [];

/**
 * Names of all saved tags. The loaded list alone misses tags that no entry
 * has yet, or that sit only on entries further down (#247, #296).
 *
 * Read once at startup, so the tag list is complete when it opens and doesn't
 * grow under the pointer; then again each time it opens, and on changes while
 * it is open.
 */
export const useSavedTagNames = (inUse: boolean) => {
  const [names, setNames] = useState<string[]>(NO_TAGS);

  useEffect(() => {
    if (!isTauriRuntime()) return;
    let disposed = false;
    const fetchNames = () => {
      invoke<Record<string, number>>("get_all_tags_info")
        .then((tags) => {
          if (!disposed) setNames(Object.keys(tags ?? {}));
        })
        .catch(console.error);
    };

    fetchNames();
    if (!inUse) {
      return () => {
        disposed = true;
      };
    }
    const unlisteners = ["clipboard-changed", "clipboard-updated", "clipboard-removed"].map((name) =>
      listen(name, fetchNames)
    );
    return () => {
      disposed = true;
      unlisteners.forEach((unlisten) => unlisten.then((off) => off()).catch(() => {}));
    };
  }, [inUse]);

  return names;
};
