//! Outbound network policy.
//!
//! The app is local-first: the only network calls are explicit user actions
//! against a short allowlist (map sources, marketplace, key list; tracker.gg
//! MMR lookups only in the personal edition). Every request goes
//! through [`http_client`] + [`ensure_allowed`] so the policy lives in one
//! place and can be audited at a glance.

use std::time::Duration;

use url::Url;

use crate::base::error::{AppError, AppResult};

/// What a host is allowed to be used for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    /// Community map listings and downloads.
    Maps,
    /// tracker.gg MMR lookups — personal edition only.
    #[cfg(feature = "personal")]
    Ratings,
    /// Opening a link in the user's browser.
    Browse,
    /// Marketplace listings and downloads (decal and ball packs).
    Market,
    /// Community AES key list (`upk::keys::COMMUNITY_URLS`).
    Keys,
}

/// Lethamyr hosts his files on Google Drive: `/maps/{id}/download` redirects
/// to `drive.google.com`, which serves them from `drive.usercontent.google.com`.
const MAP_HOSTS: &[&str] = &[
    "bakkesplugins.com",
    "lethamyr.com",
    "rocketleaguemaps.us",
    "drive.google.com",
    "drive.usercontent.google.com",
];
/// AlphaConsole's library (pages + `s3.` file bucket) and RL-Designer's
/// GitHub repo (raw files; `market::rl_designer` also pins the path).
const MARKET_HOSTS: &[&str] = &["alphaconsole.io", "raw.githubusercontent.com"];
/// GitHub raw files (the key list URL itself is a constant).
const KEY_HOSTS: &[&str] = &["raw.githubusercontent.com"];
#[cfg(feature = "personal")]
const RATING_HOSTS: &[&str] = &[
    "api.tracker.gg",
    "tracker.gg",
    "rocketleague.tracker.network",
];
#[cfg(not(feature = "personal"))]
const BROWSE_HOSTS: &[&str] = &[
    "rocketleague.com",
    "bakkesplugins.com",
    "lethamyr.com",
    "ballchasing.com",
    "github.com",
    "alphaconsole.io",
];
/// Personal edition: tracker.gg profiles can be opened too.
#[cfg(feature = "personal")]
const BROWSE_HOSTS: &[&str] = &[
    "rocketleague.com",
    "bakkesplugins.com",
    "lethamyr.com",
    "tracker.gg",
    "rocketleague.tracker.network",
    "ballchasing.com",
    "github.com",
    "alphaconsole.io",
];

fn hosts_for(purpose: Purpose) -> &'static [&'static str] {
    match purpose {
        Purpose::Maps => MAP_HOSTS,
        #[cfg(feature = "personal")]
        Purpose::Ratings => RATING_HOSTS,
        Purpose::Browse => BROWSE_HOSTS,
        Purpose::Market => MARKET_HOSTS,
        Purpose::Keys => KEY_HOSTS,
    }
}

/// Identifies the app to the few services it talks to.
pub const USER_AGENT: &str = concat!("ALXS-RL-Mod/", env!("CARGO_PKG_VERSION"));

/// Validates `raw` for `purpose`: HTTPS only, no credentials, host (or a
/// sub-domain of it) in the allowlist, no IP literals.
pub fn ensure_allowed(raw: &str, purpose: Purpose) -> AppResult<Url> {
    let url = Url::parse(raw).map_err(|e| AppError::InvalidInput(format!("url {raw}: {e}")))?;
    if url.scheme() != "https" {
        return Err(AppError::NotAllowed(format!("non-HTTPS url: {raw}")));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(AppError::NotAllowed("credentials in url".into()));
    }
    let host = match url.host() {
        Some(url::Host::Domain(d)) => d.to_ascii_lowercase(),
        _ => return Err(AppError::NotAllowed(format!("host not allowed: {raw}"))),
    };
    let ok = hosts_for(purpose)
        .iter()
        .any(|allowed| host == *allowed || host.ends_with(&format!(".{allowed}")));
    if !ok {
        return Err(AppError::NotAllowed(format!(
            "host not allowed for {purpose:?}: {host}"
        )));
    }
    Ok(url)
}

