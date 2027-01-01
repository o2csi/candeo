//! Whether a newer version exists — asked and told, never applied (#139, #541).
//!
//! Candeo asks GitHub for the latest releases when it starts, then once a day,
//! while *Check for new versions* is on. A newer one is told once, in a system
//! notification, and stays offered in the window. Nothing is downloaded and
//! nothing is installed.
//!
//! Here and not in the window: launched at login, Candeo runs for weeks without
//! building one, and that is who never learns of a new version.
//!
//! # In the Store's package
//!
//! The Store updates what it installed, on its own schedule and without a word.
//! A release precedes the Store by hours or days: there, one counts once it
//! holds the package the Store signed, which joins it when the Store serves it
//! (`docs/releasing.md`). The Store's page is where to update from: a release
//! page would put a second, unpackaged copy beside this one.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_opener::OpenerExt;

use crate::{i18n, CmdResult, Failure};

/// The repository the releases are read from and opened in.
///
/// From `repository` in `Cargo.toml`, so moving the repository — another
/// account, another organisation — is one line there and not a hunt through
/// the sources. GitHub redirects a repository that moved, but a redirect is
/// not something to build on: it stops the day someone takes the old name.
const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");

/// Candeo's page in the Microsoft Store application.
const STORE_PAGE: &str = "ms-windows-store://pdp/?ProductId=9MXFM8QT1X7P";

/// Told to the window when anything [`get_update_check`] answers changed.
const CHANGED: &str = "candeo://update-changed";

/// From an answer to the next question, and from a failure to the next try.
const AFTER_ANSWER: Duration = Duration::from_secs(24 * 60 * 60);
const AFTER_FAILURE: Duration = Duration::from_secs(60 * 60);

/// How often the thread looks whether it is time. Short rather than a day's
/// sleep: a computer asleep stops that clock.
const TICK: Duration = Duration::from_secs(10 * 60);

/// A release whose tag is three numbers: `v0.28.0`.
type Version = (u32, u32, u32);

/// How the last question ended.
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Outcome {
    UpToDate,
    Newer,
    Failed,
}

/// What the window needs to show the version, its check and a newer one.
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCheck {
    /// The version running, as the bundle declares it.
    pub version: String,
    /// False when this build has nowhere to ask.
    pub available: bool,
    /// True in an MSIX package, which the Store updates.
    pub store: bool,
    /// Whether Candeo asks by itself. Read from `settings.json`.
    pub enabled: bool,
    pub asking: bool,
    /// The newer version to update to. A failure leaves it.
    pub offer: Option<String>,
    /// `None` until a question ended.
    pub outcome: Option<Outcome>,
}

/// A release, as GitHub lists it.
#[derive(Deserialize, Clone, Debug)]
struct Release {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(Deserialize, Clone, Debug)]
struct Asset {
    name: String,
    /// `uploaded` once whole.
    state: String,
}

/// The three numbers of a version. Anything after them — `-rc.1`, a build —
/// makes it unreadable rather than equal.
fn parse(text: &str) -> Option<Version> {
    let mut parts = text.strip_prefix('v').unwrap_or(text).split('.');
    let version = (
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
    );
    parts.next().is_none().then_some(version)
}

/// The newest version to update to from `running`, if there is one.
///
/// Among several releases and not the latest alone: in the Store's package, the
/// version the Store serves may be behind one it does not have yet.
fn offer(releases: &[Release], running: &str, store: bool) -> Option<String> {
    let running = parse(running)?;
    releases
        .iter()
        .filter(|release| !release.draft && !release.prerelease)
        .filter_map(|release| Some((parse(&release.tag_name)?, release)))
        .filter(|(version, release)| {
            let signed = format!("Candeo_{}_x64.msix", text(*version));
            *version > running
                && (!store
                    || release
                        .assets
                        .iter()
                        .any(|asset| asset.name == signed && asset.state == "uploaded"))
        })
        .map(|(version, _)| version)
        .max()
        .map(text)
}

fn text((major, minor, patch): Version) -> String {
    format!("{major}.{minor}.{patch}")
}

