import { describe, expect, it } from "vitest";
import { findInstalledAppPath, getBuiltinSourceIcon, peekSourceIcon } from "./sourceAppIcon";

describe("getBuiltinSourceIcon", () => {
  it("returns an icon for sources TieZ writes itself", () => {
    for (const source of ["mqtt", "File Transfer", "Manual", "mobile", "keyboard", " MQTT "]) {
      expect(getBuiltinSourceIcon(source)).toBeTruthy();
    }
  });

  it("gives a named phone the phone icon, even one named after an app", () => {
    const phone = getBuiltinSourceIcon("mobile");
    for (const source of ["mobile:工作机", "Mobile:iPhone 15 Pro", "mobile:Google Chrome"]) {
      expect(getBuiltinSourceIcon(source)).toBe(phone);
      expect(peekSourceIcon(source, null)).toBe(phone);
    }
  });

  it("returns null for real apps and empty values", () => {
    for (const source of ["Safari", "sync", "", null, undefined]) {
      expect(getBuiltinSourceIcon(source)).toBeNull();
    }
  });
});

describe("findInstalledAppPath", () => {
  const apps = [
    { name: "Google Chrome", path: "/Applications/Google Chrome.app" },
    { name: "Chrome", path: "C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe" },
    { name: "No Path" },
  ];

  it("matches a macOS display name or a Windows exe name, ignoring case", () => {
    expect(findInstalledAppPath(apps, "google chrome")).toBe("/Applications/Google Chrome.app");
    expect(findInstalledAppPath(apps, "CHROME.EXE")).toBe(
      "C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe"
    );
  });

  it("does not guess on partial names or apps without a path", () => {
    expect(findInstalledAppPath(apps, "Google")).toBeNull();
    expect(findInstalledAppPath(apps, "No Path")).toBeNull();
    expect(findInstalledAppPath(apps, " ")).toBeNull();
  });
});

describe("peekSourceIcon", () => {
  it("uses the bundled icon only when the entry has no app path", () => {
    expect(peekSourceIcon("mqtt", null)).toBe(getBuiltinSourceIcon("mqtt"));
    expect(peekSourceIcon("mqtt", "/Applications/Some.app")).toBeUndefined();
  });

  it("never looks up placeholder names", () => {
    expect(peekSourceIcon("Unknown", null)).toBeNull();
    expect(peekSourceIcon("macOS App", "")).toBeNull();
  });

  it("reports a real app name as not looked up yet", () => {
    expect(peekSourceIcon("Google Chrome", null)).toBeUndefined();
  });
});
