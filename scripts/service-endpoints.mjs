/**
 * The TieZ server's addresses in the order to try them. Both reach the same
 * server. Also listed in src-tauri/src/build_config.rs.
 */
const SERVICE_ORIGINS = ["https://api.tiezapp.com", "https://tiez.name666.top"];

/**
 * An address on the TieZ server becomes one per origin. A build pointed at
 * another server, such as a test one, only asks that server.
 */
export function serviceUrls(url) {
  const current = SERVICE_ORIGINS.find((origin) => url === origin || url.startsWith(`${origin}/`));
  return current ? SERVICE_ORIGINS.map((origin) => origin + url.slice(current.length)) : [url];
}
