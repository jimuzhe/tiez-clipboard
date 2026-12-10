/**
 * Parses URL clipboard items locally (zero network requests) so the list and
 * detail pane can show clean domain badges, readable decoded paths, and
 * structured query parameters without leaking private/intranet URLs.
 */

export interface LinkQueryParam {
  key: string;
  value: string;
}

export interface ParsedLink {
  raw: string;
  href: string;
  protocol: string;
  isHttp: boolean;
  isSecure: boolean;
  isMailto: boolean;
  host: string;
  pathname: string;
  hash: string;
  params: LinkQueryParam[];
  totalParams: number;
  moreParamsCount: number;
}

const MAX_VISIBLE_PARAMS = 12;

const safeDecode = (value: string): string => {
  try {
    return decodeURIComponent(value);
  } catch {
    return value;
  }
};

export const parseLinkPreview = (content: string): ParsedLink | null => {
  const raw = content.trim();
  if (!raw || /[\r\n]/.test(raw)) return null;

  const candidate = /^www\./i.test(raw) ? `https://${raw}` : raw;
  let parsed: URL;
  try {
    parsed = new URL(candidate);
  } catch {
    return null;
  }

  const scheme = parsed.protocol.replace(/:$/, "").toUpperCase();
  if (!scheme) return null;

  const isHttp = scheme === "HTTP" || scheme === "HTTPS";
  const isSecure = scheme === "HTTPS";
  const isMailto = scheme === "MAILTO";

  let host = "";
  let pathname = "";
  if (isMailto) {
    host = safeDecode(parsed.pathname);
    pathname = "";
  } else if (parsed.host) {
    host = parsed.host;
    const decodedPath = safeDecode(parsed.pathname);
    pathname = decodedPath === "/" ? "" : decodedPath;
  } else {
    host = safeDecode(parsed.pathname);
    pathname = "";
  }

  const hash = parsed.hash ? safeDecode(parsed.hash) : "";
  const allParams: LinkQueryParam[] = [];
  parsed.searchParams.forEach((value, key) => {
    allParams.push({ key, value });
  });

  const params = allParams.slice(0, MAX_VISIBLE_PARAMS);
  const totalParams = allParams.length;
  const moreParamsCount = Math.max(0, totalParams - params.length);

  return {
    raw,
    href: parsed.href,
    protocol: scheme,
    isHttp,
    isSecure,
    isMailto,
    host,
    pathname,
    hash,
    params,
    totalParams,
    moreParamsCount,
  };
};
