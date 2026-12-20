import { invoke } from "@tauri-apps/api/core";
import { listen, emit } from "@tauri-apps/api/event";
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
 *   TieZ.registerPanel({ id, title, render(container, item, api) })
 *   TieZ.onSelect((item, api) => {})
 *   TieZ.storage.get/set/remove(key[, value])   (per-plugin, persisted)
 *   TieZ.addSetting({ key, label, type: 'toggle'|'text', default })
 *   TieZ.getSetting(key)
 *   TieZ.getItems(limit, offset, contentType?) / TieZ.searchItems(term, limit)
 *   TieZ.invoke(cmd, args) / TieZ.listen(event, fn) / TieZ.emit(event, payload)
 *
 * Plugins are trusted local code the user placed there themselves and run
 * with the SAME privileges as the app itself: full backend command access,
 * window/document/fetch/localStorage globals, network. Only enable plugins
 * you wrote or reviewed. See PLUGINS.md for the full command list.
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

export interface PluginStorage {
  get: (key: string) => Promise<unknown>;
  set: (key: string, value: unknown) => Promise<void>;
  remove: (key: string) => Promise<void>;
}

export interface PluginPanel {
  key: string;
  pluginName: string;
  id: string;
  title: string;
  render: (container: HTMLElement, item: ClipboardEntry | null, api: PluginActionApi) => void | Promise<void>;
}

export interface PluginSettingDef {
  pluginFile: string;
  pluginName: string;
  key: string;
  label: string;
  type: "toggle" | "text";
  defaultValue: boolean | string;
}

export interface PluginActionApi {
  /** Full text of an entry (fetches it when the list copy is truncated). */
  getText: (item: ClipboardEntry) => Promise<string>;
  copyText: (text: string) => Promise<void>;
  pasteText: (text: string) => Promise<void>;
  toast: (message: string) => void;
  getItems: (limit?: number, offset?: number, contentType?: string) => Promise<ClipboardEntry[]>;
  searchItems: (term: string, limit?: number) => Promise<ClipboardEntry[]>;
  invoke: typeof invoke;
  listen: typeof listen;
  emit: typeof emit;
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
  panels: PluginPanel[];
  settingDefs: PluginSettingDef[];
  loaded: boolean;
}

const ENABLED_SETTING_KEY = "app.plugins_enabled";
export const TEXT_CONTENT_TYPES = new Set(["text", "code", "url", "link", "rich_text"]);

let state: PluginState = { plugins: [], enabled: [], errors: {}, actions: [], panels: [], settingDefs: [], loaded: false };
let pasteHooks: Array<{ plugin: string; fn: PluginTransform }> = [];
let copyHooks: Array<{ plugin: string; fn: PluginTransform }> = [];
let selectHooks: Array<{ plugin: string; fn: (item: ClipboardEntry | null, api: PluginActionApi) => void | Promise<void> }> = [];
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
  getItems: (limit = 50, offset = 0, contentType?: string) =>
    invoke<ClipboardEntry[]>("get_clipboard_history", {
      limit, offset, contentType: contentType || undefined, sortMode: undefined,
    }),
  searchItems: (term, limit = 50) =>
    invoke<ClipboardEntry[]>("search_clipboard_history", {
      searchTerm: term, limit, tagOnly: false, noteOnly: false,
    }),
  invoke,
  listen,
  emit,
};

export const getPluginActionApi = () => actionApi;

/** Per-plugin persisted storage, isolated by file name, in app settings. */
const makeStorage = (fileName: string): PluginStorage => {
  const settingKey = `app.plugin_data.${fileName}`;
  const readAll = async (): Promise<Record<string, unknown>> => {
    try {
      const settings = await invoke<Record<string, string>>("get_settings");
      const parsed = JSON.parse(settings[settingKey] || "{}");
      return parsed && typeof parsed === "object" ? parsed : {};
    } catch {
      return {};
    }
  };
  const writeAll = async (data: Record<string, unknown>) => {
    await invoke("save_setting", { key: settingKey, value: JSON.stringify(data) });
  };
  return {
    get: async (key) => (await readAll())[key],
    set: async (key, value) => {
      const data = await readAll();
      data[key] = value;
      await writeAll(data);
    },
    remove: async (key) => {
      const data = await readAll();
      delete data[key];
      await writeAll(data);
    },
  };
};

