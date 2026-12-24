/**
 * Parses standalone CSS color clips (HEX, RGB/RGBA, HSL/HSLA) into normalized
 * channel values and ready-to-copy representations for list and detail previews.
 */

export type ColorFormat = "HEX" | "HEXA" | "RGB" | "RGBA" | "HSL" | "HSLA";

export interface ParsedColor {
  raw: string;
  format: ColorFormat;
  r: number;
  g: number;
  b: number;
  a: number;
  hasAlpha: boolean;
  h: number;
  s: number;
  l: number;
  cssColor: string;
  hex: string;
  hexOpaque: string;
  rgbDisplay: string;
  rgbCopy: string;
  hslDisplay: string;
  hslCopy: string;
  alphaPercent: string | null;
  heroTextTone: "light" | "dark";
  contrastWhite: number;
  contrastBlack: number;
  secondarySummary: string;
}

const clamp = (value: number, min: number, max: number) =>
  Math.min(max, Math.max(min, value));

const formatAlpha = (a: number): string => {
  const rounded = Math.round(a * 100) / 100;
  return Number.isInteger(rounded) ? String(rounded) : rounded.toFixed(2).replace(/0+$/, "");
};

const parseAlphaToken = (token?: string): number | null => {
  if (token === undefined) return 1;
  const trimmed = token.trim();
  if (!trimmed) return null;
  if (trimmed.endsWith("%")) {
    const pct = Number(trimmed.slice(0, -1));
    if (!Number.isFinite(pct) || pct < 0 || pct > 100) return null;
    return pct / 100;
  }
  const num = Number(trimmed);
  if (!Number.isFinite(num) || num < 0 || num > 1) return null;
  return num;
};

const parseRgbChannel = (token: string): number | null => {
  const trimmed = token.trim();
  if (!trimmed) return null;
  if (trimmed.endsWith("%")) {
    const pct = Number(trimmed.slice(0, -1));
    if (!Number.isFinite(pct) || pct < 0 || pct > 100) return null;
    return Math.round((pct / 100) * 255);
  }
  const num = Number(trimmed);
  if (!Number.isFinite(num) || num < 0 || num > 255) return null;
  return Math.round(num);
};

const parseHueToken = (token: string): number | null => {
  const match = token.trim().match(/^(-?(?:\d+\.?\d*|\.\d+))(deg|rad|grad|turn)?$/i);
  if (!match) return null;
  const rawNum = Number(match[1]);
  if (!Number.isFinite(rawNum)) return null;
  const unit = (match[2] || "deg").toLowerCase();
  let degrees = rawNum;
  if (unit === "rad") degrees = (rawNum * 180) / Math.PI;
  else if (unit === "grad") degrees = rawNum * 0.9;
  else if (unit === "turn") degrees = rawNum * 360;
  return ((degrees % 360) + 360) % 360;
};

const parsePercentChannel = (token: string): number | null => {
  const trimmed = token.trim();
  if (!trimmed.endsWith("%")) return null;
  const num = Number(trimmed.slice(0, -1));
  if (!Number.isFinite(num) || num < 0 || num > 100) return null;
  return num;
};

const hslToRgb = (h: number, sPct: number, lPct: number): [number, number, number] => {
  const s = clamp(sPct, 0, 100) / 100;
  const l = clamp(lPct, 0, 100) / 100;
  const c = (1 - Math.abs(2 * l - 1)) * s;
  const x = c * (1 - Math.abs(((h / 60) % 2) - 1));
  const m = l - c / 2;

  let r = 0;
  let g = 0;
  let b = 0;
  if (h < 60) { r = c; g = x; }
  else if (h < 120) { r = x; g = c; }
  else if (h < 180) { g = c; b = x; }
  else if (h < 240) { g = x; b = c; }
  else if (h < 300) { r = x; b = c; }
  else { r = c; b = x; }

  return [
    Math.round((r + m) * 255),
    Math.round((g + m) * 255),
    Math.round((b + m) * 255),
  ];
};

