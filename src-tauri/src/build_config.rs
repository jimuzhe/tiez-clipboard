fn non_empty_runtime_env(key: &str) -> Option<String> {
    std::env::var(key).ok().and_then(|value| {
        let trimmed = value.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    })
}

/// The TieZ server's addresses in the order to try them. Both reach the same
/// server. Also listed in `src/shared/lib/serviceEndpoints.ts`,
/// `scripts/service-endpoints.mjs` and `tauri.conf.json`.
pub const SERVICE_ORIGINS: [&str; 2] = ["https://api.tiezapp.com", "https://tiez.name666.top"];

/// An address on the TieZ server becomes one per origin. A build pointed at
/// another server, such as a test one, only asks that server.
fn service_urls(url: &str) -> Vec<String> {
    let path = SERVICE_ORIGINS.iter().find_map(|origin| {
        url.strip_prefix(origin)
            .filter(|rest| rest.is_empty() || rest.starts_with('/'))
    });
    match path {
        Some(path) => SERVICE_ORIGINS.iter().map(|origin| format!("{origin}{path}")).collect(),
        None => vec![url.to_string()],
    }
}

pub fn announcement_ping_urls() -> Vec<String> {
    let configured = non_empty_runtime_env("TIEZ_ANNOUNCEMENT_PING_URL")
        .or_else(|| option_env!("TIEZ_ANNOUNCEMENT_PING_URL").map(|value| value.trim().to_string()))
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| format!("{}/api/v1/ping", SERVICE_ORIGINS[0]));
    service_urls(&configured)
}

pub fn theme_store_base_url() -> String {
    non_empty_runtime_env("TIEZ_THEME_STORE_BASE_URL")
        .or_else(|| option_env!("TIEZ_THEME_STORE_BASE_URL").map(|value| value.to_string()))
        .unwrap_or_else(|| "https://tiez.name666.top".to_string())
        .trim_end_matches('/')
        .to_string()
}

pub fn default_theme_id() -> &'static str {
    #[cfg(target_os = "macos")]
    {
        "macos"
    }
    #[cfg(not(target_os = "macos"))]
    {
        "mica"
    }
}

#[cfg(test)]
mod tests {
    use super::{service_urls, SERVICE_ORIGINS};

    #[test]
    fn either_service_address_asks_both_newest_first() {
        let both = vec![
            "https://api.tiezapp.com/api/v1/ping".to_string(),
            "https://tiez.name666.top/api/v1/ping".to_string(),
        ];
        assert_eq!(service_urls("https://api.tiezapp.com/api/v1/ping"), both);
        assert_eq!(service_urls("https://tiez.name666.top/api/v1/ping"), both);
    }

    #[test]
    fn another_server_is_the_only_one_asked() {
        for url in ["http://127.0.0.1:3000/api/v1/ping", "https://api.tiezapp.com.example.org/ping"] {
            assert_eq!(service_urls(url), vec![url.to_string()]);
        }
    }

    #[test]
    fn the_updater_asks_the_same_addresses() {
        let config: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let endpoints: Vec<&str> = config["plugins"]["updater"]["endpoints"]
            .as_array()
            .unwrap()
            .iter()
            .map(|endpoint| endpoint.as_str().unwrap())
            .collect();
        assert_eq!(endpoints, service_urls(endpoints[0]));
        assert!(endpoints[0].starts_with(SERVICE_ORIGINS[0]));
    }
}
