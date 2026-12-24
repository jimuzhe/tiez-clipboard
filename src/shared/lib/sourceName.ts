// Text from the TieZ phone app is recorded as source `mobile`, or
// `mobile:<name>` when the phone was given a name (see the backend's
// domain/phone_source.rs). The name arrives from another device, so it is
// cleaned again before it is shown.

const PHONE_SOURCE = "mobile";
const PHONE_SOURCE_PREFIX = "mobile:";
export const MAX_PHONE_NAME_CHARS = 32;

// Control characters become spaces; bidi controls and zero-width characters,
// which could make a name render as something else, are dropped.
const CONTROL_CHARS = /[\u0000-\u001F\u007F-\u009F]/g;
const INVISIBLE_CHARS = /[\u00AD\u061C\u180E\u200B-\u200F\u202A-\u202E\u2060-\u2069\uFEFF]/g;

/** True for entries the TieZ phone app sent, named or not. */
export const isPhoneSource = (sourceApp?: string | null): boolean => {
  const key = sourceApp?.trim().toLowerCase() ?? "";
  return key === PHONE_SOURCE || key.startsWith(PHONE_SOURCE_PREFIX);
};

/** The cleaned phone name from a `mobile:<name>` source, or null. */
export const phoneNameOf = (sourceApp?: string | null): string | null => {
  if (!isPhoneSource(sourceApp)) return null;
  const raw = sourceApp!.trim().slice(PHONE_SOURCE_PREFIX.length);
  const collapsed = raw.replace(CONTROL_CHARS, " ").replace(INVISIBLE_CHARS, "").replace(/\s+/g, " ").trim();
  const name = Array.from(collapsed).slice(0, MAX_PHONE_NAME_CHARS).join("").trim();
  return name || null;
};

/**
 * The source as shown in the list: the phone's name, the localized "Phone"
 * for an unnamed phone, otherwise the recorded app name unchanged.
 */
export const sourceDisplayName = (sourceApp: string | null | undefined, phoneLabel: string): string => {
  if (!isPhoneSource(sourceApp)) return sourceApp ?? "";
  return phoneNameOf(sourceApp) ?? phoneLabel;
};