/// Redirects are followed only to hosts allowed for the same purpose.
fn redirect_policy(purpose: Purpose) -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(move |attempt| {
        if attempt.previous().len() > 5 {
            return attempt.error("too many redirects");
        }
        match ensure_allowed(attempt.url().as_str(), purpose) {
            Ok(_) => attempt.follow(),
            Err(_) => attempt.stop(),
        }
    })
}

/// Shared HTTP client: rustls, timeouts, no redirects to other hosts
/// (redirects are re-validated against the same purpose).
pub fn http_client(purpose: Purpose) -> AppResult<reqwest::Client> {
    reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(120))
        .redirect(redirect_policy(purpose))
        .build()
        .map_err(AppError::from)
}

/// Client for large file downloads: same policy as [`http_client`], but a
/// stall timeout instead of a total one (a 300 MB map can take minutes).
pub fn download_client(purpose: Purpose) -> AppResult<reqwest::Client> {
    reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .connect_timeout(Duration::from_secs(10))
        .read_timeout(Duration::from_secs(60))
        .redirect(redirect_policy(purpose))
        .build()
        .map_err(AppError::from)
}

/// The `Location` a URL redirects to, without following it: validated
/// against `purpose`, `None` when the answer is not a redirect. For download
/// links that need rewriting before use (Google Drive confirmation).
pub async fn redirect_target(url: Url, purpose: Purpose) -> AppResult<Option<Url>> {
    let client = reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::none())
        .build()?;
    let resp = client.get(url.clone()).send().await?;
    if !resp.status().is_redirection() {
        return Ok(None);
    }
    let location = resp
        .headers()
        .get(reqwest::header::LOCATION)
        .and_then(|v| v.to_str().ok())
        .ok_or_else(|| AppError::Network("redirect without a location".into()))?;
    let target = url
        .join(location)
        .map_err(|e| AppError::Network(format!("bad redirect {location}: {e}")))?;
    ensure_allowed(target.as_str(), purpose).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_allowlisted_https() {
        assert!(ensure_allowed("https://bakkesplugins.com/maps", Purpose::Maps).is_ok());
        assert!(ensure_allowed("https://cdn.bakkesplugins.com/x.zip", Purpose::Maps).is_ok());
        assert!(ensure_allowed("https://drive.google.com/uc?id=x", Purpose::Maps).is_ok());
        assert!(ensure_allowed(
            "https://drive.usercontent.google.com/download?id=x",
            Purpose::Maps
        )
        .is_ok());
    }

    #[test]
    fn rejects_everything_else() {
        assert!(ensure_allowed("http://bakkesplugins.com", Purpose::Maps).is_err());
        assert!(ensure_allowed("https://evil-bakkesplugins.com", Purpose::Maps).is_err());
        assert!(ensure_allowed("https://127.0.0.1/", Purpose::Maps).is_err());
        assert!(ensure_allowed("https://u:p@bakkesplugins.com", Purpose::Maps).is_err());
        assert!(ensure_allowed("https://api.tracker.gg/x", Purpose::Maps).is_err());
        // Drive only, not the rest of Google.
        assert!(ensure_allowed("https://google.com/", Purpose::Maps).is_err());
        assert!(ensure_allowed("https://docs.google.com/x", Purpose::Maps).is_err());
        assert!(ensure_allowed("https://drive.google.com/x", Purpose::Market).is_err());
        #[cfg(not(feature = "personal"))]
        assert!(ensure_allowed("https://tracker.gg/x", Purpose::Browse).is_err());
        assert!(
            ensure_allowed("https://s3.alphaconsole.io/uploads/x.zip", Purpose::Market).is_ok()
        );
        assert!(ensure_allowed("https://s3.alphaconsole.io/uploads/x.zip", Purpose::Maps).is_err());
    }
}