/// Whether it is time to ask by itself, `last` being when Candeo last did and
/// whether it was answered. A clock set back asks again.
fn due(last: Option<(SystemTime, bool)>, now: SystemTime) -> bool {
    last.is_none_or(|(at, answered)| {
        let wait = if answered {
            AFTER_ANSWER
        } else {
            AFTER_FAILURE
        };
        now.duration_since(at).map_or(true, |since| since >= wait)
    })
}

/// GitHub's address for the releases of a repository.
///
/// `https://github.com/owner/name` becomes
/// `https://api.github.com/repos/owner/name/releases`, ten of them. Anything
/// that is not a GitHub repository address gives `None`, and there is then
/// nothing to ask — which is what a fork published elsewhere should get, rather
/// than this repository's releases.
fn releases_address(repository: &str) -> Option<String> {
    let path = repository
        .trim_end_matches('/')
        .strip_prefix("https://github.com/")?;
    let (owner, name) = path.split_once('/')?;
    if owner.is_empty() || name.is_empty() || name.contains('/') {
        return None;
    }
    Some(format!(
        "https://api.github.com/repos/{owner}/{name}/releases?per_page=10"
    ))
}

/// Asks for the releases.
fn releases(address: &str) -> Result<Vec<Release>, String> {
    let answer = crate::http::get(address, "application/vnd.github+json")?;
    serde_json::from_slice(&answer).map_err(|e| e.to_string())
}

/// What a check reaches outside itself, so that it is tested without.
trait World {
    /// Whether Candeo may ask by itself.
    fn enabled(&self) -> bool;
    fn releases(&self) -> Result<Vec<Release>, String>;
    /// Shows the notification; an error means the system refused it.
    fn announce(&self, version: &str) -> Result<(), String>;
    /// Keeps the versions told, for the next launch.
    fn remember(&self, told: &[String]);
    fn changed(&self);
}

#[derive(Default)]
struct Inner {
    offer: Option<String>,
    outcome: Option<Outcome>,
    asking: bool,
    last: Option<(SystemTime, bool)>,
    /// Versions already told: each is, once.
    told: Vec<String>,
    /// Turning the setting off drops the answer under way.
    generation: u32,
}

/// What is known of newer versions. Managed by Tauri, shared by the thread that
/// asks and the commands.
#[derive(Default)]
pub struct Updates {
    inner: Mutex<Inner>,
    /// One question at a time.
    one: Mutex<()>,
}

impl Updates {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Asks, when it is time or when someone asked.
    fn check(&self, world: &impl World, running: &str, store: bool, now: SystemTime, hand: bool) {
        let _one = self.one.lock().unwrap_or_else(PoisonError::into_inner);
        let generation = {
            let mut inner = self.lock();
            // Read under the lock `forget` takes: turned off now, this asks
            // nothing, and turned off later, the answer is dropped.
            if !hand && !(world.enabled() && due(inner.last, now)) {
                return;
            }
            inner.asking = true;
            inner.generation
        };
        world.changed();
        let answer = world.releases();

        let tell = {
            let mut inner = self.lock();
            inner.asking = false;
            if inner.generation != generation {
                None
            } else {
                // Asked by hand, it does not put off the check that announces.
                if !hand {
                    inner.last = Some((now, answer.is_ok()));
                }
                match answer {
                    Err(e) => {
                        // No network, mostly: not worth a warning every hour.
                        tracing::info!("new version not checked: {e}");
                        inner.outcome = Some(Outcome::Failed);
                        None
                    }
                    Ok(releases) => {
                        inner.offer = offer(&releases, running, store);
                        inner.outcome = Some(match inner.offer {
                            Some(_) => Outcome::Newer,
                            None => Outcome::UpToDate,
                        });
                        let new = inner.offer.clone();
                        new.filter(|version| !inner.told.contains(version))
                    }
                }
            }
        };
        world.changed();

        // Asked by hand, the answer shows in the window. It does not count as told:
        // the window may have been closed meanwhile.
        let Some(version) = tell.filter(|_| !hand) else {
            return;
        };
        if let Err(e) = world.announce(&version) {
            // Not told: the next check tries again.
            tracing::warn!("new version not announced: {e}");
            return;
        }
        let mut inner = self.lock();
        inner.told.push(version);
        world.remember(&inner.told);
    }

    /// Drops what was found, and the answer under way. The next check asks.
    fn forget(&self) {
        let mut inner = self.lock();
        inner.generation = inner.generation.wrapping_add(1);
        inner.offer = None;
        inner.outcome = None;
        inner.last = None;
    }
}

