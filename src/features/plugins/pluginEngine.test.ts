import { beforeEach, describe, expect, it, vi } from "vitest";

const invokeMock = vi.fn();
vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: unknown[]) => invokeMock(...args),
}));

import {
  applyCopyPlugins,
  applyPastePlugins,
  getPluginState,
  loadPlugins,
} from "./pluginEngine";

const meta = { id: 1, contentType: "text" };

const setupPlugins = (sources: Record<string, string>, enabled: string[]) => {
  invokeMock.mockImplementation(async (cmd: string, args?: { fileName?: string }) => {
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
    if (cmd === "get_settings") {
      return { "app.plugins_enabled": JSON.stringify(enabled) };
    }
    if (cmd === "read_plugin") return sources[args?.fileName ?? ""];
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
});
