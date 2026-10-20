import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { installBrowserAcceleratorBlocker } from "./blockBrowserAccelerators";

type Listener = (event: KeyboardEvent) => void;

let listener: Listener | null = null;
let uninstall: () => void = () => {};

const press = (key: string, modifiers: Partial<KeyboardEvent> = {}) => {
  const event = {
    key,
    ctrlKey: false,
    metaKey: false,
    altKey: false,
    shiftKey: false,
    ...modifiers,
    preventDefault: vi.fn(),
    stopPropagation: vi.fn(),
  };
  listener?.(event as unknown as KeyboardEvent);
  return event;
};

beforeEach(() => {
  vi.stubGlobal("window", {
    addEventListener: (_type: string, fn: Listener) => { listener = fn; },
    removeEventListener: () => { listener = null; },
  });
  uninstall = installBrowserAcceleratorBlocker({ allowDevReload: false });
});

afterEach(() => {
  uninstall();
  vi.unstubAllGlobals();
});

test("Ctrl/Cmd+S stops the browser save but still reaches the window's own listeners", () => {
  for (const modifier of [{ ctrlKey: true }, { metaKey: true }]) {
    const event = press("s", modifier);
    expect(event.preventDefault).toHaveBeenCalled();
    expect(event.stopPropagation).not.toHaveBeenCalled();
  }
});

test("print, view-source and reload stay blocked for everyone", () => {
  for (const key of ["p", "u", "r"]) {
    const event = press(key, { ctrlKey: true });
    expect(event.preventDefault).toHaveBeenCalled();
    expect(event.stopPropagation).toHaveBeenCalled();
  }
});

test("editing shortcuts are left alone", () => {
  const event = press("c", { metaKey: true });
  expect(event.preventDefault).not.toHaveBeenCalled();
  expect(event.stopPropagation).not.toHaveBeenCalled();
});