impl World for AppHandle {
    fn enabled(&self) -> bool {
        // Unreadable, nothing says it is on.
        enabled(self).unwrap_or(false)
    }

    fn releases(&self) -> Result<Vec<Release>, String> {
        let address = releases_address(REPOSITORY).ok_or("nowhere to ask")?;
        releases(&address)
    }

    fn announce(&self, version: &str) -> Result<(), String> {
        let language = crate::language::current(self);
        let title = i18n::t(
            language,
            "update.title",
            &BTreeMap::from([("version", version.to_owned())]),
        );
        crate::notice::show(self, &title, &i18n::text(language, "update.body"))
    }

    fn remember(&self, told: &[String]) {
        let Some(path) = told_file(self) else { return };
        // Not kept, it is told again at the next launch.
        if let Err(e) = std::fs::write(path, told.join("\n")) {
            tracing::warn!("version told not kept: {e}");
        }
    }

    fn changed(&self) {
        changed(self);
    }
}

/// Tells the window to read [`get_update_check`] again.
pub(crate) fn changed(app: &AppHandle) {
    let _ = app.emit(CHANGED, ());
}

/// The versions told, one a line.
fn told_file(app: &AppHandle) -> Option<PathBuf> {
    let folder = app.path().app_local_data_dir().ok()?;
    Some(folder.join("versions-told.txt"))
}

fn enabled(app: &AppHandle) -> CmdResult<bool> {
    let settings = crate::storage::store(app)?.read_settings()?;
    Ok(settings.preferences.check_for_updates)
}

/// Starts asking, now and then once a day, for as long as Candeo runs.
pub fn start(app: &AppHandle) {
    let told = told_file(app).and_then(|path| std::fs::read_to_string(path).ok());
    app.state::<Updates>().lock().told = told
        .iter()
        .flat_map(|text| text.lines().map(str::to_owned))
        .collect();
    if releases_address(REPOSITORY).is_none() {
        return;
    }
    let app = app.clone();
    let spawned = std::thread::Builder::new()
        .name("candeo-updates".into())
        .spawn(move || loop {
            check(&app, false);
            std::thread::sleep(TICK);
        });
    if let Err(e) = spawned {
        tracing::warn!("new versions not checked: {e}");
    }
}

fn check(app: &AppHandle, hand: bool) {
    let running = app.package_info().version.to_string();
    let store = crate::msix::packaged();
    app.state::<Updates>()
        .check(app, &running, store, SystemTime::now(), hand);
}

#[tauri::command]
pub fn get_update_check(app: AppHandle, updates: State<'_, Updates>) -> CmdResult<UpdateCheck> {
    let enabled = enabled(&app)?;
    let inner = updates.lock();
    Ok(UpdateCheck {
        version: app.package_info().version.to_string(),
        available: releases_address(REPOSITORY).is_some(),
        store: crate::msix::packaged(),
        enabled,
        asking: inner.asking,
        offer: inner.offer.clone(),
        outcome: inner.outcome,
    })
}

/// Asks now, whatever the setting says: that is what the button is for.
/// Away from the runtime's own threads, which it would hold while it waits.
#[tauri::command]
pub async fn check_for_update(app: AppHandle) -> CmdResult<()> {
    tauri::async_runtime::spawn_blocking(move || check(&app, true))
        .await
        .map_err(|e| Failure::unexpected(format!("the check stopped: {e}")))
}

/// Turns the check on or off. Read, changed and written here, like the other
/// preferences, so a decision taken meanwhile elsewhere in the file stays. Off,
/// what was found is forgotten.
#[tauri::command]
pub fn set_check_for_updates(
    app: AppHandle,
    on: bool,
    updates: State<'_, Updates>,
) -> CmdResult<()> {
    let store = crate::storage::store(&app)?;
    let mut settings = store.read_settings()?;
    if settings.preferences.check_for_updates != on {
        settings.preferences.check_for_updates = on;
        store.write_settings(&settings)?;
    }
    if !on {
        updates.forget();
    }
    changed(&app);
    Ok(())
}