/** Read/write a plugin setting value (used by the settings UI). */
export const getPluginSettingValue = async (def: PluginSettingDef) => {
  const value = await makeStorage(def.pluginFile).get(`setting:${def.key}`);
  return value === undefined ? def.defaultValue : value;
};
export const setPluginSettingValue = async (def: PluginSettingDef, value: boolean | string) => {
  await makeStorage(def.pluginFile).set(`setting:${def.key}`, value);
};

/** (Re)scan the plugins folder and execute every enabled plugin. */
export const loadPlugins = async (): Promise<PluginState> => {
  pasteHooks = [];
  copyHooks = [];
  selectHooks = [];
  const errors: Record<string, string> = {};
  const actions: PluginAction[] = [];
  const panels: PluginPanel[] = [];
  const settingDefs: PluginSettingDef[] = [];
  let plugins: PluginInfo[] = [];
  let enabled: string[] = [];
  try {
    await invoke("ensure_example_plugins").catch(() => 0);
    plugins = await invoke<PluginInfo[]>("list_plugins");
    const settings = await invoke<Record<string, string>>("get_settings");
    enabled = parseEnabled(settings[ENABLED_SETTING_KEY]);
  } catch (err) {
    state = { plugins, enabled, errors: { "": String(err) }, actions, panels, settingDefs, loaded: true };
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
        registerPanel: (panel: { id: string; title: string; render: PluginPanel["render"] }) => {
          if (!panel || typeof panel.render !== "function" || !panel.title) return;
          panels.push({
            key: `${plugin.fileName}:${panel.id || panel.title}`,
            pluginName: plugin.name,
            id: String(panel.id || panel.title),
            title: String(panel.title),
            render: panel.render,
          });
        },
        onSelect: (fn: (item: ClipboardEntry | null, api: PluginActionApi) => void | Promise<void>) => {
          if (typeof fn === "function") selectHooks.push({ plugin: plugin.name, fn });
        },
        storage: makeStorage(plugin.fileName),
        addSetting: (def: { key: string; label: string; type?: string; default?: boolean | string }) => {
          if (!def || !def.key || !def.label) return;
          const type = def.type === "text" ? "text" : "toggle";
          settingDefs.push({
            pluginFile: plugin.fileName,
            pluginName: plugin.name,
            key: String(def.key),
            label: String(def.label),
            type,
            defaultValue: def.default ?? (type === "toggle" ? false : ""),
          });
        },
        getSetting: async (key: string) => {
          const def = settingDefs.find(
            (d) => d.pluginFile === plugin.fileName && d.key === key
          );
          const value = await makeStorage(plugin.fileName).get(`setting:${key}`);
          return value === undefined ? def?.defaultValue : value;
        },
        getItems: actionApi.getItems,
        searchItems: actionApi.searchItems,
        invoke,
        listen,
        emit,
      };
      // Trusted local code (see header). Function scope keeps plugin globals
      // out of the app's module scope; it is not a security sandbox.
      const run = new Function("TieZ", `"use strict";\n${source}`);
      run(api);
    } catch (err) {
      errors[plugin.fileName] = err instanceof Error ? err.message : String(err);
    }
  }

  state = { plugins, enabled, errors, actions, panels, settingDefs, loaded: true };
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

/** Fire onSelect hooks; errors are isolated per plugin. */
export const notifyPluginSelect = (item: ClipboardEntry | null) => {
  for (const hook of selectHooks) {
    try {
      void Promise.resolve(hook.fn(item, actionApi)).catch((err) =>
        console.error(`[plugin:${hook.plugin}] onSelect failed`, err)
      );
    } catch (err) {
      console.error(`[plugin:${hook.plugin}] onSelect failed`, err);
    }
  }
};

export const hasSelectHooks = () => selectHooks.length > 0;

/** Render a plugin panel into a container; errors show in place. */
export const renderPluginPanel = async (
  panel: PluginPanel,
  container: HTMLElement,
  item: ClipboardEntry | null
) => {
  container.innerHTML = "";
  try {
    await panel.render(container, item, actionApi);
  } catch (err) {
    console.error(`[plugin:${panel.pluginName}] panel ${panel.id} failed`, err);
    container.textContent = `${panel.title}: ${err instanceof Error ? err.message : String(err)}`;
  }
};