const rgbToHsl = (r: number, g: number, b: number): [number, number, number] => {
  const rn = r / 255;
  const gn = g / 255;
  const bn = b / 255;
  const max = Math.max(rn, gn, bn);
  const min = Math.min(rn, gn, bn);
  const l = (max + min) / 2;
  const delta = max - min;

  if (delta === 0) return [0, 0, Math.round(l * 100)];

  const s = delta / (1 - Math.abs(2 * l - 1));
  let h = 0;
  if (max === rn) h = 60 * (((gn - bn) / delta) % 6);
  else if (max === gn) h = 60 * ((bn - rn) / delta + 2);
  else h = 60 * ((rn - gn) / delta + 4);

  return [
    Math.round(((h % 360) + 360) % 360) % 360,
    Math.round(s * 100),
    Math.round(l * 100),
  ];
};

const relativeLuminance = (r: number, g: number, b: number): number => {
  const toLinear = (c: number) => {
    const v = c / 255;
    return v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4;
  };
  return 0.2126 * toLinear(r) + 0.7152 * toLinear(g) + 0.0722 * toLinear(b);
};

const wcagContrast = (lumA: number, lumB: number): number => {
  const light = Math.max(lumA, lumB);
  const dark = Math.min(lumA, lumB);
  return (light + 0.05) / (dark + 0.05);
};

const toHexByte = (n: number) => clamp(Math.round(n), 0, 255).toString(16).padStart(2, "0").toUpperCase();

const splitCssFunctionArgs = (
  inner: string
): { channels: [string, string, string]; alpha?: string } | null => {
  const trimmed = inner.trim();
  if (!trimmed) return null;

  if (trimmed.includes(",")) {
    if (trimmed.includes("/")) return null;
    const parts = trimmed.split(",").map((p) => p.trim()).filter(Boolean);
    if (parts.length !== 3 && parts.length !== 4) return null;
    return {
      channels: [parts[0], parts[1], parts[2]],
      alpha: parts[3],
    };
  }

  const slashParts = trimmed.split("/");
  if (slashParts.length > 2) return null;
  const channels = slashParts[0].trim().split(/\s+/).filter(Boolean);
  if (channels.length !== 3) return null;
  const alpha = slashParts[1]?.trim();
  if (slashParts.length === 2 && !alpha) return null;
  return {
    channels: [channels[0], channels[1], channels[2]],
    alpha,
  };
};

const buildParsedColor = (
  raw: string,
  format: ColorFormat,
  r: number,
  g: number,
  b: number,
  a: number
): ParsedColor => {
  const cr = clamp(Math.round(r), 0, 255);
  const cg = clamp(Math.round(g), 0, 255);
  const cb = clamp(Math.round(b), 0, 255);
  const ca = clamp(a, 0, 1);
  const hasAlpha = ca < 0.9995;
  const [h, s, l] = rgbToHsl(cr, cg, cb);

  const hexOpaque = `#${toHexByte(cr)}${toHexByte(cg)}${toHexByte(cb)}`;
  const hex = hasAlpha ? `${hexOpaque}${toHexByte(ca * 255)}` : hexOpaque;
  const alphaStr = formatAlpha(ca);
  const alphaPercent = hasAlpha ? `${Math.round(ca * 100)}%` : null;

  const cssColor = hasAlpha
    ? `rgba(${cr}, ${cg}, ${cb}, ${alphaStr})`
    : `rgb(${cr}, ${cg}, ${cb})`;

  const rgbCopy = cssColor;
  const rgbDisplay = hasAlpha
    ? `${cr}, ${cg}, ${cb} / ${alphaPercent}`
    : `${cr}, ${cg}, ${cb}`;

  const hslCopy = hasAlpha
    ? `hsla(${h}, ${s}%, ${l}%, ${alphaStr})`
    : `hsl(${h}, ${s}%, ${l}%)`;
  const hslDisplay = hasAlpha
    ? `${h}°, ${s}%, ${l}% / ${alphaPercent}`
    : `${h}°, ${s}%, ${l}%`;

  // Composite over light checkerboard midpoint (~236) when translucent so hero
  // text stays readable even for very low-alpha dark colors.
  const effR = cr * ca + 236 * (1 - ca);
  const effG = cg * ca + 236 * (1 - ca);
  const effB = cb * ca + 236 * (1 - ca);
  const effLum = relativeLuminance(effR, effG, effB);
  const contrastWhite = Math.round(wcagContrast(effLum, 1) * 10) / 10;
  const contrastBlack = Math.round(wcagContrast(effLum, 0) * 10) / 10;
  // Prefer white text on saturated brand/medium colors (e.g. #4F7DFF, #007AFF, #EF4444)
  // where WCAG 2.x slightly favors black even though white reads far more cleanly.
  const heroTextTone: "light" | "dark" = effLum > 0.34 ? "dark" : "light";

  const isHexInput = format === "HEX" || format === "HEXA";
  const isRgbInput = format === "RGB" || format === "RGBA";
  const secondarySummary = isHexInput
    ? `${rgbCopy} · ${hslDisplay}`
    : isRgbInput
      ? `${hex} · ${hslDisplay}`
      : `${hex} · ${rgbCopy}`;

  return {
    raw,
    format,
    r: cr,
    g: cg,
    b: cb,
    a: ca,
    hasAlpha,
    h,
    s,
    l,
    cssColor,
    hex,
    hexOpaque,
    rgbDisplay,
    rgbCopy,
    hslDisplay,
    hslCopy,
    alphaPercent,
    heroTextTone,
    contrastWhite,
    contrastBlack,
    secondarySummary,
  };
};

