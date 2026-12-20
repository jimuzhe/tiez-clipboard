import { beforeEach, describe, expect, it, vi } from "vitest";

const invokeMock = vi.fn();
vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: unknown[]) => invokeMock(...args),
}));
const listenMock = vi.fn(async () => () => {});
const emitMock = vi.fn(async () => {});
vi.mock("@tauri-apps/api/event", () => ({
  listen: (...args: unknown[]) => listenMock(...args),
  emit: (...args: unknown[]) => emitMock(...args),
}));

import {
  applyCopyPlugins,
  applyPastePlugins,
  getPluginSettingValue,
  getPluginState,
  loadPlugins,
  notifyPluginSelect,
  renderPluginPanel,
  setPluginSettingValue,
} from "./pluginEngine";

const meta = { id: 1, contentType: "text" };

const setupPlugins = (sources: Record<string, string>, enabled: string[]) => {
  const settingsStore: Record<string, string> = {
    "app.plugins_enabled": JSON.stringify(enabled),
  };
  invokeMock.mockImplementation(async (cmd: string, args?: any) => {
    if (cmd === "ensure_example_plugins") return 0;
    if (cmd === "list_plugins") {
      return Object.keys(sources).map((fileName) => ({
        fileName,
        name: fileName.replace(".js", ""),
        version: "1.0.0",
        description: "",
        author: "",
        sizeBytes: sources[fileName].length,
      }));
    }
    if (cmd === "get_settings") return { ...settingsStore };
    if (cmd === "save_setting") {
      settingsStore[args.key] = args.value;
      return undefined;
    }
    if (cmd === "get_clipboard_history") return [{ id: 7, content_type: "text", content: "x" }];
    if (cmd === "search_clipboard_history") return [{ id: 8, content_type: "text", content: "y" }];
    if (cmd === "read_plugin") return sources[args?.fileName ?? ""];
    if (cmd === "toggle_clipboard_favorite") return undefined;
    throw new Error(`unexpected command ${cmd}`);
  });
};

describe("pluginEngine", () => {
  beforeEach(() => {
    invokeMock.mockReset();
  });

  it("chains onPaste transforms and skips undefined", async () => {
    setupPlugins(
      {
        "a.js": "TieZ.onPaste((t) => t.trim());",
        "b.js": "TieZ.onPaste(() => undefined); TieZ.onPaste((t) => t + '!');",
        "off.js": "TieZ.onPaste(() => 'nope');",
      },
      ["a.js", "b.js"]
    );
    await loadPlugins();
    expect(await applyPastePlugins("  hi  ", meta)).toBe("hi!");
  });

  it("isolates plugin errors from paste and copy", async () => {
    setupPlugins(
      {
        "bad.js": "TieZ.onPaste(() => { throw new Error('boom'); }); TieZ.onCopy(() => { throw new Error('boom'); });",
        "ok.js": "TieZ.onPaste((t) => t.toUpperCase());",
      },
      ["bad.js", "ok.js"]
    );
    await loadPlugins();
    expect(await applyPastePlugins("hi", meta)).toBe("HI");
    expect(await applyCopyPlugins("hi", meta)).toBe("hi");
  });

  it("records load errors and registers actions", async () => {
    setupPlugins(
      {
        "broken.js": "this is not js (",
        "act.js": "TieZ.registerAction({ id: 'up', label: 'Upper', run: () => {} });",
      },
      ["broken.js", "act.js"]
    );
    const state = await loadPlugins();
    expect(state.errors["broken.js"]).toBeTruthy();
    expect(state.actions).toHaveLength(1);
    expect(state.actions[0].key).toBe("act.js:up");
    expect(getPluginState().loaded).toBe(true);
  });

  it("supports async transforms", async () => {
    setupPlugins(
      { "async.js": "TieZ.onPaste(async (t) => t.replace('a', 'b'));" },
      ["async.js"]
    );
    await loadPlugins();
    expect(await applyPastePlugins("aaa", meta)).toBe("baa");
  });
  it("registers panels, select hooks, settings and storage", async () => {
    setupPlugins(
      {
        "panel.js": `
          TieZ.addSetting({ key: "show_lines", label: "Show lines", type: "toggle", default: true });
          TieZ.registerPanel({ id: "wc", title: "Word count", render: async (el, item) => {
            const n = ((await TieZ.storage.get("count")) || 0) + 1;
            await TieZ.storage.set("count", n);
            el.textContent = item.content + ":" + n + ":" + (await TieZ.getSetting("show_lines"));
          }});
          TieZ.onSelect((item) => { globalThis.__selected = item && item.id; });
        `,
      },
      ["panel.js"]
    );
    const state = await loadPlugins();
    expect(state.panels).toHaveLength(1);
    expect(state.settingDefs).toHaveLength(1);
    const el = { innerHTML: "", textContent: "" } as any;
    const item = { id: 1, content_type: "text", content: "hello" } as any;
    await renderPluginPanel(state.panels[0], el, item);
    expect(el.textContent).toBe("hello:1:true");
    await renderPluginPanel(state.panels[0], el, item);
    expect(el.textContent).toBe("hello:2:true");
    await setPluginSettingValue(state.settingDefs[0], false);
    expect(await getPluginSettingValue(state.settingDefs[0])).toBe(false);
    notifyPluginSelect(item);
    expect((globalThis as any).__selected).toBe(1);
  });

  it("exposes invoke/listen/getItems/searchItems to plugins", async () => {
    setupPlugins(
      {
        "full.js": `
          TieZ.registerAction({ id: "go", label: "Go", run: async (item, api) => {
            const items = await TieZ.getItems(5);
            const found = await api.searchItems("y");
            await TieZ.invoke("toggle_clipboard_favorite", { id: items[0].id, isFavorite: true });
            await TieZ.listen("clipboard-changed", () => {});
            globalThis.__full = [items[0].id, found[0].id];
          }});
        `,
      },
      ["full.js"]
    );
    const state = await loadPlugins();
    const { runPluginAction } = await import("./pluginEngine");
    await runPluginAction(state.actions[0], { id: 1, content_type: "text", content: "x" } as any);
    expect((globalThis as any).__full).toEqual([7, 8]);
    expect(invokeMock).toHaveBeenCalledWith("toggle_clipboard_favorite", { id: 7, isFavorite: true });
    expect(listenMock).toHaveBeenCalled();
  });
});
