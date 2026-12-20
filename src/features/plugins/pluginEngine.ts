import { invoke } from "@tauri-apps/api/core";
import type { ClipboardEntry } from "../../shared/types";

/**
 * Local JS plugins (v1).
 *
 * A plugin is a single `.js` file in `<data dir>/plugins/`. Enabled plugins
 * run in the frontend at startup / reload and register hooks through the
 * `TieZ` object passed to them:
 *
 *   TieZ.onPaste((text, item) => newText | undefined)
 *   TieZ.onCopy((text, item) => newText | undefined)
 *   TieZ.registerAction({ id, label, run(item, api) })
 *
 * Plugins are trusted local code the user placed there themselves — they run
 * with the page's privileges, so only enable plugins you wrote or reviewed.
 * The API intentionally exposes no file/network access of its own.
 */

export interface PluginInfo {
  fileName: string;
  name: string;
  version: string;
  description: string;
  author: string;
  sizeBytes: number;
}

export interface PluginItemMeta {
  id: number;
  contentType: string;
  sourceApp?: string;
  tags?: string[];
  isPinned?: boolean;
}

export type PluginTransform = (
  text: string,
  item: PluginItemMeta
) => string | undefined | Promise<string | undefined>;

export interface PluginActionApi {
  /** Full text of an entry (fetches it when the list copy is truncated). */
  getText: (item: ClipboardEntry) => Promise<string>;
  copyText: (text: string) => Promise<void>;
  pasteText: (text: string) => Promise<void>;
  toast: (message: string) => void;
}

export interface PluginAction {
  /** Unique across plugins: `<fileName>:<id>`. */
  key: string;
  pluginName: string;
  id: string;
  label: string;
  run: (item: ClipboardEntry, api: PluginActionApi) => void | Promise<void>;
}

export interface PluginState {
  plugins: PluginInfo[];
  enabled: string[];
  /** fileName -> load error message */
  errors: Record<string, string>;
  actions: PluginAction[];
  loaded: boolean;
}

const ENABLED_SETTING_KEY = "app.plugins_enabled";
export const TEXT_CONTENT_TYPES = new Set(["text", "code", "url", "link", "rich_text"]);

let state: PluginState = { plugins: [], enabled: [], errors: {}, actions: [], loaded: false };
let pasteHooks: Array<{ plugin: string; fn: PluginTransform }> = [];
let copyHooks: Array<{ plugin: string; fn: PluginTransform }> = [];
const listeners = new Set<() => void>();
let toastHandler: ((message: string) => void) | null = null;

const notify = () => listeners.forEach((listener) => listener());

export const subscribePlugins = (listener: () => void) => {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
};

export const getPluginState = (): PluginState => state;

export const setPluginToastHandler = (handler: (message: string) => void) => {
  toastHandler = handler;
};

export const hasPasteHooks = () => pasteHooks.length > 0;
export const hasCopyHooks = () => copyHooks.length > 0;

const parseEnabled = (raw: string | undefined): string[] => {
  if (!raw) return [];
  try {
    const parsed = JSON.parse(raw);
    return Array.isArray(parsed) ? parsed.filter((v) => typeof v === "string") : [];
  } catch {
    return [];
  }
};

const actionApi: PluginActionApi = {
  getText: async (item) => {
    if (item.id !== 0 && TEXT_CONTENT_TYPES.has(item.content_type) && item.content.length >= 1990) {
      try {
        return await invoke<string>("get_clipboard_content", { id: item.id });
      } catch {
        return item.content;
      }
    }
    return item.content;
  },
  copyText: async (text) => {
    await invoke("copy_to_clipboard", {
      content: text,
      contentType: "text",
      paste: false,
      id: 0,
      deleteAfterUse: false,
      pasteWithFormat: false,
      moveToTop: false,
    });
  },
  pasteText: async (text) => {
    await invoke("copy_to_clipboard", {
      content: text,
      contentType: "text",
      paste: true,
      id: 0,
      deleteAfterUse: false,
      pasteWithFormat: false,
      moveToTop: false,
    });
  },
  toast: (message) => toastHandler?.(String(message)),
};