export const parseColorString = (input: string): ParsedColor | null => {
  const raw = input.trim();
  if (!raw || raw.includes("\n") || raw.length > 64) return null;

  const hexMatch = raw.match(/^#([0-9a-f]{3}|[0-9a-f]{4}|[0-9a-f]{6}|[0-9a-f]{8})$/i);
  if (hexMatch) {
    const digits = hexMatch[1];
    const expanded = digits.length <= 4
      ? [...digits].map((ch) => ch + ch).join("")
      : digits;
    const r = parseInt(expanded.slice(0, 2), 16);
    const g = parseInt(expanded.slice(2, 4), 16);
    const b = parseInt(expanded.slice(4, 6), 16);
    const hasAlphaDigits = expanded.length === 8;
    const a = hasAlphaDigits ? parseInt(expanded.slice(6, 8), 16) / 255 : 1;
    return buildParsedColor(raw, hasAlphaDigits ? "HEXA" : "HEX", r, g, b, a);
  }

  const rgbMatch = raw.match(/^(rgba?)\(\s*([^)]+)\s*\)$/i);
  if (rgbMatch) {
    const args = splitCssFunctionArgs(rgbMatch[2]);
    if (!args) return null;
    const r = parseRgbChannel(args.channels[0]);
    const g = parseRgbChannel(args.channels[1]);
    const b = parseRgbChannel(args.channels[2]);
    const a = parseAlphaToken(args.alpha);
    if (r === null || g === null || b === null || a === null) return null;
    const isRgba = rgbMatch[1].toLowerCase() === "rgba" || args.alpha !== undefined;
    return buildParsedColor(raw, isRgba ? "RGBA" : "RGB", r, g, b, a);
  }

  const hslMatch = raw.match(/^(hsla?)\(\s*([^)]+)\s*\)$/i);
  if (hslMatch) {
    const args = splitCssFunctionArgs(hslMatch[2]);
    if (!args) return null;
    const h = parseHueToken(args.channels[0]);
    const s = parsePercentChannel(args.channels[1]);
    const l = parsePercentChannel(args.channels[2]);
    const a = parseAlphaToken(args.alpha);
    if (h === null || s === null || l === null || a === null) return null;
    const [r, g, b] = hslToRgb(h, s, l);
    const isHsla = hslMatch[1].toLowerCase() === "hsla" || args.alpha !== undefined;
    return buildParsedColor(raw, isHsla ? "HSLA" : "HSL", r, g, b, a);
  }

  return null;
};

export const parseStandaloneColor = (contentType: string, content: string): ParsedColor | null => {
  if (contentType !== "text" && contentType !== "code") return null;
  return parseColorString(content);
};
