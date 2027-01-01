//! Whether a newer version exists — asked, never applied (#139).
//!
//! The window asks GitHub for the latest release and compares it with what is
//! running; nothing is downloaded and nothing is installed. This module says
//! what the window may do: which version runs, whether asking makes sense here,
//! and whether someone left the check on.
//!
//! # In the Store's package
//!
//! The Store updates what it installed, on its own schedule and without a word.
//! The window asks there too (#541), says a version is out once the release
//! holds the package the Store signed, and opens the Store's page: a release
//! page would put a second, unpackaged copy beside this one.

use std::collections::BTreeMap;

use serde::Serialize;
use tauri::AppHandle;
use tauri_plugin_notification::NotificationExt;
use tauri_plugin_opener::OpenerExt;

use crate::{i18n, CmdResult, Failure};

/// Where the releases live. A page this application opens is one of these.
///
/// From `repository` in `Cargo.toml`, so moving the repository — another
/// account, another organisation — is one line there and not a hunt through
/// the sources. GitHub redirects a repository that moved, but a redirect is
/// not something to build on: it stops the day someone takes the old name.
const RELEASES: &str = concat!(env!("CARGO_PKG_REPOSITORY"), "/releases/");

/// Candeo's page in the Microsoft Store application.
const STORE_PAGE: &str = "ms-windows-store://pdp/?ProductId=9MXFM8QT1X7P";

/// The repository, as the window's request needs it.
const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");

/// What Settings needs to show the version and its check.
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCheck {
    /// The version running, as the bundle declares it.
    pub version: String,
    /// False when this build has nowhere to ask.
    pub available: bool,
    /// True in an MSIX package, which the Store updates.
    pub store: bool,
    /// Whether the check runs, at launch then once a day. Read from
    /// `settings.json`, and meaningless when `available` is false.
    pub enabled: bool,
    /// What the window asks for the latest release: GitHub's API, for the
    /// repository this build came from.
    pub latest: String,
}

/// GitHub's address for the latest release of a repository.
///
/// `https://github.com/owner/name` becomes
/// `https://api.github.com/repos/owner/name/releases/latest`. Anything that is
/// not a GitHub repository address gives `None`, and the window then has
/// nothing to ask — which is what a fork published elsewhere should get, rather
/// than this repository's releases.
fn latest_release(repository: &str) -> Option<String> {
    let path = repository
        .trim_end_matches('/')
        .strip_prefix("https://github.com/")?;
    let (owner, name) = path.split_once('/')?;
    if owner.is_empty() || name.is_empty() || name.contains('/') {
        return None;
    }
    Some(format!(
        "https://api.github.com/repos/{owner}/{name}/releases/latest"
    ))
}

/// Opens a release's page in the browser.
///
/// The address comes back from GitHub through the window, so it is checked here
/// rather than trusted: this opens a page of this repository's releases, and
/// nothing else. A window that has been made to say something else — an
/// answer tampered with on the way — cannot turn this into "open anything".
#[tauri::command]
pub fn open_release(app: AppHandle, url: String) -> CmdResult<()> {
    if !is_release_page(&url) {
        return Err(Failure::unexpected(format!(
            "not a release page of this repository: {url}"
        )));
    }
    app.opener()
        .open_url(&url, None::<&str>)
        .map_err(|e| Failure::unexpected(format!("cannot open {url}: {e}")))
}

/// Opens Candeo's page in the Microsoft Store, where its package updates.
#[tauri::command]
pub fn open_store_page(app: AppHandle) -> CmdResult<()> {
    app.opener()
        .open_url(STORE_PAGE, None::<&str>)
        .map_err(|e| Failure::unexpected(format!("cannot open the Microsoft Store: {e}")))
}

/// Says that a version is published, in a system notification (#541): Candeo
/// runs for weeks with its window closed. The window asks for it once per
/// version, and a notification denied changes nothing else.
#[tauri::command]
pub fn notify_update(app: AppHandle, version: String) -> CmdResult<()> {
    let language = crate::language::current(&app);
    app.notification()
        .builder()
        .title(i18n::t(
            language,
            "update.title",
            &BTreeMap::from([("version", version)]),
        ))
        .body(i18n::text(language, "update.body"))
        .show()
        .map_err(|e| Failure::unexpected(format!("notification not shown: {e}")))
}

/// Whether an address is a page of this repository's releases.
fn is_release_page(url: &str) -> bool {
    url.starts_with(RELEASES) && !url.contains(['"', '\'', ' ', '\\'])
}

#[tauri::command]
pub fn get_update_check(app: AppHandle) -> CmdResult<UpdateCheck> {
    let enabled = crate::storage::store(&app)?
        .read_settings()?
        .preferences
        .check_for_updates;
    let latest = latest_release(REPOSITORY);
    Ok(UpdateCheck {
        version: app.package_info().version.to_string(),
        // Nothing to ask, nothing to offer: a build whose repository is not on
        // GitHub has no releases to compare against.
        available: latest.is_some(),
        store: crate::msix::packaged(),
        enabled,
        latest: latest.unwrap_or_default(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The address is checked, not trusted: it comes back from GitHub, through
    /// the window, and this command is the one thing that opens a browser.
    ///
    /// Every case is built from the repository this crate declares, so moving it
    /// — as it moved to an organisation — leaves nothing here to update.
    #[test]
    fn only_a_release_page_of_this_repository_opens() {
        assert!(is_release_page(&format!("{RELEASES}tag/v0.5.0")));
        for elsewhere in [
            "https://github.com/someone/else/releases/tag/v1".to_string(),
            // The same repository, without the encryption that makes it that one.
            format!("{}tag/v1", RELEASES.replacen("https://", "http://", 1)),
            format!("{REPOSITORY}/issues/139"),
            "file:///C:/Windows/System32/cmd.exe".to_string(),
            String::new(),
            // Nothing that could carry a second argument along.
            format!("{RELEASES}tag/v1 --flag"),
        ] {
            assert!(!is_release_page(&elsewhere), "{elsewhere}");
        }
    }

    /// Both addresses come from `repository` in `Cargo.toml`: a repository that
    /// moves is one line there, and the allowed pages move with it.
    #[test]
    fn the_addresses_follow_the_repository() {
        assert_eq!(
            latest_release("https://github.com/someone/candeo").as_deref(),
            Some("https://api.github.com/repos/someone/candeo/releases/latest")
        );
        // A trailing slash, as a manifest may carry it.
        assert_eq!(
            latest_release("https://github.com/an-org/candeo/").as_deref(),
            Some("https://api.github.com/repos/an-org/candeo/releases/latest")
        );
        // Not GitHub, or not a repository: nothing to ask.
        for elsewhere in [
            "https://gitlab.com/someone/candeo",
            "https://github.com/someone",
            "https://github.com/someone/candeo/tree/main",
            "",
        ] {
            assert_eq!(latest_release(elsewhere), None, "{elsewhere}");
        }
    }

    /// What this build was compiled with: the allowed pages and the address
    /// asked belong to the same repository, whichever it is.
    #[test]
    fn this_build_asks_about_its_own_repository() {
        let latest = latest_release(REPOSITORY).expect("a GitHub repository");
        let path = RELEASES
            .strip_prefix("https://github.com/")
            .and_then(|rest| rest.strip_suffix("/releases/"))
            .expect("the releases of a GitHub repository");
        assert!(latest.contains(&format!("/repos/{path}/")), "{latest}");
    }
}