/** (Re)scan the plugins folder and execute every enabled plugin. */
export const loadPlugins = async (): Promise<PluginState> => {
  pasteHooks = [];
  copyHooks = [];
  const errors: Record<string, string> = {};
  const actions: PluginAction[] = [];
  let plugins: PluginInfo[] = [];
  let enabled: string[] = [];
  try {
    await invoke("ensure_example_plugins").catch(() => 0);
    plugins = await invoke<PluginInfo[]>("list_plugins");
    const settings = await invoke<Record<string, string>>("get_settings");
    enabled = parseEnabled(settings[ENABLED_SETTING_KEY]);
  } catch (err) {
    state = { plugins, enabled, errors: { "": String(err) }, actions, loaded: true };
    notify();
    return state;
  }

  for (const plugin of plugins) {
    if (!enabled.includes(plugin.fileName)) continue;
    try {
      const source = await invoke<string>("read_plugin", { fileName: plugin.fileName });
      const api = {
        onPaste: (fn: PluginTransform) => {
          if (typeof fn === "function") pasteHooks.push({ plugin: plugin.name, fn });
        },
        onCopy: (fn: PluginTransform) => {
          if (typeof fn === "function") copyHooks.push({ plugin: plugin.name, fn });
        },
        registerAction: (action: { id: string; label: string; run: PluginAction["run"] }) => {
          if (!action || typeof action.run !== "function" || !action.label) return;
          actions.push({
            key: `${plugin.fileName}:${action.id || action.label}`,
            pluginName: plugin.name,
            id: String(action.id || action.label),
            label: String(action.label),
            run: action.run,
          });
        },
        toast: actionApi.toast,
      };
      // Trusted local code (see header). Function scope keeps plugin globals
      // out of the app's module scope; it is not a security sandbox.
      const run = new Function("TieZ", `"use strict";\n${source}`);
      run(api);
    } catch (err) {
      errors[plugin.fileName] = err instanceof Error ? err.message : String(err);
    }
  }

  state = { plugins, enabled, errors, actions, loaded: true };
  notify();
  return state;
};

export const setPluginEnabled = async (fileName: string, enable: boolean) => {
  const enabled = enable
    ? [...new Set([...state.enabled, fileName])]
    : state.enabled.filter((name) => name !== fileName);
  await invoke("save_setting", { key: ENABLED_SETTING_KEY, value: JSON.stringify(enabled) });
  state = { ...state, enabled };
  notify();
  await loadPlugins();
};

const runHooks = async (
  hooks: Array<{ plugin: string; fn: PluginTransform }>,
  text: string,
  item: PluginItemMeta
): Promise<string> => {
  let current = text;
  for (const hook of hooks) {
    try {
      const next = await hook.fn(current, item);
      if (typeof next === "string") current = next;
    } catch (err) {
      // A broken plugin must never break paste/copy.
      console.error(`[plugin:${hook.plugin}] transform failed`, err);
    }
  }
  return current;
};

/** Apply onPaste hooks; returns the (possibly unchanged) text. */
export const applyPastePlugins = (text: string, item: PluginItemMeta) =>
  runHooks(pasteHooks, text, item);

/** Apply onCopy hooks; returns the (possibly unchanged) text. */
export const applyCopyPlugins = (text: string, item: PluginItemMeta) =>
  runHooks(copyHooks, text, item);

export const runPluginAction = async (action: PluginAction, item: ClipboardEntry) => {
  try {
    await action.run(item, actionApi);
  } catch (err) {
    console.error(`[plugin:${action.pluginName}] action ${action.id} failed`, err);
    toastHandler?.(`${action.label}: ${err instanceof Error ? err.message : String(err)}`);
  }
};
