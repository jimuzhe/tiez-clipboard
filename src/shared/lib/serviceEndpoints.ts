/** The official website, for links people open in their browser. */
export const WEBSITE_URL = "https://tiezapp.com/";

/**
 * The TieZ server's addresses in the order to try them. Both reach the same
 * server. Also listed in `src-tauri/src/build_config.rs`.
 */
export const SERVICE_ORIGINS = ["https://api.tiezapp.com", "https://tiez.name666.top"];

const TIMEOUTS_MS = [5_000, 7_000];

/**
 * An address on the TieZ server becomes one per origin. A build pointed at
 * another server, such as a test one, only asks that server.
 */
export function serviceUrls(url: string): string[] {
  const { origin, pathname, search } = new URL(url);
  return SERVICE_ORIGINS.includes(origin)
    ? SERVICE_ORIGINS.map((service) => service + pathname + search)
    : [url];
}

/** The first usable JSON answer; anything else moves on to the next address. */
export async function fetchFirstJson<T>(urls: string[], fetchImpl: typeof fetch = fetch): Promise<T> {
  let lastError: unknown;
  for (const [index, url] of urls.entries()) {
    try {
      const response = await fetchImpl(url, {
        // Covers reading the answer too, so a stalled body also times out.
        signal: AbortSignal.timeout(TIMEOUTS_MS[index] ?? 7_000),
      });
      if (!response.ok) throw new Error(`Server answered ${response.status}`);
      return (await response.json()) as T;
    } catch (error) {
      lastError = error;
    }
  }
  throw lastError;
}
