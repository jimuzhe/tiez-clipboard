import { invoke } from "@tauri-apps/api/core";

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