/// Opens where this copy is updated from: Candeo's page in the Microsoft Store,
/// or the release's in the browser. The address is built here, from numbers.
#[tauri::command]
pub fn open_update(app: AppHandle, updates: State<'_, Updates>) -> CmdResult<()> {
    let page = if crate::msix::packaged() {
        STORE_PAGE.to_owned()
    } else {
        let offer = updates.lock().offer.clone();
        let Some(version) = offer else { return Ok(()) };
        release_page(&version)
    };
    app.opener()
        .open_url(page, None::<&str>)
        .map_err(|e| Failure::unexpected(format!("cannot open the page to update from: {e}")))
}

fn release_page(version: &str) -> String {
    format!("{REPOSITORY}/releases/tag/v{version}")
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use super::*;

    fn release(tag: &str, assets: &[(&str, &str)]) -> Release {
        serde_json::from_value(serde_json::json!({
            "tag_name": tag,
            "draft": false,
            "prerelease": false,
            "assets": assets
                .iter()
                .map(|(name, state)| serde_json::json!({ "name": name, "state": state }))
                .collect::<Vec<_>>(),
        }))
        .expect("a release")
    }

    /// GitHub, the notifications and the setting, all made up.
    struct Fake {
        enabled: Cell<bool>,
        answer: RefCell<Result<Vec<Release>, String>>,
        asked: Cell<u32>,
        refuses: Cell<bool>,
        announced: RefCell<Vec<String>>,
        kept: RefCell<Vec<String>>,
        /// Run while the question is under way.
        meanwhile: RefCell<Option<Box<dyn FnOnce()>>>,
    }

    impl Fake {
        fn new(tags: &[&str]) -> Self {
            let fake = Self {
                enabled: Cell::new(true),
                answer: RefCell::new(Ok(Vec::new())),
                asked: Cell::new(0),
                refuses: Cell::new(false),
                announced: RefCell::default(),
                kept: RefCell::default(),
                meanwhile: RefCell::default(),
            };
            fake.publish(tags);
            fake
        }

        fn publish(&self, tags: &[&str]) {
            *self.answer.borrow_mut() = Ok(tags.iter().map(|tag| release(tag, &[])).collect());
        }

        fn fail(&self) {
            *self.answer.borrow_mut() = Err("no network".into());
        }
    }

    impl World for Fake {
        fn enabled(&self) -> bool {
            self.enabled.get()
        }
        fn releases(&self) -> Result<Vec<Release>, String> {
            self.asked.set(self.asked.get() + 1);
            if let Some(act) = self.meanwhile.borrow_mut().take() {
                act();
            }
            self.answer.borrow().clone()
        }
        fn announce(&self, version: &str) -> Result<(), String> {
            if self.refuses.get() {
                return Err("refused".into());
            }
            self.announced.borrow_mut().push(version.to_owned());
            Ok(())
        }
        fn remember(&self, told: &[String]) {
            *self.kept.borrow_mut() = told.to_vec();
        }
        fn changed(&self) {}
    }

    fn at(minutes: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs((1_000_000 + minutes) * 60)
    }

    const DAY: u64 = 24 * 60;

    fn tick(updates: &Updates, world: &Fake, minutes: u64) {
        updates.check(world, "0.4.0", false, at(minutes), false);
    }

    fn by_hand(updates: &Updates, world: &Fake, minutes: u64) {
        updates.check(world, "0.4.0", false, at(minutes), true);
    }

    fn state(updates: &Updates) -> (Option<String>, Option<Outcome>, bool) {
        let inner = updates.lock();
        (inner.offer.clone(), inner.outcome, inner.asking)
    }

    #[test]
    fn a_version_is_offered_when_it_is_newer() {
        let newest = |tags: &[&str]| {
            let list: Vec<_> = tags.iter().map(|tag| release(tag, &[])).collect();
            offer(&list, "0.9.0", false)
        };
        // As text, 0.10.0 sorts before 0.9.0.
        assert_eq!(newest(&["v0.10.0"]).as_deref(), Some("0.10.0"));
        assert_eq!(newest(&["v0.9.1", "v1.0.0"]).as_deref(), Some("1.0.0"));
        assert_eq!(newest(&["v0.9.0", "v0.8.9"]), None);
        // What is not three numbers is not compared.
        assert_eq!(
            newest(&["v1.0.0-rc.1", "nightly", "v1.0", "v1.0.0.1"]),
            None
        );
        assert_eq!(newest(&[]), None);

        let mut early = release("v1.0.0", &[]);
        early.prerelease = true;
        let mut unpublished = release("v1.1.0", &[]);
        unpublished.draft = true;
        assert_eq!(offer(&[early, unpublished], "0.9.0", false), None);
    }

    #[test]
    fn the_store_package_waits_for_the_store() {
        let has = |assets: &[(&str, &str)]| vec![release("v0.5.0", assets)];
        let linux = ("candeo_0.5.0_amd64.deb", "uploaded");
        assert_eq!(offer(&has(&[linux]), "0.4.0", true), None);
        assert_eq!(
            offer(
                &has(&[("Candeo_0.4.0_x64.msix", "uploaded")]),
                "0.4.0",
                true
            ),
            None
        );
        // Still on its way up.
        assert_eq!(
            offer(&has(&[("Candeo_0.5.0_x64.msix", "starter")]), "0.4.0", true),
            None
        );
        let served = release("v0.5.0", &[linux, ("Candeo_0.5.0_x64.msix", "uploaded")]);
        assert_eq!(
            offer(std::slice::from_ref(&served), "0.4.0", true).as_deref(),
            Some("0.5.0")
        );
        // A later release the Store does not have hides nothing.
        let next = release("v0.6.0", &[linux]);
        let both = [next, served];
        assert_eq!(offer(&both, "0.4.0", true).as_deref(), Some("0.5.0"));
        assert_eq!(offer(&both, "0.4.0", false).as_deref(), Some("0.6.0"));
    }

    #[test]
    fn a_version_is_told_once_across_launches() {
        let world = Fake::new(&["v0.5.0"]);
        let first = Updates::default();
        tick(&first, &world, 0);
        tick(&first, &world, DAY);
        assert_eq!(world.asked.get(), 2);
        assert_eq!(*world.announced.borrow(), ["0.5.0"]);

        let second = Updates::default();
        second.lock().told = world.kept.borrow().clone();
        tick(&second, &world, 2 * DAY);
        assert_eq!(
            state(&second),
            (Some("0.5.0".into()), Some(Outcome::Newer), false)
        );
        world.publish(&["v0.6.0", "v0.5.0"]);
        tick(&second, &world, 3 * DAY);
        // 0.6.0 withdrawn: 0.5.0 is offered again, not told again.
        world.publish(&["v0.5.0"]);
        tick(&second, &world, 4 * DAY);
        assert_eq!(state(&second).0.as_deref(), Some("0.5.0"));
        assert_eq!(*world.announced.borrow(), ["0.5.0", "0.6.0"]);
    }

    #[test]
    fn a_refused_notification_is_tried_again() {
        let world = Fake::new(&["v0.5.0"]);
        let updates = Updates::default();
        world.refuses.set(true);
        tick(&updates, &world, 0);
        assert_eq!(state(&updates).0.as_deref(), Some("0.5.0"));
        world.refuses.set(false);
        tick(&updates, &world, DAY);
        assert_eq!(*world.announced.borrow(), ["0.5.0"]);
    }

    #[test]
    fn a_version_found_by_hand_waits_for_the_daily_check_to_be_announced() {
        let world = Fake::new(&["v0.4.0"]);
        let updates = Updates::default();
        tick(&updates, &world, 0);
        world.publish(&["v0.5.0"]);
        by_hand(&updates, &world, DAY - 1);
        assert_eq!(
            state(&updates),
            (Some("0.5.0".into()), Some(Outcome::Newer), false)
        );
        assert!(world.announced.borrow().is_empty());
        assert!(world.kept.borrow().is_empty());
        // On its own day, which the question by hand did not move.
        tick(&updates, &world, DAY);
        assert_eq!(*world.announced.borrow(), ["0.5.0"]);
    }

    #[test]
    fn it_asks_a_day_after_an_answer_and_an_hour_after_a_failure() {
        let world = Fake::new(&["v0.4.0"]);
        let updates = Updates::default();
        let asks = |minutes: u64| {
            let before = world.asked.get();
            tick(&updates, &world, minutes);
            world.asked.get() > before
        };
        assert!(asks(0));
        assert!(!asks(DAY - 1));
        world.fail();
        assert!(asks(DAY));
        assert!(!asks(DAY + 59));
        assert!(asks(DAY + 60));
        world.publish(&["v0.4.0"]);
        assert!(asks(DAY + 120));
        assert!(!asks(DAY + 180));
        // The clock set back: nobody knows how long it has been.
        assert!(asks(10));
    }

    #[test]
    fn a_failure_keeps_the_version_found() {
        let world = Fake::new(&["v0.5.0"]);
        let updates = Updates::default();
        tick(&updates, &world, 0);
        world.fail();
        by_hand(&updates, &world, 5);
        assert_eq!(
            state(&updates),
            (Some("0.5.0".into()), Some(Outcome::Failed), false)
        );
    }

    #[test]
    fn turned_off_it_asks_nothing_and_drops_the_answer_under_way() {
        let world = Fake::new(&["v0.5.0"]);
        let updates = std::rc::Rc::new(Updates::default());
        let other = updates.clone();
        *world.meanwhile.borrow_mut() = Some(Box::new(move || other.forget()));
        tick(&updates, &world, 0);
        assert_eq!(state(&updates), (None, None, false));
        assert!(world.announced.borrow().is_empty());

        world.enabled.set(false);
        tick(&updates, &world, 10 * DAY);
        assert_eq!(world.asked.get(), 1);
    }

    /// Through HTTP, as GitHub answers: what is sent, and what is read.
    #[test]
    fn the_request_names_candeo_and_nothing_else() {
        let server = tiny_http::Server::http("127.0.0.1:0").expect("a port");
        let address = format!("http://{}/releases?per_page=10", server.server_addr());
        let served = std::thread::spawn(move || {
            // Bounded: a request never sent fails this test, rather than hang it.
            let next = || {
                server
                    .recv_timeout(Duration::from_secs(10))
                    .expect("listening")
                    .expect("a request")
            };
            let request = next();
            assert_eq!(request.method(), &tiny_http::Method::Get);
            assert_eq!(request.url(), "/releases?per_page=10");
            let mut sent: Vec<String> = request
                .headers()
                .iter()
                .map(|h| format!("{}: {}", h.field, h.value).to_lowercase())
                // How the connection is held, which says nothing of who asks.
                .filter(|h| {
                    !["host:", "connection:", "accept-encoding:"]
                        .iter()
                        .any(|name| h.starts_with(name))
                })
                .collect();
            sent.sort();
            // Longer than one read, what matters last.
            let body = format!(
                r#"[{{"tag_name":"v0.5.0","html_url":"https://example.invalid",
                "draft":false,"prerelease":false,"body":"{}",
                "assets":[{{"name":"Candeo_0.5.0_x64.msix","state":"uploaded","size":3}}]}}]"#,
                "Notes. ".repeat(10_000)
            );
            request
                .respond(tiny_http::Response::from_string(body))
                .expect("answered");
            next()
                .respond(tiny_http::Response::from_string("[]").with_status_code(403))
                .expect("answered");
            sent
        });
        let list = releases(&address).expect("the releases");
        assert_eq!(offer(&list, "0.4.0", true).as_deref(), Some("0.5.0"));
        // Refused, an empty list is not "no release".
        assert!(releases(&address).is_err());
        assert_eq!(
            served.join().expect("the server"),
            ["accept: application/vnd.github+json", "user-agent: candeo"]
        );
    }

    /// Both addresses come from `repository` in `Cargo.toml`: a repository that
    /// moves is one line there.
    #[test]
    fn the_addresses_follow_the_repository() {
        assert_eq!(
            releases_address("https://github.com/someone/candeo").as_deref(),
            Some("https://api.github.com/repos/someone/candeo/releases?per_page=10")
        );
        // A trailing slash, as a manifest may carry it.
        assert_eq!(
            releases_address("https://github.com/an-org/candeo/").as_deref(),
            Some("https://api.github.com/repos/an-org/candeo/releases?per_page=10")
        );
        // Not GitHub, or not a repository: nothing to ask.
        for elsewhere in [
            "https://gitlab.com/someone/candeo",
            "https://github.com/someone",
            "https://github.com/someone/candeo/issues",
            "",
        ] {
            assert_eq!(releases_address(elsewhere), None, "{elsewhere}");
        }
        assert!(release_page("0.5.0").ends_with("/releases/tag/v0.5.0"));
    }
}
