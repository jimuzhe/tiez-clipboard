// Display only: what is copied or pasted is always the original text.
//
// `decodeURI` turns `%E5%89%AA` back into `剪` but leaves the escapes that stand
// for URL syntax (`%3F`, `%26`, `%2F`, …) alone, so the shown link still means
// the same thing. Text that would decode to control or bidi characters stays
// encoded: those would break the line or reorder what the user sees.
const HIDDEN_CHARS = /[\u0000-\u001f\u007f\u200e\u200f\u202a-\u202e\u2066-\u2069]/;

export const readableUrl = (raw: string): string => {
  if (!raw.includes("%")) return raw;
  let decoded: string;
  try {
    decoded = decodeURI(raw);
  } catch {
    return raw;
  }
  return HIDDEN_CHARS.test(decoded) ? raw : decoded;
};
