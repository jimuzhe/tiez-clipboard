import { invoke } from "@tauri-apps/api/core";
import { isMacPlatform } from "./platform";
import { isPhoneSource } from "./sourceName";
import fileTransferSourceIcon from "../../assets/source-icons/file-transfer.svg";
import keyboardSourceIcon from "../../assets/source-icons/keyboard.svg";
import manualSourceIcon from "../../assets/source-icons/manual.svg";
import mobileSourceIcon from "../../assets/source-icons/mobile.svg";
import mqttSourceIcon from "../../assets/source-icons/mqtt.svg";

// Entries written by TieZ itself (no source executable) get a bundled icon.
// Keys are the backend's source_app values, lowercased.
const builtinSourceIcons: Record<string, string> = {
  mqtt: mqttSourceIcon,
  "file transfer": fileTransferSourceIcon,
  manual: manualSourceIcon,
  // Written by the TieZ phone app and its keyboard.
  mobile: mobileSourceIcon,
  keyboard: keyboardSourceIcon,
};

// A named phone (`mobile:<name>`) keeps the phone icon, whatever it is called.
export const getBuiltinSourceIcon = (sourceApp?: string | null): string | null =>
  isPhoneSource(sourceApp) ? mobileSourceIcon : builtinSourceIcons[sourceApp?.trim().toLowerCase() ?? ""] ?? null;

const MAX_SOURCE_APP_ICON_CACHE = 256;
const sourceAppIconCache = new Map<string, string | null>();
const sourceAppIconRequests = new Map<string, Promise<string | null>>();

const setBoundedSourceAppIcon = (key: string, value: string | null) => {
  if (sourceAppIconCache.has(key)) {
    sourceAppIconCache.delete(key);
  } else if (sourceAppIconCache.size >= MAX_SOURCE_APP_ICON_CACHE) {
    const oldest = sourceAppIconCache.keys().next().value;
    if (oldest !== undefined) sourceAppIconCache.delete(oldest);
  }
  sourceAppIconCache.set(key, value);
};

const normalizeSourceAppPath = (sourceAppPath?: string | null) => {
  const value = sourceAppPath?.trim();
  if (!value) return "";
  return value;
};

export const peekSourceAppIcon = (sourceAppPath?: string | null) => {
  const cacheKey = normalizeSourceAppPath(sourceAppPath);
  if (!cacheKey) return undefined;
  return sourceAppIconCache.get(cacheKey);
};

export const getSourceAppIcon = async (sourceAppPath?: string | null): Promise<string | null> => {
  const rawPath = sourceAppPath?.trim();
  const cacheKey = normalizeSourceAppPath(rawPath);
  if (!rawPath || !cacheKey) return null;

  const cached = sourceAppIconCache.get(cacheKey);
  if (cached !== undefined) {
    setBoundedSourceAppIcon(cacheKey, cached);
    return cached;
  }

  const pending = sourceAppIconRequests.get(cacheKey);
  if (pending) {
    return pending;
  }

  const request = invoke<string | null>("get_executable_icon", { executablePath: rawPath })
    .then((icon) => {
      const normalizedIcon = typeof icon === "string" && icon.trim() ? icon : null;
      setBoundedSourceAppIcon(cacheKey, normalizedIcon);
      return normalizedIcon;
    })
    .catch((error) => {
      console.error("Failed to load source app icon:", error);
      return null;
    })
    .finally(() => {
      sourceAppIconRequests.delete(cacheKey);
    });

  sourceAppIconRequests.set(cacheKey, request);
  return request;
};

// ---- Entries that carry only an app name (synced from another device) ----

type InstalledApp = { name?: string; path?: string };

// Placeholder names the backend writes when it couldn't tell the app.
const unresolvableSourceNames = new Set(["unknown", "macos app", "sync"]);
const sourceNameIconCache = new Map<string, string | null>();
const sourceNameIconRequests = new Map<string, Promise<string | null>>();
let installedAppsRequest: Promise<InstalledApp[]> | null = null;

const normalizeSourceName = (sourceApp?: string | null) => sourceApp?.trim().toLowerCase() ?? "";

const pathBaseName = (path: string) => path.split(/[\\/]/).pop() ?? "";

/** Matches a macOS display name ("Google Chrome") or a Windows exe name ("chrome.exe"). */
export const findInstalledAppPath = (apps: InstalledApp[], sourceApp: string): string | null => {
  const key = normalizeSourceName(sourceApp);
  if (!key) return null;
  const match = apps.find(
    (app) =>
      !!app.path &&
      (normalizeSourceName(app.name) === key || pathBaseName(app.path).toLowerCase() === key)
  );
  return match?.path ?? null;
};

const resolveSourceAppPathByName = async (sourceApp: string): Promise<string | null> => {
  const recorded = await invoke<string | null>("find_source_app_path", { sourceApp }).catch(() => null);
  if (recorded) return recorded;
  // The Windows scan runs PowerShell and returns AppIDs, so only macOS falls back to it.
  if (!isMacPlatform()) return null;
  installedAppsRequest ??= invoke<InstalledApp[]>("scan_installed_apps").catch(() => []);
  return findInstalledAppPath(await installedAppsRequest, sourceApp);
};

/**
 * Cached icon for an entry, without loading: a string, null when known to have
 * none, undefined when not looked up yet.
 */
export const peekSourceIcon = (sourceApp?: string | null, sourceAppPath?: string | null) => {
  if (sourceAppPath?.trim()) return peekSourceAppIcon(sourceAppPath);
  const builtin = getBuiltinSourceIcon(sourceApp);
  if (builtin) return builtin;
  const key = normalizeSourceName(sourceApp);
  if (!key || unresolvableSourceNames.has(key)) return null;
  return sourceNameIconCache.get(key);
};

/** Icon for an entry: its own app path, a bundled TieZ icon, or the local app with the same name. */
export const getSourceIcon = async (
  sourceApp?: string | null,
  sourceAppPath?: string | null
): Promise<string | null> => {
  if (sourceAppPath?.trim()) return getSourceAppIcon(sourceAppPath);
  const builtin = getBuiltinSourceIcon(sourceApp);
  if (builtin) return builtin;
  const key = normalizeSourceName(sourceApp);
  if (!key || unresolvableSourceNames.has(key)) return null;

  const cached = sourceNameIconCache.get(key);
  if (cached !== undefined) return cached;
  const pending = sourceNameIconRequests.get(key);
  if (pending) return pending;

  const request = resolveSourceAppPathByName(sourceApp!.trim())
    .then((path) => (path ? getSourceAppIcon(path) : null))
    .then((icon) => {
      sourceNameIconCache.set(key, icon);
      return icon;
    })
    .finally(() => {
      sourceNameIconRequests.delete(key);
    });
  sourceNameIconRequests.set(key, request);
  return request;
};
