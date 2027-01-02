//! Storage for effects and settings.
//!
//! Three locations, see
//! [`docs/design/effects-library.md`](../../../../docs/design/effects-library.md):
//!
//! ```text
//! app_data_dir()/effects/<name>.ts        the effects, one file each, named after the effect
//! app_cache_dir()/effects/<name>.json     what compiling them produced: JavaScript, manifest, swatch
//! app_config_dir()/settings.json          preferences · devices · applied effect · effect parameters
//! ```
//!
//! The effect is **content**; the choice of the active effect is
//! **configuration**. On Windows the data and configuration directories are the
//! same, on Linux they are not — hence going through the Tauri API rather than a
//! constant.
//!
//! # An effect is a file, and its name is the file name
//!
//! Listing the folder is the whole library, and adding an effect is saving a
//! file there. The name is the key of everything that refers to an effect:
//! `settings.json`, the engine, the tray menu. Renaming from the application
//! moves those references; renaming outside it makes a new effect.
//!
//! A file is compiled here, by [`Store::compile_effect`]: Oxc strips its types
//! ([`crate::runtime::compile`]), then the module runs once to read what it
//! declares. The window asks for the files whose cache is stale, at startup and
//! on Refresh. Nothing runs code whose cache does not match the file's current
//! bytes.
//!
//! # The shape of the file: preferences on one side, devices on the other
//!
//! `settings.json` holds two things that do not belong together: what applies to
//! the whole application ([`Preferences`]) and what is **indexed by device**
//! (`devices`, `activeEffects`, `effectParams`). Mixing them at the root is what
//! produced the three single-device leftovers removed here: `activeEffect`,
//! `device` and `brightness` described **one** effect, **one** device and **one**
//! level, while the engine has run one effect per device since issue #26. It was
//! not the wrong value, it was the wrong **shape** — and bringing it back as it
//! was would have produced a file that misdescribes reality.
//!
//! The rule that follows holds for everything added later: **a global preference
//! goes in `preferences`, anything that depends on a keyboard goes in an indexed
//! list.** The language, when it arrives, therefore has nothing to decide.
//!
//! All file handling lives in [`Store`], which receives its base paths as
//! arguments; the Tauri commands only resolve them. That is what makes it all
//! testable in a temporary directory, without an application.
//!
//! # Shipped effects are files too
//!
//! The effects Candeo ships are copied into the folder once, at startup, and are
//! from then on files: listed and run like any other. `settings.json` remembers
//! what was copied, to update an unchanged copy and never bring back one someone
//! removed — see [`Store::seed_shipped`]. The application does not delete, rename
//! or overwrite them, and brings them back on request — see
//! [`Store::restore_shipped`].

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Manager, State};
use tauri_plugin_opener::OpenerExt;

use crate::activity::{Cause, Change};
use crate::failure::Failure;
use crate::journal::LogLevel;
use crate::language::LanguageSetting;
use crate::runtime::dimming::Dimming;
use crate::runtime::swatch::{self, Swatch};
use crate::shipped::Shipped;
use crate::{AppState, CmdResult, DeviceRef};

/// Version of the effects API provided by this version of the application.
///
/// A module may declare the version it was written against (`apiVersion`,
/// 1 when absent): that is what allows cleanly refusing an effect written
/// against an API this version does not know, rather than letting it fail on
/// the first frame.
pub const EFFECTS_API_VERSION: u32 = 1;

/// Extension of an effect's source file.
const SOURCE_EXTENSION: &str = "ts";

/// Names reserved by Windows: a file with such a name is refused by the system,
/// in any directory and whatever its extension.
const RESERVED_NAMES: &[&str] = &[
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
    "com9", "com¹", "com²", "com³", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8",
    "lpt9", "lpt¹", "lpt²", "lpt³",
];

// ---------------------------------------------------------------- exposed types

/// What an effect declares about itself, as the gallery and the tray need it.
///
/// For a file, `name` is the file name and the rest is what the module exports,
/// read by running it once — never written by hand.
///
/// camelCase like the other exposed types: `params` already holds JSON written on
/// the TypeScript side. A single snake_case field in the middle would only show
/// at run time.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    pub name: String,
    /// A string, or a map of languages: see [`text_or_empty`].
    #[serde(default = "empty_text")]
    pub description: serde_json::Value,
    /// Declared parameters, as the interface will present them.
    ///
    /// Kept as raw JSON: their shape is that of `ParamSpec` on the TypeScript
    /// side, it evolves with the editor, and the Rust side does not interpret
    /// them. Typing them here would create a second, unused source of truth.
    #[serde(default)]
    pub params: serde_json::Map<String, serde_json::Value>,
    /// Version of the effects API the effect was written against.
    pub api_version: u32,
    /// The effect declares `inputs: ['keys']`: key presses are read while it
    /// runs, which the gallery shows.
    #[serde(default)]
    pub reads_keys: bool,
    /// The effect declares `inputs: ['clock']`: it is given the wall-clock time.
    /// Nothing is captured for it, and the gallery says so all the same — what
    /// an effect reads is what someone chooses it by.
    #[serde(default)]
    pub reads_clock: bool,
    /// The effect declares `inputs: ['signals']`: it is given every value held
    /// (#108). Bound parameters need no declaration, and are not what this
    /// says.
    #[serde(default)]
    pub reads_signals: bool,
    /// The effect declares `inputs: ['audio']`: it is given the sound playing,
    /// analysed (#107).
    #[serde(default)]
    pub reads_audio: bool,
    /// The effect declares `inputs: ['system']`: it is given what the computer
    /// is doing (§2.4).
    #[serde(default)]
    pub reads_system: bool,
    /// The game it is for, `cs2`: the gallery keeps it with the game's rather
    /// than among the others (`docs/design/game-state-integration.md` §5).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game: Option<String>,
    /// Which lights it makes sense on, `keys` or `zones`, or `all`: said by its
    /// author (`docs/design/device-sdk.md` §2). An effect saying nothing was
    /// written for keys.
    #[serde(default = "keys_only")]
    pub kinds: Vec<String>,
    /// What it needs of a device to work at all: `matrix`, `geometry` (§3).
    #[serde(default)]
    pub requires: Vec<String>,
}

/// Where an effect saying nothing makes sense: every effect so far was written
/// for a keyboard.
fn keys_only() -> Vec<String> {
    vec!["keys".to_owned()]
}

/// What an effect may say it needs, and whether a device has it.
const CAPABILITIES: [&str; 2] = ["matrix", "geometry"];

impl Manifest {
    /// Whether it is offered for a device of `layout`: its kind of lights one
    /// the effect makes sense on, what it needs there, and keys to press when
    /// it reads presses. An effect that would show nothing, or a degenerate
    /// row, on a device is not offered for it.
    pub fn applies_to(&self, layout: &candeo_device::Layout) -> bool {
        let lights = match layout.lights {
            candeo_device::Lights::Keys => "keys",
            candeo_device::Lights::Zones => "zones",
        };
        let makes_sense = self.kinds.iter().any(|k| k == "all" || k == lights);
        let has = |capability: &str| match capability {
            "matrix" => layout.grid,
            // Every light of a definition has its rectangle.
            "geometry" => true,
            _ => false,
        };
        makes_sense
            && self.requires.iter().all(|c| has(c))
            && (!self.reads_keys || layout.lights == candeo_device::Lights::Keys)
    }
}

/// Kind of effect: shipped with the application, or the user's.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum EffectKind {
    /// A file of the shipped folder, copied by the application and recorded as
    /// such, modified or not.
    Builtin,
    /// A file of the user's folder.
    User,
}

/// Whether an effect can run, as far as its cache says.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum EffectState {
    /// Compiled for the file's current bytes: it can be previewed, applied and
    /// listed in the tray. Built-in effects are always ready.
    Ready,
    /// Never compiled, or changed since: the window has it compiled at startup
    /// and on Refresh. Until then its manifest is only its name.
    Stale,
    /// Compiled for the file's current bytes, and it does not compile or load:
    /// `error` says why. Not retried until the file changes.
    Broken,
}

/// Library entry: the manifest, plus what is not part of it.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct EffectEntry {
    /// The effect's key, `<source>:<name>`: see [`EffectKey`].
    pub id: String,
    pub kind: EffectKind,
    pub state: EffectState,
    /// Why a [`EffectState::Broken`] effect does not compile or load.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// SHA-256 of the source file, to hand back to [`Store::compile_effect`]:
    /// the version to compile.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hash: Option<String>,
    /// A built-in whose file no longer has the hash recorded when it was copied:
    /// edited outside the application. Always false for the user's effects.
    pub modified: bool,
    /// Color swatch, **sampled by running the effect**.
    ///
    /// It is not in the manifest, and that is not a filing detail: the manifest
    /// is what the author declares, the swatch is what the effect does. Mixing
    /// them would reopen the door to a hand-written swatch, and so to a swatch
    /// that lies.
    ///
    /// Carried by the entry so that the list is enough to show it: a thumbnail
    /// needing a second call per effect would make as many round trips as the
    /// library has entries.
    ///
    /// Empty when it could not be computed — see [`crate::runtime::swatch`].
    /// The interface then falls back to a neutral dot.
    pub swatch: Swatch,
    #[serde(flatten)]
    pub manifest: Manifest,
}

/// Effect ids from the directory layout and the names they became, filled by
/// the migration at startup and read by the window for its drafts. See
/// [`Store::migrate_directories`].
#[derive(Default)]
pub struct MigratedEffects(pub Mutex<BTreeMap<String, String>>);

/// What [`Store::seed_shipped`] did, for the log.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Seeding {
    /// Shipped effects copied for the first time.
    pub copied: usize,
    /// Unchanged copies replaced by a newer shipped version.
    pub updated: usize,
}

/// Brightness of a keyboard that was just plugged in: full.
///
/// It is the least surprising default, and it is also the value the file
/// **does not write** — see [`DeviceRecord::brightness`].
pub const DEFAULT_BRIGHTNESS: u8 = 255;

/// Decision made for a device, once, and kept.
///
/// The default is [`Detected`](DeviceState::Detected): **a device never seen
/// before is not controlled**. Writing to a USB device we barely understand is
/// not harmless, and for a catalog that grows — keyboards, mice, memory, fans —
/// adopting by default is how you break someone's hardware.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum DeviceState {
    /// Listed, but **not** opened. The state of every device nobody has made a
    /// decision about yet.
    #[default]
    Detected,
    /// Opened automatically at startup, without asking anything.
    Adopted,
    /// Left alone, and stays that way.
    Ignored,
}

/// What `settings.json` keeps about a device: its identity, and the decision.
///
/// # Identity is VID / PID / serial number
///
/// **Neither the variant nor the firmware.** The same keyboard reported itself as
/// `v1.4 / Unkown Variant` then `v1.5 / Quartz` during the protocol survey: a
/// binding that matches on those fields breaks on update, and the adopted device
/// becomes a stranger overnight.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DeviceRecord {
    pub vid: u16,
    pub pid: u16,
    /// The fingerprint of the unit's serial number, when the system reports one
    /// ([`crate::journal::fingerprint`]). It tells two units of one model apart
    /// without the serial itself being written down, as `PRIVACY.md` promises.
    ///
    /// Absent from the file rather than `null`: most entries will not have one,
    /// and a repeated empty key tells nothing to whoever rereads their settings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fingerprint: Option<String>,
    /// The serial itself, as files written by earlier versions hold it: read,
    /// turned into [`Self::fingerprint`] by [`Settings::absorb_legacy`], never
    /// written back. Kept under its old key so that those versions, which match
    /// an entry without one on its model, still find the device they control.
    #[serde(default, rename = "serial", skip_serializing)]
    legacy_serial: Option<String>,
    pub state: DeviceState,
    /// Brightness kept for **this** device.
    ///
    /// # Why here rather than at the root
    ///
    /// It already is everywhere else: `Keyboard::set_brightness` is a device
    /// command (`0x0f`/`0x04`), separate from the running effect, and
    /// `set_brightness(device, level)` has taken a [`DeviceRef`] since day one.
    /// The global scalar in `Settings` was the only place that said otherwise —
    /// and two keyboards have no reason to share a level.
    ///
    /// # `None` means "the default", not "off"
    ///
    /// The file then holds nothing at all: writing [`DEFAULT_BRIGHTNESS`] for
    /// every device merely plugged in would grow it with entries that decide
    /// nothing. Same economy as `devices` and `effectParams` — an entry exists
    /// only if someone moved something. It is also why an entry back to
    /// `detected` **without** brightness disappears: see [`Self::is_inert`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brightness: Option<u8>,
    /// What this device's brightness follows, the sound or a signal (§2.2.2 of
    /// `inputs-and-automations.md`). Absent while it follows nothing: the
    /// slider's brightness, as before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dimming: Option<Dimming>,
    /// A state this version does not know: see [`Kept`]. `state` is then
    /// `detected`, so the device is not controlled.
    #[serde(skip)]
    kept_state: Option<Kept>,
    /// What this version does not know, written back unchanged: see
    /// [`Settings::unknown`].
    #[serde(flatten)]
    pub unknown: serde_json::Map<String, serde_json::Value>,
}

impl DeviceRecord {
    /// True if this entry no longer keeps any decision.
    ///
    /// `detected` without brightness says exactly what the **absence** of an
    /// entry says. Keeping it would tell nothing to whoever rereads their
    /// settings, and would grow the file by one line per device touched once.
    fn is_inert(&self) -> bool {
        // What a newer version keeps here is a decision too, even unread.
        self.state == DeviceState::Detected
            && self.brightness.is_none()
            && self.dimming.is_none()
            && self.kept_state.is_none()
            && self.unknown.is_empty()
    }

    /// Whether a newer version keeps something here that this one cannot read.
    pub(crate) fn holds_newer(&self) -> bool {
        self.kept_state.is_some() || !self.unknown.is_empty()
    }

    /// True if this entry designates the enumerated device.
    ///
    /// VID and PID must match; the serial is compared only if **both sides**
    /// carry one. This is not laxity, it is the only rule that holds both ways:
    ///
    /// - the serial tells apart two units of the same model — without it,
    ///   adopting one would adopt the other;
    /// - but a silent enumeration — hidraw without a udev rule, a hub that
    ///   passes nothing on — must not unmatch an already adopted device,
    ///   otherwise the decision would have to be made again on every plug-in.
    pub fn matches(&self, vid: u16, pid: u16, serial: Option<&str>) -> bool {
        if self.vid != vid || self.pid != pid {
            return false;
        }
        match (self.kept_fingerprint(), serial) {
            (Some(ours), Some(theirs)) => ours == crate::journal::fingerprint(theirs),
            _ => true,
        }
    }

    /// The fingerprint this entry holds, or the one of a serial an earlier
    /// version wrote, while [`Settings::absorb_legacy`] has not run.
    fn kept_fingerprint(&self) -> Option<String> {
        self.fingerprint.clone().or_else(|| {
            self.legacy_serial
                .as_deref()
                .map(crate::journal::fingerprint)
        })
    }

    /// Fills in the fingerprint if it was just learned, never erases it: a
    /// silent enumeration must not make the entry lose what tells it apart from
    /// the unit next to it.
    fn learn(&mut self, serial: Option<&str>) {
        if self.fingerprint.is_none() {
            self.fingerprint = self
                .kept_fingerprint()
                .or_else(|| serial.map(crate::journal::fingerprint));
        }
        self.legacy_serial = None;
    }
}

/// The effect **applied** on a device, the one driving its LEDs.
///
/// # A list, not a scalar
///
/// The field before it — `activeEffect: Option<String>` — described **one**
/// active effect, while the engine has run one per device since issue #26. No
/// value could make that field right: its shape was wrong. One entry per
/// device, absent until something has been applied, is the only one that
/// describes what the engine actually does.
///
/// # It is not what is being previewed
///
/// **Preview never writes here.** Previewing an effect does not keep it: "Apply"
/// decides, and it is the action that sends to the keyboard. See
/// [`crate::runtime::start_preview`], which has no access to the disk.
///
/// # The key is the [`DeviceRef`], without serial number
///
/// Same reason as [`EffectParamsRecord`]: the engine loops are indexed by
/// VID/PID, two units of the same model share one, and telling them apart here
/// would promise a separation the engine does not keep.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ActiveEffectRecord {
    pub vid: u16,
    pub pid: u16,
    /// Id of the applied effect.
    pub effect: String,
}

/// The definition of yours chosen for a device model (`docs/design/device-sdk.md`
/// §9). Per model, as [`ActiveEffectRecord`]: one definition drives a model.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DefinitionChoice {
    pub vid: u16,
    pub pid: u16,
    /// A file of yours, by name.
    pub file: String,
}

/// An effect's parameters, kept for **one** device.
///
/// # Why device and effect together
///
/// "The wave, but slower" is tuned on a given keyboard: the same effect has no
/// reason to run at the same speed on two devices, and two effects on the same
/// device do not have the same parameters. The key is therefore the pair, and
/// switching effects then coming back finds its parameters again.
///
/// # Without the serial number, unlike [`DeviceRecord`]
///
/// Deliberate: every engine command targets a [`DeviceRef`], that is a VID and a
/// PID. Two units of the same model already share their render loop — telling
/// them apart *here* would promise a separation the rest of the application does
/// not keep, and the setting would seem lost one time out of two. Adoption, on
/// the other hand, decides to open a specific device: it needs the serial, and
/// that is why it carries it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct EffectParamsRecord {
    pub vid: u16,
    pub pid: u16,
    /// Id of the tuned effect.
    pub effect: String,
    /// The values, as the interface sends them to the engine.
    ///
    /// Raw JSON, like [`Manifest::params`]: their shape is that of `ParamValue`
    /// on the TypeScript side — a number, a string, a boolean or a `{r,g,b}`
    /// color — and the Rust side does not interpret them. Typing them here would
    /// create a second source of truth, which would diverge at the first
    /// parameter type added.
    pub values: serde_json::Map<String, serde_json::Value>,
    /// Parameters that read a signal instead of their value, by parameter:
    /// `{"colour": "signal:status"}`. The value above stays, and is what the
    /// effect shows while the signal is absent (§2.3.1). Beside the values
    /// rather than in a record of its own: a binding follows the effect on the
    /// device, and goes when it goes.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub bindings: crate::runtime::Bindings,
}

/// A device model while it is split into regions (`docs/design/regions.md` §8).
///
/// # A key of its own, beside the device's records
///
/// Not a `region` field on `effectParams`: an older build ignores a field it
/// does not know, so a region's record would read there as the device's, and
/// its next write would keep it without the region. Here an older build drops
/// the whole key, and the device comes back whole with what it had before it
/// was split: the device's own records — `activeEffects`, `effectParams`, the
/// `dimming` of its `devices` entry — are not touched while it is split.
///
/// Keyed by VID and PID without serial, as [`ActiveEffectRecord`] is: every
/// engine command targets a model. The entry alone is a split device whose
/// regions run nothing.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SplitDeviceRecord {
    pub vid: u16,
    pub pid: u16,
    /// Each region's applied effect and what its brightness follows; a region
    /// keeping neither has no record.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub regions: Vec<RegionRecord>,
    /// The settings kept per region and effect, as `effectParams` keeps them
    /// per device and effect: two regions running one effect can bind it to
    /// different signals.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effect_params: Vec<RegionEffectParamsRecord>,
}

impl SplitDeviceRecord {
    /// This region's record, made empty if it had none.
    fn region_mut(&mut self, region: &str) -> &mut RegionRecord {
        let i = match self.regions.iter().position(|r| r.region == region) {
            Some(i) => i,
            None => {
                self.regions.push(RegionRecord {
                    region: region.to_owned(),
                    effect: None,
                    dimming: None,
                });
                self.regions.len() - 1
            }
        };
        &mut self.regions[i]
    }

    /// This region and effect's settings, made empty if there were none.
    fn params_mut(&mut self, region: &str, effect: &str) -> &mut RegionEffectParamsRecord {
        let found = self
            .effect_params
            .iter()
            .position(|r| r.region == region && r.effect == effect);
        let i = match found {
            Some(i) => i,
            None => {
                self.effect_params.push(RegionEffectParamsRecord {
                    region: region.to_owned(),
                    effect: effect.to_owned(),
                    values: serde_json::Map::new(),
                    bindings: crate::runtime::Bindings::new(),
                });
                self.effect_params.len() - 1
            }
        };
        &mut self.effect_params[i]
    }

    /// Same economy as the rest of the file: no record holding nothing. The
    /// entry itself stays, empty or not, for as long as the model is split.
    fn drop_empty(&mut self) {
        self.regions
            .retain(|r| r.effect.is_some() || r.dimming.is_some());
        self.effect_params
            .retain(|r| !r.values.is_empty() || !r.bindings.is_empty());
    }
}

/// One region of a split device: its applied effect, and its follow.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RegionRecord {
    /// The region's id, as its definition declares it.
    pub region: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effect: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dimming: Option<Dimming>,
}

/// An effect's settings kept for one region: [`EffectParamsRecord`], plus the
/// region.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RegionEffectParamsRecord {
    pub region: String,
    pub effect: String,
    pub values: serde_json::Map<String, serde_json::Value>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub bindings: crate::runtime::Bindings,
}

/// What applies to the whole application, and to no device in particular.
///
/// A separate object rather than fields at the root: this layout is what
/// prevents the confusion this module just came out of. Anything that depends on
/// a keyboard lives in an indexed list; what does not lives here, and the
/// language — when it arrives — will have nothing to decide.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Preferences {
    /// Log level, when someone changed it from the application.
    ///
    /// `None` — and so absent from the file — means "the default", not "no
    /// log": writing the default would suggest a decision where there was none,
    /// and would freeze along the way a choice the next version might want to
    /// revisit.
    ///
    /// **It survives a restart**, and that is a trade-off: automatically going
    /// back to the default would protect against a full disk, persistence serves
    /// whoever is tracking a bug **at startup** — device adoption is one — who
    /// cannot be asked to raise the level after the fact. The price is paid by
    /// the notice the interface shows about it. See [`crate::journal`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub log_level: Option<LogLevel>,
    /// Interface language. `system`, the default, is not written.
    #[serde(
        skip_serializing_if = "LanguageSetting::is_system",
        deserialize_with = "LanguageSetting::from_file"
    )]
    pub language: LanguageSetting,
    /// A device that opens starts its applied effect again. On by default, and
    /// written only when turned off. See [`crate::runtime::resume_applied`].
    #[serde(skip_serializing_if = "is_true")]
    pub resume_effects: bool,
    /// Log files kept, one per day; `0` keeps them all. Written only when it differs
    /// from [`crate::journal::DEFAULT_FILES_KEPT`].
    #[serde(skip_serializing_if = "is_default_files_kept")]
    pub log_files_kept: u32,
    /// Light or dark interface. `system`, the default, is not written.
    #[serde(skip_serializing_if = "Theme::is_system")]
    pub theme: Theme,
    /// Whether Candeo asks GitHub by itself, at launch then once a day, if a
    /// newer version exists (#139). On by default, and written only when turned
    /// off. It says nothing about installing anything — what
    /// the answer allows is showing a version and a link.
    #[serde(skip_serializing_if = "is_true")]
    pub check_for_updates: bool,
    /// Pause automations: no rule interrupts any device until it is turned back
    /// on (#106). A setting rather than a state of the running application, so
    /// that a "do not disturb" set for a game survives the restart in the
    /// middle of it. Off by default, and written only when on.
    #[serde(skip_serializing_if = "is_false")]
    pub automations_paused: bool,
    /// The choices a newer version wrote with a text this one does not know, by
    /// key: see [`Kept`]. Each is at its default here.
    #[serde(skip)]
    kept: BTreeMap<&'static str, Kept>,
    /// What this version does not know, written back unchanged: see
    /// [`Settings::unknown`].
    #[serde(flatten)]
    pub unknown: serde_json::Map<String, serde_json::Value>,
}

/// A choice from a list, such as a theme, as a newer version wrote it: a text
/// this version does not know (#535). The choice is at its default while it
/// runs, and [`Store::write_settings`] puts the text back at its key, until
/// someone makes that choice again or resets the settings. Apart from the settings' own fields, so that
/// the window never receives it.
type Kept = String;

/// The text of a choice from the list `T`, when `T` does not have it.
fn unknown_text<T: serde::de::DeserializeOwned>(value: &serde_json::Value) -> Option<Kept> {
    let text = value.as_str()?;
    T::deserialize(value).is_err().then(|| text.to_owned())
}

impl Preferences {
    /// Whether the choice at `key` is one a newer version wrote, at its default
    /// here: see [`Kept`].
    pub(crate) fn is_newer(&self, key: &str) -> bool {
        self.kept.contains_key(key)
    }

    /// Sets the theme. Returns true if the file must be written: a kept text is
    /// replaced even by the default already in effect.
    pub fn set_theme(&mut self, theme: Theme) -> bool {
        let kept = self.kept.remove("theme").is_some();
        std::mem::replace(&mut self.theme, theme) != theme || kept
    }

    /// As [`Self::set_theme`], for the language.
    pub fn set_language(&mut self, language: LanguageSetting) -> bool {
        let kept = self.kept.remove("language").is_some();
        std::mem::replace(&mut self.language, language) != language || kept
    }

    /// As [`Self::set_theme`], for the log level.
    pub fn set_log_level(&mut self, level: LogLevel) -> bool {
        let kept = self.kept.remove("logLevel").is_some();
        self.log_level.replace(level) != Some(level) || kept
    }
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            log_level: None,
            language: LanguageSetting::default(),
            resume_effects: true,
            log_files_kept: crate::journal::DEFAULT_FILES_KEPT,
            theme: Theme::default(),
            check_for_updates: true,
            automations_paused: false,
            kept: BTreeMap::new(),
            unknown: serde_json::Map::new(),
        }
    }
}

/// The interface theme. Only the window reads it: it sets `data-theme` on the
/// document, and `system` leaves the system's setting to decide.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

impl Theme {
    fn is_system(&self) -> bool {
        *self == Self::System
    }
}

fn is_true(value: &bool) -> bool {
    *value
}

fn is_false(value: &bool) -> bool {
    !*value
}

fn is_default_files_kept(value: &u32) -> bool {
    *value == crate::journal::DEFAULT_FILES_KEPT
}

/// Persistent settings.
///
/// `#[serde(default)]` on the whole struct: a `settings.json` written by an
/// earlier version, missing a field added since, reloads without error instead
/// of leaving the application silent at startup.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    /// Shape of the file, for migrations that cannot be told from the content.
    ///
    /// A file without it predates the field: it reads as 0, not as
    /// [`SETTINGS_VERSION`], which only the settings of a first launch get. See
    /// [`Store::migrate_directories`].
    #[serde(default)]
    pub version: u32,
    /// What depends on no device. See [`Preferences`].
    pub preferences: Preferences,
    /// Decisions made device by device, brightness included.
    ///
    /// Holds only those that **differ from the default**: a device absent from
    /// this list is `detected` and at full brightness, which is exactly the state
    /// of a device never encountered. The file therefore does not grow by one
    /// entry for each device plugged in once.
    pub devices: Vec<DeviceRecord>,
    /// The definition chosen per device model, when it is not the default.
    /// Absent from the file until someone chooses one of theirs.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub definitions: Vec<DefinitionChoice>,
    /// The effect **applied** on each device. See [`ActiveEffectRecord`].
    ///
    /// Same economy as the rest: no entry until something has been applied, and
    /// the entry goes when the effect stops or is deleted.
    pub active_effects: Vec<ActiveEffectRecord>,
    /// Effect parameters kept, per device and per effect.
    ///
    /// Same economy as `devices`: an entry exists only if someone **moved** a
    /// slider. Restoring the declared values removes it, rather than writing a
    /// copy of the defaults that the next version of the effect would
    /// contradict.
    pub effect_params: Vec<EffectParamsRecord>,
    /// The device models split into regions, each with what its regions run.
    /// See [`SplitDeviceRecord`]; absent while no device is split.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub split_devices: Vec<SplitDeviceRecord>,
    /// Named settings for one effect, offered on every device and region. See
    /// [`crate::presets::PresetRecord`]; absent while there is none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub presets: Vec<crate::presets::PresetRecord>,
    /// Each target's layers, over the base `activeEffects` or its region
    /// keeps (`docs/design/composition.md` §3.11). A key of its own: an older
    /// build sees the base alone and runs it, the right way to fall short. See
    /// [`crate::layers::StackRecord`]; absent while no target has a layer.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub layers: Vec<crate::layers::StackRecord>,
    /// Named layers, in the order they were saved (`docs/design/layers-ui.md`
    /// §5.5); absent while there is none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub saved_layers: Vec<crate::layers::SavedLayerRecord>,
    /// Named masks, in the order they were saved; absent while there is none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub saved_masks: Vec<crate::layers::SavedMaskRecord>,
    /// Named lightings, an effect and its layers, in the order they were
    /// saved; absent while there is none. **Raw JSON, read one by one**, as
    /// `rules` are and for the same reason: see [`crate::scenes`].
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub scenes: Vec<serde_json::Value>,
    /// The shipped effects copied into the folder, by name: the hash of the
    /// version copied, or `None` when a file of that name was already there and
    /// was left alone. See [`Store::seed_shipped`].
    ///
    /// An entry stays when its file is deleted or renamed: it is what keeps a
    /// shipped effect someone removed from coming back at the next launch.
    pub shipped_effects: BTreeMap<String, Option<String>>,
    /// Automation rules, in their order, which is their priority (#106).
    ///
    /// At the root: a rule belongs to no single device — it can target several
    /// — and is not a preference either.
    ///
    /// **Raw JSON, read rule by rule** through [`Settings::rules`]. One rule
    /// edited by hand into something unreadable must cost that rule, not the
    /// file: typed here, it would fail the whole read and leave the application
    /// silent at startup. A broken rule stays as it was written, and does
    /// nothing.
    pub rules: Vec<serde_json::Value>,
    /// The signals API (#108): whether it listens, where, and its token. Absent
    /// from the file until someone turns it on. See [`crate::signals`].
    #[serde(skip_serializing_if = "crate::signals::SignalsConfig::is_default")]
    pub signals: crate::signals::SignalsConfig,
    /// Whether assistants may connect through MCP (#359). Absent from the file
    /// until someone turns it on. See [`crate::mcp`].
    #[serde(skip_serializing_if = "crate::mcp::McpConfig::is_default")]
    pub mcp: crate::mcp::McpConfig,
    /// How the sound playing is heard (#107): the gain and beat sensitivity set
    /// in Settings. Absent while they are the defaults.
    #[serde(
        default,
        skip_serializing_if = "crate::audio::analysis::Tuning::is_default"
    )]
    pub sound: crate::audio::analysis::Tuning,
    /// The log level as an earlier version wrote it, **at the root**.
    ///
    /// Read, never written back (`skip_serializing`): [`Store::read_settings`]
    /// moves it into [`Preferences`], and it disappears from the file on the first
    /// write. Without this bridge, moving `logLevel` would have reset to the
    /// default the level of whoever was **in the middle of** chasing a failure —
    /// that is, at the worst moment, since it is the only one where this setting
    /// matters.
    ///
    /// The rejected alternative: do nothing and accept it. It cost twelve fewer
    /// lines and one lost debugging run. To remove once no `settings.json` older
    /// than v2.1 is around any more.
    #[serde(default, rename = "logLevel", skip_serializing)]
    legacy_log_level: Option<LogLevel>,
    /// What this version does not know, kept as it was read and written back
    /// unchanged (#373).
    ///
    /// A build used to write back only what it knew, so one older than the
    /// file's last writer erased whatever came since. An old 0.5.1 left installed
    /// beside the Store version erased every rule and the chosen definitions that
    /// way in October 2026, and it happens whenever two builds alternate — the
    /// Store's at logon, a development one beside it. From this version on, a
    /// build changes only what it understands; the same goes for
    /// [`Preferences`] and [`DeviceRecord`], where new settings land most.
    ///
    /// ⚠️ `signals`, `sound`, `definitions`, `activeEffects`, `effectParams`,
    /// `splitDevices` and a [`Dimming`] keep nothing unknown: add no field to
    /// them, an older 1.x would erase it. New data goes beside them, where it is
    /// kept (`docs/compatibility.md`).
    #[serde(flatten)]
    pub unknown: serde_json::Map<String, serde_json::Value>,
}

/// Current shape of `settings.json`.
///
/// - 0: effects referenced by their directory id;
/// - 1: user effects referenced by their name, built-in effects by their id;
/// - 2: every effect referenced by its name;
/// - 3: every effect referenced by its key, `<source>:<name>`.
pub const SETTINGS_VERSION: u32 = 3;

impl Default for Settings {
    fn default() -> Self {
        Self {
            version: SETTINGS_VERSION,
            preferences: Preferences::default(),
            devices: Vec::new(),
            definitions: Vec::new(),
            active_effects: Vec::new(),
            effect_params: Vec::new(),
            split_devices: Vec::new(),
            presets: Vec::new(),
            layers: Vec::new(),
            saved_layers: Vec::new(),
            saved_masks: Vec::new(),
            scenes: Vec::new(),
            shipped_effects: BTreeMap::new(),
            rules: Vec::new(),
            signals: crate::signals::SignalsConfig::default(),
            mcp: crate::mcp::McpConfig::default(),
            sound: crate::audio::analysis::Tuning::default(),
            legacy_log_level: None,
            unknown: serde_json::Map::new(),
        }
    }
}

/// A place an effect is used: see [`Settings::uses`].
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum EffectUse {
    /// Applied on a whole device.
    Device { device: crate::DeviceRef },
    /// Applied on a region.
    Region {
        device: crate::DeviceRef,
        region: String,
    },
    /// Drawn by a layer of a device, or of its region.
    Layer {
        device: crate::DeviceRef,
        region: Option<String>,
    },
    /// Shown by a rule, or drawn over what the device runs.
    Rule { name: String, over: bool },
}

/// What goes with a deleted effect: see [`Settings::belongings`].
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Belongings {
    pub presets: Vec<crate::presets::PresetRecord>,
    pub saved_layers: Vec<crate::layers::SavedLayerRecord>,
    pub layers: Vec<crate::layers::LayerRecord>,
    pub kept: Vec<EffectParamsRecord>,
    pub kept_on_regions: Vec<RegionEffectParamsRecord>,
}

/// An effect with the settings it was started with, to keep: see
/// [`Settings::set_applied`].
pub(crate) struct Applied<'a> {
    pub effect: &'a str,
    /// What departs from the effect's defaults.
    pub values: serde_json::Map<String, serde_json::Value>,
    pub bindings: crate::runtime::Bindings,
}

impl Settings {
    /// The files chosen, as the catalog reads them.
    pub fn definition_choices(&self) -> crate::catalog::Choices {
        self.definitions
            .iter()
            .map(|c| ((c.vid, c.pid), c.file.clone()))
            .collect()
    }

    /// Chooses a file of yours for a device model; `None` goes back to the
    /// default, and the entry with it.
    pub fn choose_definition(&mut self, vid: u16, pid: u16, file: Option<&str>) {
        self.definitions.retain(|c| (c.vid, c.pid) != (vid, pid));
        if let Some(file) = file {
            self.definitions.push(DefinitionChoice {
                vid,
                pid,
                file: file.to_owned(),
            });
        }
    }

    /// The rules of the file, each with its own verdict — why the field stays raw
    /// JSON is said on it; see [`crate::automations::resolver::parse`].
    pub fn rules(&self) -> Vec<Result<crate::automations::resolver::Rule, String>> {
        crate::automations::resolver::parse(&self.rules)
    }

    /// The settings a file holds. A choice written with a text this version does
    /// not know is set apart instead of refusing the file: see [`Kept`]. A file
    /// without one is read exactly as its fields say.
    fn from_file(raw: &str) -> serde_json::Result<Self> {
        let refused = match serde_json::from_str(raw) {
            Ok(settings) => return Ok(settings),
            Err(e) => e,
        };
        let Ok(mut file) = serde_json::from_str::<serde_json::Value>(raw) else {
            return Err(refused);
        };

        let mut kept = BTreeMap::new();
        if let Some(preferences) = file
            .get_mut("preferences")
            .and_then(serde_json::Value::as_object_mut)
        {
            for (key, unknown) in [
                ("language", unknown_text::<LanguageSetting> as fn(&_) -> _),
                ("logLevel", unknown_text::<LogLevel>),
                ("theme", unknown_text::<Theme>),
            ] {
                if let Some(text) = preferences.get(key).and_then(unknown) {
                    preferences.shift_remove(key);
                    kept.insert(key, text);
                }
            }
        }
        let mut kept_states = Vec::new();
        if let Some(devices) = file
            .get_mut("devices")
            .and_then(serde_json::Value::as_array_mut)
        {
            for (i, device) in devices.iter_mut().enumerate() {
                let Some(state) = device.get_mut("state") else {
                    continue;
                };
                if let Some(text) = unknown_text::<DeviceState>(state) {
                    *state = serde_json::to_value(DeviceState::default())?;
                    kept_states.push((i, text));
                }
            }
        }
        if kept.is_empty() && kept_states.is_empty() {
            return Err(refused);
        }

        let mut settings: Self = serde_json::from_value(file)?;
        settings.preferences.kept = kept;
        for (i, text) in kept_states {
            settings.devices[i].kept_state = Some(text);
        }
        Ok(settings)
    }

    /// The text of the file, each kept choice back at its key: see [`Kept`].
    fn to_file(&self) -> serde_json::Result<String> {
        if self.preferences.kept.is_empty() && self.devices.iter().all(|d| d.kept_state.is_none()) {
            return serde_json::to_string_pretty(self);
        }
        let mut file = serde_json::to_value(self)?;
        for (key, text) in &self.preferences.kept {
            file["preferences"][*key] = text.clone().into();
        }
        for (i, device) in self.devices.iter().enumerate() {
            if let Some(text) = &device.kept_state {
                file["devices"][i]["state"] = text.clone().into();
            }
        }
        serde_json::to_string_pretty(&file)
    }

    /// Moves into [`Preferences`] what an earlier file carried at the root.
    ///
    /// What is already in place wins: a file written by this version is right
    /// against a legacy key a text editor may have left in it.
    fn absorb_legacy(&mut self) {
        // A level this version does not know is in place too.
        let chosen = self.preferences.kept.contains_key("logLevel");
        if let Some(legacy_level) = self.legacy_log_level.take().filter(|_| !chosen) {
            self.preferences.log_level.get_or_insert(legacy_level);
        }
        // A serial an earlier version wrote becomes its fingerprint, and the
        // next write leaves the serial out.
        for record in &mut self.devices {
            record.learn(None);
        }
    }

    /// Index of the entry describing this device, if there is one.
    ///
    /// Exact identity first — serial included, `None` included — then the
    /// tolerant rule of [`DeviceRecord::matches`]. The order matters: an entry
    /// without a serial must not decide in place of one that carries a serial,
    /// otherwise two units of the same model would be mixed up as soon as one of
    /// them had been adopted without a serial.
    fn position(&self, vid: u16, pid: u16, serial: Option<&str>) -> Option<usize> {
        self.devices
            .iter()
            .position(|r| {
                r.vid == vid
                    && r.pid == pid
                    && r.kept_fingerprint() == serial.map(crate::journal::fingerprint)
            })
            .or_else(|| {
                self.devices
                    .iter()
                    .position(|r| r.matches(vid, pid, serial))
            })
    }

    /// Decision kept for this device, or [`DeviceState::Detected`].
    pub fn device_state(&self, vid: u16, pid: u16, serial: Option<&str>) -> DeviceState {
        self.position(vid, pid, serial)
            .map(|i| self.devices[i].state)
            .unwrap_or_default()
    }

    /// Keeps a decision for this device.
    pub fn set_device_state(
        &mut self,
        vid: u16,
        pid: u16,
        serial: Option<&str>,
        state: DeviceState,
    ) {
        match self.position(vid, pid, serial) {
            Some(i) => {
                let record = &mut self.devices[i];
                record.state = state;
                record.kept_state = None;
                record.learn(serial);
            }
            None => self.devices.push(DeviceRecord {
                vid,
                pid,
                fingerprint: serial.map(crate::journal::fingerprint),
                legacy_serial: None,
                state,
                brightness: None,
                dimming: None,
                kept_state: None,
                unknown: serde_json::Map::new(),
            }),
        }
        self.prune();
    }

    /// Keeps what this device's brightness follows; `None` forgets it, and a
    /// device for which it was the only decision disappears, as with
    /// [`Self::set_brightness`].
    ///
    /// Returns true if something changed.
    pub fn set_dimming(
        &mut self,
        vid: u16,
        pid: u16,
        serial: Option<&str>,
        dimming: Option<Dimming>,
    ) -> bool {
        match self.position(vid, pid, serial) {
            Some(i) => {
                if self.devices[i].dimming == dimming {
                    return false;
                }
                self.devices[i].dimming = dimming;
                self.devices[i].learn(serial);
            }
            None => {
                let Some(dimming) = dimming else { return false };
                self.devices.push(DeviceRecord {
                    vid,
                    pid,
                    fingerprint: serial.map(crate::journal::fingerprint),
                    legacy_serial: None,
                    state: DeviceState::default(),
                    brightness: None,
                    dimming: Some(dimming),
                    kept_state: None,
                    unknown: serde_json::Map::new(),
                });
            }
        }
        self.prune();
        true
    }

    /// Every device's, and every region's of a split device, for the engine at
    /// startup: a device's under `None`, a region's under its id. The engine
    /// knows a device by model: of two units of one, the first entry holds. One
    /// edited by hand into a source nothing reads is left out, and said.
    pub fn dimmings(&self) -> crate::runtime::dimming::Dimmings {
        let devices = self.devices.iter().filter_map(|record| {
            let device = DeviceRef {
                vid: record.vid,
                pid: record.pid,
            };
            Some(((device, None), record.dimming.clone()?))
        });
        let regions = self.split_devices.iter().flat_map(|split| {
            let device = DeviceRef {
                vid: split.vid,
                pid: split.pid,
            };
            split
                .regions
                .iter()
                .filter_map(move |r| Some(((device, Some(r.region.clone())), r.dimming.clone()?)))
        });
        let mut all = std::collections::HashMap::new();
        for (key, dimming) in devices.chain(regions) {
            match dimming.checked() {
                Ok(dimming) => {
                    all.entry(key).or_insert(dimming);
                }
                Err(e) => tracing::warn!(
                    device = %key.0,
                    region = key.1.as_deref().unwrap_or_default(),
                    "stored brightness source ignored: {e}"
                ),
            }
        }
        all
    }

    /// What this model's brightness follows, as [`Self::dimmings`] reads it:
    /// the first entry that keeps one.
    fn device_dimming(&self, vid: u16, pid: u16) -> Option<Dimming> {
        self.devices
            .iter()
            .filter(|r| r.vid == vid && r.pid == pid)
            .find_map(|r| r.dimming.clone())
    }

    /// The brightness kept for this device, or [`DEFAULT_BRIGHTNESS`].
    pub fn brightness(&self, vid: u16, pid: u16, serial: Option<&str>) -> u8 {
        self.position(vid, pid, serial)
            .and_then(|i| self.devices[i].brightness)
            .unwrap_or(DEFAULT_BRIGHTNESS)
    }

    /// Keeps a brightness. [`DEFAULT_BRIGHTNESS`] **forgets** the entry.
    ///
    /// The counterpart of "restore the declared values" for effect parameters:
    /// pushing the slider all the way up must not write 255 to the file, it must
    /// remove the line. A device for which this was the only decision then
    /// disappears entirely — see [`DeviceRecord::is_inert`].
    ///
    /// Returns true if something changed, so the temporary file and its rename
    /// are skipped when there is nothing to write.
    pub fn set_brightness(&mut self, vid: u16, pid: u16, serial: Option<&str>, level: u8) -> bool {
        let kept = (level != DEFAULT_BRIGHTNESS).then_some(level);
        match self.position(vid, pid, serial) {
            Some(i) => {
                if self.devices[i].brightness == kept {
                    return false;
                }
                self.devices[i].brightness = kept;
                self.devices[i].learn(serial);
            }
            None => {
                // The default, on a device we keep nothing about: there is no
                // entry to create just to put nothing in it.
                let Some(level) = kept else { return false };
                self.devices.push(DeviceRecord {
                    vid,
                    pid,
                    fingerprint: serial.map(crate::journal::fingerprint),
                    legacy_serial: None,
                    state: DeviceState::default(),
                    brightness: Some(level),
                    dimming: None,
                    kept_state: None,
                    unknown: serde_json::Map::new(),
                });
            }
        }
        self.prune();
        true
    }

    /// Removes device entries that no longer keep anything.
    fn prune(&mut self) {
        self.devices.retain(|r| !r.is_inert());
    }

    /// The effect applied on this device, if there is one.
    pub fn active_effect(&self, vid: u16, pid: u16) -> Option<&str> {
        self.active_effects
            .iter()
            .find(|r| r.vid == vid && r.pid == pid)
            .map(|r| r.effect.as_str())
    }

    /// Keeps the applied effect, or forgets it with `None`.
    ///
    /// Returns true if something changed: starting the same effect twice on the
    /// same keyboard — which is what a double-click does — must not rewrite the
    /// file.
    pub fn set_active_effect(&mut self, vid: u16, pid: u16, effect: Option<&str>) -> bool {
        let position = self
            .active_effects
            .iter()
            .position(|r| r.vid == vid && r.pid == pid);

        match (position, effect) {
            (Some(i), None) => {
                self.active_effects.remove(i);
                true
            }
            (Some(i), Some(e)) if self.active_effects[i].effect == e => false,
            (Some(i), Some(e)) => {
                self.active_effects[i].effect = e.to_owned();
                true
            }
            (None, None) => false,
            (None, Some(e)) => {
                self.active_effects.push(ActiveEffectRecord {
                    vid,
                    pid,
                    effect: e.to_owned(),
                });
                true
            }
        }
    }

    /// The parameters kept for this effect on this device, if any.
    pub fn effect_params(
        &self,
        vid: u16,
        pid: u16,
        effect: &str,
    ) -> Option<&serde_json::Map<String, serde_json::Value>> {
        self.effect_params
            .iter()
            .find(|r| r.vid == vid && r.pid == pid && r.effect == effect)
            .map(|r| &r.values)
    }

    /// The parameters of an effect bound to a signal on a device; none when
    /// nothing is bound.
    pub fn effect_bindings(&self, vid: u16, pid: u16, effect: &str) -> crate::runtime::Bindings {
        self.effect_params
            .iter()
            .find(|r| r.vid == vid && r.pid == pid && r.effect == effect)
            .map(|r| r.bindings.clone())
            .unwrap_or_default()
    }

    /// Keeps parameters. An **empty** map erases them, and the entry with them
    /// when nothing is bound either.
    ///
    /// That is what makes "restore the declared values" a forget and not a copy:
    /// the effect then starts again from its manifest, including when a later
    /// version changes its defaults.
    pub fn set_effect_params(
        &mut self,
        vid: u16,
        pid: u16,
        effect: &str,
        values: serde_json::Map<String, serde_json::Value>,
    ) {
        let record = self.effect_record(vid, pid, effect);
        record.values = values;
        self.drop_empty_effect_records();
    }

    /// Keeps which parameters read a signal. Empty unbinds them all, and erases
    /// the entry when no value is kept either.
    pub fn set_effect_bindings(
        &mut self,
        vid: u16,
        pid: u16,
        effect: &str,
        bindings: crate::runtime::Bindings,
    ) {
        let record = self.effect_record(vid, pid, effect);
        record.bindings = bindings;
        self.drop_empty_effect_records();
    }

    fn effect_record(&mut self, vid: u16, pid: u16, effect: &str) -> &mut EffectParamsRecord {
        let position = self
            .effect_params
            .iter()
            .position(|r| r.vid == vid && r.pid == pid && r.effect == effect);
        let i = match position {
            Some(i) => i,
            None => {
                self.effect_params.push(EffectParamsRecord {
                    vid,
                    pid,
                    effect: effect.to_owned(),
                    values: serde_json::Map::new(),
                    bindings: crate::runtime::Bindings::new(),
                });
                self.effect_params.len() - 1
            }
        };
        &mut self.effect_params[i]
    }

    /// Same economy as the rest of the file: an entry holding nothing goes.
    fn drop_empty_effect_records(&mut self) {
        self.effect_params
            .retain(|r| !r.values.is_empty() || !r.bindings.is_empty());
    }

    // ------------------------------------------------------------ regions

    /// This model's entry while the file says it is split. The device is split
    /// only if its definition declares regions too: see `crate::split`.
    pub fn split(&self, vid: u16, pid: u16) -> Option<&SplitDeviceRecord> {
        self.split_devices
            .iter()
            .find(|s| s.vid == vid && s.pid == pid)
    }

    fn split_mut(&mut self, vid: u16, pid: u16) -> Option<&mut SplitDeviceRecord> {
        self.split_devices
            .iter_mut()
            .find(|s| s.vid == vid && s.pid == pid)
    }

    /// Splits this model into `regions`, or makes it whole again.
    ///
    /// Splitting changes how the device is driven, not what it shows: every
    /// region gets the device's applied effect, a copy of the device's settings
    /// for it, and what the device's brightness follows. Making it whole forgets
    /// what the regions kept, so splitting again starts from the device's
    /// effect. Neither touches the device's own records: they are what it goes
    /// back to (`docs/design/regions.md` §2, §8).
    ///
    /// Returns true if something changed.
    pub fn set_split(&mut self, vid: u16, pid: u16, regions: Option<&[&str]>) -> bool {
        let Some(regions) = regions else {
            let before = self.split_devices.len();
            self.split_devices.retain(|s| (s.vid, s.pid) != (vid, pid));
            // The regions' stacks go with the rest of their records
            // (`docs/design/composition.md` §3.11).
            let stacks = self.forget_region_stacks(vid, pid);
            return self.split_devices.len() != before || stacks;
        };
        if self.split(vid, pid).is_some() {
            return false;
        }
        let effect = self.active_effect(vid, pid).map(str::to_owned);
        let dimming = self.device_dimming(vid, pid);
        let kept = effect.as_deref().and_then(|effect| {
            self.effect_params
                .iter()
                .find(|r| r.vid == vid && r.pid == pid && r.effect == effect)
        });
        let mut split = SplitDeviceRecord {
            vid,
            pid,
            regions: Vec::new(),
            effect_params: Vec::new(),
        };
        for region in regions {
            split.regions.push(RegionRecord {
                region: (*region).to_owned(),
                effect: effect.clone(),
                dimming: dimming.clone(),
            });
            if let Some(kept) = kept {
                split.effect_params.push(RegionEffectParamsRecord {
                    region: (*region).to_owned(),
                    effect: kept.effect.clone(),
                    values: kept.values.clone(),
                    bindings: kept.bindings.clone(),
                });
            }
        }
        split.drop_empty();
        self.split_devices.push(split);
        true
    }

    fn region_record(&self, vid: u16, pid: u16, region: &str) -> Option<&RegionRecord> {
        self.split(vid, pid)?
            .regions
            .iter()
            .find(|r| r.region == region)
    }

    /// The effect applied on this region, if there is one.
    pub fn region_effect(&self, vid: u16, pid: u16, region: &str) -> Option<&str> {
        self.region_record(vid, pid, region)?.effect.as_deref()
    }

    /// What this region's brightness follows, if anything.
    pub fn region_dimming(&self, vid: u16, pid: u16, region: &str) -> Option<&Dimming> {
        self.region_record(vid, pid, region)?.dimming.as_ref()
    }

    /// Keeps the effect applied on a region, or forgets it with `None`. Nothing
    /// happens on a model the file does not split: an entry made here would
    /// split it.
    ///
    /// Returns true if something changed.
    pub fn set_region_effect(
        &mut self,
        vid: u16,
        pid: u16,
        region: &str,
        effect: Option<&str>,
    ) -> bool {
        let Some(split) = self.split_mut(vid, pid) else {
            return false;
        };
        let changed = split.region_mut(region).effect.as_deref() != effect;
        split.region_mut(region).effect = effect.map(str::to_owned);
        split.drop_empty();
        changed
    }

    /// Keeps what a region's brightness follows, `None` forgetting it, as
    /// [`Self::set_region_effect`] keeps its effect.
    pub fn set_region_dimming(
        &mut self,
        vid: u16,
        pid: u16,
        region: &str,
        dimming: Option<Dimming>,
    ) -> bool {
        let Some(split) = self.split_mut(vid, pid) else {
            return false;
        };
        let changed = split.region_mut(region).dimming != dimming;
        split.region_mut(region).dimming = dimming;
        split.drop_empty();
        changed
    }

    fn region_params_record(
        &self,
        vid: u16,
        pid: u16,
        region: &str,
        effect: &str,
    ) -> Option<&RegionEffectParamsRecord> {
        self.split(vid, pid)?
            .effect_params
            .iter()
            .find(|r| r.region == region && r.effect == effect)
    }

    /// The parameters kept for this effect on this region, if any.
    pub fn region_effect_params(
        &self,
        vid: u16,
        pid: u16,
        region: &str,
        effect: &str,
    ) -> Option<&serde_json::Map<String, serde_json::Value>> {
        self.region_params_record(vid, pid, region, effect)
            .map(|r| &r.values)
    }

    /// The parameters of an effect bound to a live value on a region.
    pub fn region_effect_bindings(
        &self,
        vid: u16,
        pid: u16,
        region: &str,
        effect: &str,
    ) -> crate::runtime::Bindings {
        self.region_params_record(vid, pid, region, effect)
            .map(|r| r.bindings.clone())
            .unwrap_or_default()
    }

    /// Keeps an effect's parameters on a region, as [`Self::set_effect_params`]
    /// does on a device: empty erases them.
    pub fn set_region_effect_params(
        &mut self,
        vid: u16,
        pid: u16,
        region: &str,
        effect: &str,
        values: serde_json::Map<String, serde_json::Value>,
    ) {
        if let Some(split) = self.split_mut(vid, pid) {
            split.params_mut(region, effect).values = values;
            split.drop_empty();
        }
    }

    /// Keeps which parameters of an effect read a live value on a region.
    pub fn set_region_effect_bindings(
        &mut self,
        vid: u16,
        pid: u16,
        region: &str,
        effect: &str,
        bindings: crate::runtime::Bindings,
    ) {
        if let Some(split) = self.split_mut(vid, pid) {
            split.params_mut(region, effect).bindings = bindings;
            split.drop_empty();
        }
    }

    /// Forgets an effect: its parameters, its presets, and where it is applied.
    /// A scene keeps naming it, and works again once an effect has its name
    /// (`docs/design/scenes.md` §5).
    ///
    /// Called when the effect is deleted. Without it, its parameters would stay
    /// in `settings.json` for an id nothing designates any more, and the file
    /// would only grow.
    ///
    /// # Why where it is applied goes too, and not only the parameters
    ///
    /// This is the trap issue #48 had pointed out and that #64 settles here:
    /// `delete_effect` left a **dangling id**. As long as the field was dead, the
    /// question did not arise; now that `activeEffects` is written, it does, and
    /// the two possible answers do not cost the same:
    ///
    /// - **purge on delete** — chosen: outside the scenes, the file holds no id
    ///   the library does not know, and that can be checked without running
    ///   anything;
    /// - silently fall back at startup — rejected *as the only measure*: a silent
    ///   failure at launch is exactly the kind of breakage that costs a debugging
    ///   run, and the id would survive as many startups as you like.
    ///
    /// The fallback is still needed as a **second** barrier — an effect directory
    /// removed by hand does not go through here — but it is no longer the only
    /// one.
    ///
    /// Returns true if something was removed, so the file is not rewritten when
    /// there is nothing to change in it.
    pub fn forget_effect(&mut self, effect: &str) -> bool {
        let before = self.clone();
        self.effect_params.retain(|r| r.effect != effect);
        self.active_effects.retain(|r| r.effect != effect);
        // A region's too: the split stays, the region runs nothing.
        for split in &mut self.split_devices {
            split.effect_params.retain(|r| r.effect != effect);
            for region in &mut split.regions {
                if region.effect.as_deref() == Some(effect) {
                    region.effect = None;
                }
            }
            split.drop_empty();
        }
        // Its presets too: named settings for an effect nothing holds any more
        // (`docs/design/presets.md` §6).
        self.presets.retain(|p| p.effect != effect);
        // Its layers and saved layers, as its presets.
        self.forget_effect_layers(effect);
        *self != before
    }

    /// Moves every reference to an effect to its new name.
    ///
    /// Returns true if something changed, so the file is not rewritten when there
    /// is nothing to change in it.
    pub fn rename_effect(&mut self, from: &str, to: &str) -> bool {
        let renames = BTreeMap::from([(from.to_owned(), to.to_owned())]);
        let before = self.clone();
        self.rename_effects(&renames);
        *self != before
    }

    /// Whether an effect of this id would light something on its own: applied on
    /// a device or a region, in a device's layers, or what a rule shows. The
    /// name in any case, as the folder reads it.
    fn lights_up(&self, id: &str) -> bool {
        let wanted = id.to_lowercase();
        !self
            .uses(|effect| effect.to_lowercase() == wanted)
            .is_empty()
    }

    /// Where the effects `named` picks are used: applied on a device or a
    /// region, in a device's layers, and what a rule shows or draws. A rule is
    /// read as the file has it, one this version cannot run included.
    pub(crate) fn uses(&self, named: impl Fn(&str) -> bool) -> Vec<EffectUse> {
        let device = |vid, pid| crate::DeviceRef { vid, pid };
        let applied = self.active_effects.iter().filter(|r| named(&r.effect));
        let applied = applied.map(|r| EffectUse::Device {
            device: device(r.vid, r.pid),
        });
        let regions = self.split_devices.iter().flat_map(|split| {
            let on = split.regions.iter();
            on.filter(|r| r.effect.as_deref().is_some_and(&named))
                .map(|r| EffectUse::Region {
                    device: device(split.vid, split.pid),
                    region: r.region.clone(),
                })
        });
        let layers = self.layers.iter().flat_map(|stack| {
            let drawn = stack.stack.iter().filter(|l| named(&l.spec.effect));
            drawn.map(|_| EffectUse::Layer {
                device: device(stack.vid, stack.pid),
                region: stack.region.clone(),
            })
        });
        let rules = self.rules.iter().flat_map(|rule| {
            let parts = [("show", false), ("layer", true)].into_iter();
            parts
                .filter(|(part, _)| rule[*part]["effect"].as_str().is_some_and(&named))
                .map(|(_, over)| EffectUse::Rule {
                    name: rule["name"].as_str().unwrap_or_default().to_owned(),
                    over,
                })
        });
        applied.chain(regions).chain(layers).chain(rules).collect()
    }

    /// What [`Self::forget_effect`] would take with this effect, besides where
    /// it is applied.
    pub(crate) fn belongings(&self, effect: &str) -> Belongings {
        let layers = self.layers.iter().flat_map(|s| &s.stack);
        let regions = self.split_devices.iter().flat_map(|s| &s.effect_params);
        Belongings {
            presets: self.presets_of(effect),
            saved_layers: self
                .saved_layers
                .iter()
                .filter(|l| l.spec.effect == effect)
                .cloned()
                .collect(),
            layers: layers
                .filter(|l| l.spec.effect == effect)
                .cloned()
                .collect(),
            kept: self
                .effect_params
                .iter()
                .filter(|r| r.effect == effect)
                .cloned()
                .collect(),
            kept_on_regions: regions.filter(|r| r.effect == effect).cloned().collect(),
        }
    }

    /// The effect applied on a device, or on its `region`.
    pub(crate) fn applied(&self, vid: u16, pid: u16, region: Option<&str>) -> Option<&str> {
        match region {
            None => self.active_effect(vid, pid),
            Some(region) => self.region_effect(vid, pid, region),
        }
    }

    /// The values and bindings kept for an effect on a device, or on its
    /// `region`.
    pub(crate) fn kept(
        &self,
        vid: u16,
        pid: u16,
        region: Option<&str>,
        effect: &str,
    ) -> (
        Option<&serde_json::Map<String, serde_json::Value>>,
        crate::runtime::Bindings,
    ) {
        match region {
            None => (
                self.effect_params(vid, pid, effect),
                self.effect_bindings(vid, pid, effect),
            ),
            Some(region) => (
                self.region_effect_params(vid, pid, region, effect),
                self.region_effect_bindings(vid, pid, region, effect),
            ),
        }
    }

    /// Keeps an effect as the one applied on a device, or on its `region`, with
    /// the values and bindings it was started with there; `None` forgets which
    /// one is applied, and keeps the settings, as *Stop* does.
    ///
    /// Returns true if something changed.
    pub(crate) fn set_applied(
        &mut self,
        vid: u16,
        pid: u16,
        region: Option<&str>,
        effect: Option<Applied<'_>>,
    ) -> bool {
        let before = self.clone();
        let id = effect.as_ref().map(|e| e.effect);
        match region {
            None => self.set_active_effect(vid, pid, id),
            Some(region) => self.set_region_effect(vid, pid, region, id),
        };
        if let Some(Applied {
            effect,
            values,
            bindings,
        }) = effect
        {
            match region {
                None => {
                    self.set_effect_params(vid, pid, effect, values);
                    self.set_effect_bindings(vid, pid, effect, bindings);
                }
                Some(region) => {
                    self.set_region_effect_params(vid, pid, region, effect, values);
                    self.set_region_effect_bindings(vid, pid, region, effect, bindings);
                }
            }
        }
        *self != before
    }

    /// Every effect this file refers to, once each.
    fn effect_references(&self) -> Vec<String> {
        let regions = self.split_devices.iter().flat_map(|split| {
            let applied = split.regions.iter().filter_map(|r| r.effect.as_deref());
            applied.chain(split.effect_params.iter().map(|r| r.effect.as_str()))
        });
        let scenes = self.scene_effects();
        let references: BTreeSet<&str> = self
            .active_effects
            .iter()
            .map(|r| r.effect.as_str())
            .chain(self.effect_params.iter().map(|r| r.effect.as_str()))
            .chain(regions)
            .chain(self.presets.iter().map(|p| p.effect.as_str()))
            .chain(self.layer_effects())
            .chain(scenes.iter().map(String::as_str))
            .collect();
        references.into_iter().map(str::to_owned).collect()
    }

    /// Rewrites every effect reference found in `renames`.
    ///
    /// A reference that is not in the table stays as it is: it names an effect
    /// that is not there, which the startup fallback already copes with, and
    /// guessing what it meant would be worse.
    fn rename_effects(&mut self, renames: &BTreeMap<String, String>) {
        let regions = self.split_devices.iter_mut().flat_map(|split| {
            let applied = split.regions.iter_mut().filter_map(|r| r.effect.as_mut());
            applied.chain(split.effect_params.iter_mut().map(|r| &mut r.effect))
        });
        for effect in self
            .active_effects
            .iter_mut()
            .map(|r| &mut r.effect)
            .chain(self.effect_params.iter_mut().map(|r| &mut r.effect))
            .chain(regions)
            .chain(self.presets.iter_mut().map(|p| &mut p.effect))
        {
            if let Some(name) = renames.get(effect.as_str()) {
                effect.clone_from(name);
            }
        }
        for effect in self.layer_effects_mut() {
            if let Some(name) = renames.get(effect.as_str()) {
                effect.clone_from(name);
            }
        }
        self.rename_scene_effects(renames);
        // Read as [`Self::lights_up`] does: a rule stays as the file has it.
        for rule in &mut self.rules {
            for part in ["show", "layer"] {
                let effect = rule.get_mut(part).and_then(|p| p.get_mut("effect"));
                if let Some(effect) = effect {
                    if let Some(name) = effect.as_str().and_then(|e| renames.get(e)) {
                        *effect = name.as_str().into();
                    }
                }
            }
        }
        self.number_twin_presets();
    }
}

/// The values an effect must start with: what it **declares**, overridden by
/// what was **kept** for this device.
///
/// # Why this computation exists in Rust
///
/// The window already does it, in two pieces — `startingParams` for the manifest
/// defaults, `merge` for the override. But the tray icon starts an effect **with
/// no window**: it cannot borrow anything from the TypeScript, and starting an
/// effect with an empty parameter object would not give the same lighting as the
/// same click made from the gallery. See [`crate::tray`].
///
/// Both implementations of the rule must therefore stay in agreement. What they
/// say, and it is the only thing to remember: **limited to declared
/// parameters**. A value kept for a parameter the effect no longer has
/// disappears on its own, instead of travelling indefinitely to a loop that no
/// longer reads it — and a declared parameter with no kept value takes its
/// default, never nothing.
///
/// A manifest parameter that declares no `default` is left out: `params` is raw
/// JSON the Rust side does not interpret (see [`Manifest::params`]), and
/// inventing a value for a kind of parameter we do not know would be worse than
/// letting the effect apply its own.
pub(crate) fn starting_params(
    manifest: &Manifest,
    stored: Option<&serde_json::Map<String, serde_json::Value>>,
) -> serde_json::Map<String, serde_json::Value> {
    let mut out = serde_json::Map::new();
    for (id, spec) in &manifest.params {
        if let Some(default_value) = spec.get("default") {
            out.insert(id.clone(), default_value.clone());
        }
    }
    if let Some(stored) = stored {
        for (id, value) in stored {
            // Only what the manifest still declares: the same limit as on the
            // window side, and it is what makes an orphaned value disappear.
            if manifest.params.contains_key(id) {
                out.insert(id.clone(), value.clone());
            }
        }
    }
    out
}

// ---------------------------------------------------------------- names

/// Longest effect name, in characters.
pub(crate) const MAX_NAME_LEN: usize = 64;

/// Characters no Windows file name may hold. Refused on every system, so that a
/// folder copied between machines means the same thing.
pub(crate) const FORBIDDEN_CHARS: &[char] = &['<', '>', ':', '"', '/', '\\', '|', '?', '*'];

/// True if Windows reserves this name as a device: `CON`, and `CON.txt` alike.
pub(crate) fn is_reserved(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).trim_end();
    RESERVED_NAMES.contains(&stem.to_ascii_lowercase().as_str())
}

/// Checks that `name` can be an effect's name, and so its file name.
///
/// The rules are those of Windows, applied everywhere. `:` is among the refused
/// characters, which is what lets the tray menu use it as a separator.
pub(crate) fn validate_name(name: &str) -> CmdResult<()> {
    if name.is_empty() {
        return Err(Failure::new("nameEmpty"));
    }
    if name.chars().count() > MAX_NAME_LEN {
        return Err(Failure::new("nameTooLong").with("max", MAX_NAME_LEN));
    }
    if name
        .chars()
        .any(|c| c.is_control() || FORBIDDEN_CHARS.contains(&c))
    {
        let characters: Vec<String> = FORBIDDEN_CHARS.iter().map(char::to_string).collect();
        return Err(Failure::new("nameForbiddenCharacter")
            .with("name", name)
            .with("characters", characters.join(" ")));
    }
    if name.starts_with([' ', '.']) || name.ends_with([' ', '.']) {
        return Err(Failure::new("nameEdges").with("name", name));
    }
    if is_reserved(name) {
        return Err(Failure::new("nameReserved").with("name", name));
    }
    Ok(())
}

/// Where an effect's file lives. See `docs/design/effects-sources.md`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Source {
    /// `app_data_dir()/effects/`: the effects Candeo ships, seeded and updated
    /// by it.
    Shipped,
    /// `Documents/candeo/effects/`: the effects people write, duplicate or drop
    /// in. Outside `AppData`, so a packaged build neither hides nor removes them.
    User,
}

impl Source {
    const ALL: [Source; 2] = [Source::Shipped, Source::User];

    fn prefix(self) -> &'static str {
        match self {
            Self::Shipped => "shipped",
            Self::User => "user",
        }
    }
}

/// An effect's key, written `<source>:<name>`: `shipped:Breathing`, `user:Rain`.
///
/// What refers to an effect holds it: `settings.json`, the engine, the tray menu,
/// editor drafts. Relative to its source's folder, never an absolute path: a
/// path carries the user name into logs and settings, and breaks when the folder
/// moves. Unambiguous, since names exclude `:`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct EffectKey {
    pub source: Source,
    pub name: String,
}

impl EffectKey {
    pub fn shipped(name: &str) -> Self {
        Self {
            source: Source::Shipped,
            name: name.to_owned(),
        }
    }

    pub fn user(name: &str) -> Self {
        Self {
            source: Source::User,
            name: name.to_owned(),
        }
    }

    /// What names an effect whose **settings** may be kept.
    ///
    /// Not every effect is a file. A firmware effect is run by the device, has no
    /// source, no folder and no [`Source`] — and it still has settings, a colour
    /// among them, kept per device like any other. Giving it a source would mean
    /// answering "which folder does it live in?" about something that lives in a
    /// keyboard.
    ///
    /// The id is nonetheless checked: a rule and the effects table already carry
    /// these, and an id nobody recognises must not open a line in `settings.json`.
    pub fn settings_of(effect: &str) -> CmdResult<()> {
        if effect.starts_with("hardware:") {
            return validate_name(effect.trim_start_matches("hardware:"));
        }
        EffectKey::parse(effect).map(|_| ())
    }

    /// The key a string holds, refused like a name that designates nothing.
    pub fn parse(key: &str) -> CmdResult<Self> {
        let not_found = || Failure::new("effectNotFound").with("name", key);
        let (prefix, name) = key.split_once(':').ok_or_else(not_found)?;
        let source = Source::ALL
            .into_iter()
            .find(|s| s.prefix() == prefix)
            .ok_or_else(not_found)?;
        validate_name(name)?;
        Ok(Self {
            source,
            name: name.to_owned(),
        })
    }
}

impl std::fmt::Display for EffectKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}", self.source.prefix(), self.name)
    }
}

/// A valid name made out of any text: forbidden characters become `-`, the ends
/// are trimmed, the length is capped.
///
/// Only for the migration of the directory layout, whose names were free text.
/// A name typed in the application is refused with a reason instead: silently
/// changing what someone just typed would be worse than saying no.
fn sanitize_name(wanted: &str) -> String {
    let replaced: String = wanted
        .chars()
        .filter(|c| !c.is_control())
        .map(|c| if FORBIDDEN_CHARS.contains(&c) { '-' } else { c })
        .collect();
    let trimmed: String = replaced
        .trim_matches([' ', '.'])
        .chars()
        .take(MAX_NAME_LEN - " effect".len())
        .collect();
    let name = trimmed.trim_end_matches([' ', '.']);

    if name.is_empty() {
        "Effect".into()
    } else if is_reserved(name) {
        format!("{name} effect")
    } else {
        name.to_owned()
    }
}

/// `base`, or `base (2)`, `base (3)`… — the first one `taken` does not hold.
///
/// `taken` holds lowercased names: two names differing only by case are the
/// same file on Windows.
pub(crate) fn free_name(base: &str, taken: &BTreeSet<String>) -> String {
    if !taken.contains(&base.to_lowercase()) {
        return base.to_owned();
    }
    (2..)
        .map(|n| {
            let suffix = format!(" ({n})");
            let stem: String = base
                .chars()
                .take(MAX_NAME_LEN - suffix.chars().count())
                .collect();
            format!("{}{suffix}", stem.trim_end_matches([' ', '.']))
        })
        .find(|candidate| !taken.contains(&candidate.to_lowercase()))
        .expect("an unbounded range always has a free name")
}

/// SHA-256 of a source, in lowercase hexadecimal.
pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

// ---------------------------------------------------------------- storage

/// The shape of what a cache record holds. A record of an older shape is
/// compiled again from its file at startup ([`Store::recompile_cache`]),
/// without the window, which a launch at login does not build.
///
/// - 1: an effect's settings in the order it declares them (#177); before,
///   sorted by key.
/// - 2: whether it reads signals (#108).
/// - 3: whether it reads the sound playing (#107).
/// - 4: the game it is for.
/// - 5: the lights it makes sense on, and what it requires.
/// - 6: whether it reads what the computer is doing.
/// - 7: JavaScript compiled by Oxc, in Rust (#381); before, by the window's
///   TypeScript. Both give the same frames (`runtime::equivalence`), but one
///   compiler for every record is what keeps an effect from running from an
///   old record while a new save of it would be refused.
const CACHE_FORMAT: u32 = 7;

/// What compiling an effect produced, for one version of its file.
///
/// Written to the cache folder, next to nothing the user edits: it can be deleted
/// at any time and is rebuilt at the next Refresh.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
struct CacheRecord {
    /// [`CACHE_FORMAT`] when it was written; 0 for a record from before.
    #[serde(default)]
    format: u32,
    /// SHA-256 of the source it was compiled from. A record whose hash differs
    /// from the file's describes another version, and is ignored.
    hash: String,
    js: String,
    #[serde(default = "empty_text")]
    description: serde_json::Value,
    #[serde(default)]
    params: serde_json::Map<String, serde_json::Value>,
    #[serde(default)]
    api_version: u32,
    #[serde(default)]
    reads_keys: bool,
    /// Defaulted, so a cache written before the clock input reads back.
    #[serde(default)]
    reads_clock: bool,
    #[serde(default)]
    reads_signals: bool,
    #[serde(default)]
    reads_audio: bool,
    #[serde(default)]
    reads_system: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    game: Option<String>,
    #[serde(default = "keys_only")]
    kinds: Vec<String>,
    #[serde(default)]
    requires: Vec<String>,
    #[serde(default)]
    swatch: Swatch,
    /// Why the module does not load, when it does not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

/// Disk access to effects, their cache and settings.
///
/// The base paths come from outside: nothing here knows about Tauri, which makes
/// the whole thing testable in a temporary directory.
pub struct Store {
    shipped_dir: PathBuf,
    user_dir: PathBuf,
    cache_dir: PathBuf,
    settings_file: PathBuf,
}

impl Store {
    /// `data_dir` holds the shipped effects, `user_dir` is the user's effects
    /// folder itself, `config_dir` holds the configuration, `cache_dir` what can
    /// be rebuilt.
    pub fn new(data_dir: &Path, user_dir: &Path, config_dir: &Path, cache_dir: &Path) -> Self {
        Self {
            shipped_dir: data_dir.join("effects"),
            user_dir: user_dir.to_owned(),
            cache_dir: cache_dir.join("effects"),
            settings_file: config_dir.join("settings.json"),
        }
    }

    fn dir(&self, source: Source) -> &Path {
        match source {
            Source::Shipped => &self.shipped_dir,
            Source::User => &self.user_dir,
        }
    }

    fn source_path(&self, key: &EffectKey) -> PathBuf {
        self.dir(key.source)
            .join(format!("{}.{SOURCE_EXTENSION}", key.name))
    }

    /// One cache tree per source: a shipped and a user effect may share a name.
    fn cache_path(&self, key: &EffectKey) -> PathBuf {
        self.cache_dir
            .join(key.source.prefix())
            .join(format!("{}.json", key.name))
    }

    /// The effect names in a source's folder, in a stable order.
    ///
    /// A file whose name the application would refuse is skipped rather than
    /// failing the whole list: a library of twenty effects must not disappear
    /// because of one foreign file.
    fn names(&self, source: Source) -> CmdResult<Vec<String>> {
        let dir = self.dir(source);
        // Missing folder: first launch, no effect written. This is not an error.
        let entries = match fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => {
                return Err(Failure::unexpected(format!(
                    "cannot read {}: {e}",
                    crate::paths::shown(dir)
                )))
            }
        };

        let mut names = Vec::new();
        for entry in entries {
            let entry = entry
                .map_err(|e| Failure::unexpected(format!("library listing interrupted: {e}")))?;
            let path = entry.path();
            let is_source = path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e == SOURCE_EXTENSION);
            if !is_source || !path.is_file() {
                continue;
            }
            let Some(name) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            if validate_name(name).is_err() {
                continue;
            }
            names.push(name.to_owned());
        }

        // Stable order: the file system guarantees none, and a gallery that
        // reorders itself on every opening is unreadable.
        names.sort_by(|a, b| a.to_lowercase().cmp(&b.to_lowercase()).then(a.cmp(b)));
        // Two names differing only by case can sit side by side on Linux. They
        // would be one file on Windows, and one library key is all the rest of
        // the application can tell apart: the first stays.
        names.dedup_by(|next, kept| next.to_lowercase() == kept.to_lowercase());
        Ok(names)
    }

    /// The name as it is on disk in a source's folder, for a name given in any
    /// case.
    fn existing(&self, source: Source, name: &str) -> CmdResult<Option<String>> {
        let wanted = name.to_lowercase();
        Ok(self
            .names(source)?
            .into_iter()
            .find(|n| n.to_lowercase() == wanted))
    }

    /// Fails unless an effect has exactly this key.
    fn require(&self, key: &EffectKey) -> CmdResult<()> {
        validate_name(&key.name)?;
        match self.existing(key.source, &key.name)? {
            Some(existing) if existing == key.name => Ok(()),
            _ => Err(Failure::new("effectNotFound").with("name", &key.name)),
        }
    }

    /// What tells a version of each effect's file from another, without reading
    /// any: its size and when it was written.
    pub(crate) fn effect_files(&self) -> CmdResult<BTreeMap<EffectKey, (u64, SystemTime)>> {
        let mut files = BTreeMap::new();
        for source in Source::ALL {
            for name in self.names(source)? {
                let key = EffectKey { source, name };
                match fs::metadata(self.source_path(&key))
                    .and_then(|m| Ok((m.len(), m.modified()?)))
                {
                    Ok(read) => {
                        files.insert(key, read);
                    }
                    // Deleted since it was listed.
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => return Err(Failure::unexpected(format!("cannot read “{key}”: {e}"))),
                }
            }
        }
        Ok(files)
    }

    fn read_cache(&self, key: &EffectKey) -> Option<CacheRecord> {
        fs::read_to_string(self.cache_path(key))
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
    }

    /// The library: every file of both sources, with its state.
    ///
    /// Listing reads files and hashes them, and runs nothing: whatever has to run
    /// happened in [`Self::compile_effect`].
    pub fn list_effects(&self) -> CmdResult<Vec<EffectEntry>> {
        let shipped = self.shipped_records();
        let mut effects = Vec::new();
        for source in Source::ALL {
            for name in self.names(source)? {
                // A file Candeo did not put in the shipped folder is not a
                // built-in: the next startup moves it to the user's folder
                // ([`Self::migrate_sources`]).
                if source == Source::Shipped && !matches!(shipped.get(&name), Some(Some(_))) {
                    continue;
                }
                // A file that cannot be read right now — locked by an editor,
                // say — is skipped for this listing rather than failing all of it.
                effects.extend(self.entry(EffectKey { source, name }, &shipped));
            }
        }
        Ok(effects)
    }

    /// The person's effects, with what each file holds. Where
    /// [`Self::list_effects`] goes without a file it cannot read now, this
    /// fails: a backup that lacks one must not pass for whole.
    pub(crate) fn own_sources(&self) -> CmdResult<Vec<(String, Vec<u8>)>> {
        self.names(Source::User)
            .map_err(|e| {
                tracing::warn!("effects folder not read for the export: {e}");
                Failure::new("configurationEffectsUnreadable")
            })?
            .into_iter()
            .filter_map(|name| {
                let read = fs::read(self.source_path(&EffectKey::user(&name)));
                match read {
                    Ok(bytes) => Some(Ok((name, bytes))),
                    // Deleted since it was listed.
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                    Err(e) => {
                        // The kind alone: an error's text can hold a path.
                        tracing::warn!(kind = ?e.kind(), effect = name, "effect not read for the export");
                        Some(Err(
                            Failure::new("configurationEffectUnreadable").with("name", name)
                        ))
                    }
                }
            })
            .collect()
    }

    /// One effect ready to run, as [`Self::list_effects`] gives it, without
    /// reading the others: `effectNotFound` when the library has none of this
    /// key, `effectNotCompiled` while what it declares is not known, another
    /// error when its file cannot be read right now.
    pub fn effect(&self, key: &EffectKey) -> CmdResult<EffectEntry> {
        self.require(key)?;
        let shipped = self.shipped_records();
        if key.source == Source::Shipped && !matches!(shipped.get(&key.name), Some(Some(_))) {
            return Err(Failure::new("effectNotFound").with("name", &key.name));
        }
        let entry = self
            .entry(key.clone(), &shipped)
            .map_err(|e| Failure::unexpected(format!("cannot read “{key}”: {e}")))?;
        if entry.state == EffectState::Stale {
            return Err(Failure::new("effectNotCompiled").with("name", &key.name));
        }
        Ok(entry)
    }

    fn entry(
        &self,
        key: EffectKey,
        shipped: &BTreeMap<String, Option<String>>,
    ) -> std::io::Result<EffectEntry> {
        let hash = sha256_hex(&fs::read(self.source_path(&key))?);
        let record = self.read_cache(&key).filter(|r| r.hash == hash);
        Ok(library_entry(key, hash, record, shipped))
    }

    /// An effect's source, to open it in the editor.
    pub fn effect_source(&self, key: &EffectKey) -> CmdResult<String> {
        self.require(key)?;
        read(&self.source_path(key))
    }

    /// Writes an effect's source and returns its hash.
    ///
    /// `create` says which of the two gestures this is, so that neither can do
    /// the other's job by accident: creating never overwrites an effect that
    /// exists under that name in any case, and saving again never creates one.
    ///
    /// Written through a temporary file and a rename: a Refresh reading the
    /// folder at that instant must never compile half a file.
    ///
    /// Only the user's effects are written: a built-in is not saved over, see
    /// [`Store::restore_shipped`] for why, and nothing is created among them.
    pub fn save_effect_source(
        &self,
        key: &EffectKey,
        source: &str,
        create: bool,
    ) -> CmdResult<String> {
        validate_name(&key.name)?;
        if key.source == Source::Shipped {
            return Err(Failure::new("builtinNotSaved").with("name", &key.name));
        }
        match (self.existing(Source::User, &key.name)?, create) {
            (Some(existing), true) => {
                return Err(Failure::new("effectExists").with("name", existing));
            }
            (Some(existing), false) if existing == key.name => {}
            (_, false) => return Err(Failure::new("effectNotFound").with("name", &key.name)),
            // A file the library does not list, `Tide.TS` say, is still one:
            // writing would replace it where the system ignores case.
            (None, true) if self.source_path(key).exists() => {
                return Err(Failure::new("effectExists").with("name", &key.name));
            }
            (None, true) => {}
        }
        create_dir(&self.user_dir)?;
        write_atomically(&self.source_path(key), source)?;
        Ok(sha256_hex(source.as_bytes()))
    }

    /// An effect's file, as bytes: what a gesture replacing or deleting it
    /// compares with what it showed.
    pub(crate) fn effect_bytes(&self, key: &EffectKey) -> CmdResult<Vec<u8>> {
        self.require(key)?;
        fs::read(self.source_path(key))
            .map_err(|e| Failure::unexpected(format!("cannot read “{key}”: {e}")))
    }

    /// Fails unless the effect's file holds `expected`: whoever asks read that
    /// version, and would act on another without having seen it.
    pub(crate) fn expect_source(&self, key: &EffectKey, expected: &str) -> CmdResult<()> {
        if self.effect_bytes(key)? == expected.as_bytes() {
            Ok(())
        } else {
            Err(Failure::new("effectFileChanged").with("name", &key.name))
        }
    }

    /// Writes an effect's source over the version `expected`, and returns its
    /// hash: a file changed since, by an assistant or outside Candeo, is not
    /// written over unseen (`docs/design/mcp-server.md` §3.2).
    pub(crate) fn replace_effect_source(
        &self,
        key: &EffectKey,
        source: &str,
        expected: &str,
    ) -> CmdResult<String> {
        self.expect_source(key, expected)?;
        self.save_effect_source(key, source, false)
    }

    /// Whether `effect` is one of the person's and its file is gone. A slider's
    /// late write for it would bring back what deleting it forgot, for the next
    /// effect of that name to inherit.
    fn gone(&self, effect: &str) -> bool {
        EffectKey::parse(effect)
            .is_ok_and(|key| key.source == Source::User && !self.source_path(&key).exists())
    }

    /// Keeps an effect's parameters on a device, or on its `region`. Nothing is
    /// written for one [`Self::gone`].
    fn remember_params(
        &self,
        (vid, pid): (u16, u16),
        region: Option<&str>,
        effect: &str,
        params: serde_json::Map<String, serde_json::Value>,
    ) -> CmdResult<()> {
        if self.gone(effect) {
            return Ok(());
        }
        let mut settings = self.read_settings()?;
        // Nothing new: the file is not rewritten. A slider moved then brought back
        // comes through here, and so does switching back and forth between two
        // effects — one disk write per pass would tell nobody anything.
        let stored = settings.kept(vid, pid, region, effect).0;
        if stored == Some(&params) || (stored.is_none() && params.is_empty()) {
            return Ok(());
        }
        match region {
            None => settings.set_effect_params(vid, pid, effect, params),
            Some(region) => settings.set_region_effect_params(vid, pid, region, effect, params),
        }
        self.write_settings(&settings)
    }

    /// Keeps which parameters read a live value, as [`Self::remember_params`]
    /// keeps values.
    fn remember_bindings(
        &self,
        (vid, pid): (u16, u16),
        region: Option<&str>,
        effect: &str,
        bindings: crate::runtime::Bindings,
    ) -> CmdResult<()> {
        if self.gone(effect) {
            return Ok(());
        }
        let mut settings = self.read_settings()?;
        if settings.kept(vid, pid, region, effect).1 == bindings {
            return Ok(());
        }
        match region {
            None => settings.set_effect_bindings(vid, pid, effect, bindings),
            Some(region) => settings.set_region_effect_bindings(vid, pid, region, effect, bindings),
        }
        self.write_settings(&settings)
    }

    /// Compiles the version of the file that has `hash`, and records the result.
    ///
    /// The module is loaded once, under the time budget swatch sampling uses, to
    /// read what it declares. A file that does not compile, or a module that
    /// does not load, is recorded **with its error**, so that it is not retried
    /// until the file changes.
    ///
    /// Refused when the file no longer has `hash`: it changed since whoever asked
    /// read it, and the result would answer for another version.
    pub fn compile_effect(&self, key: &EffectKey, hash: &str) -> CmdResult<EffectEntry> {
        self.require(key)?;
        let bytes = fs::read(self.source_path(key))
            .map_err(|e| Failure::unexpected(format!("cannot read “{key}”: {e}")))?;
        if sha256_hex(&bytes) != hash {
            return Err(Failure::new("effectChanged").with("name", &key.name));
        }

        let record = compile_record(hash, &bytes)?;
        let path = self.cache_path(key);
        create_dir(path.parent().unwrap_or(&self.cache_dir))?;
        let json = serde_json::to_string(&record)
            .map_err(|e| Failure::unexpected(format!("cache record not serialisable: {e}")))?;
        write_atomically(&path, &json)?;
        Ok(library_entry(
            key.clone(),
            hash.to_owned(),
            Some(record),
            &self.shipped_records(),
        ))
    }

    /// Compiles again, from their file, the cache records written in an older
    /// [`CACHE_FORMAT`], and those of shipped effects this version updated, and
    /// returns how many were.
    ///
    /// The second are compiled here rather than by the window: what was lit with
    /// one resumes before the window opens, or without it.
    ///
    /// A record whose file somebody else changed since describes no file any more:
    /// it is left as it is, stale, for the next Refresh. A record that cannot be
    /// rewritten stays too — it still runs, and shows what it showed before.
    pub fn recompile_cache(&self) -> usize {
        let shipped = self.shipped_records();
        let mut recompiled = 0;
        for source in Source::ALL {
            let Ok(names) = self.names(source) else {
                continue;
            };
            for name in names {
                let key = EffectKey { source, name };
                let Some(record) = self.read_cache(&key) else {
                    continue;
                };
                let old = record.format < CACHE_FORMAT;
                // Read only for a record that may be out of date.
                let ours = shipped.get(&key.name).cloned().flatten();
                let ours = ours.filter(|h| source == Source::Shipped && *h != record.hash);
                if !old && ours.is_none() {
                    continue;
                }
                let Ok(bytes) = fs::read(self.source_path(&key)) else {
                    continue;
                };
                let hash = sha256_hex(&bytes);
                let updated = ours.as_ref() == Some(&hash);
                if !updated && !(old && hash == record.hash) {
                    continue;
                }
                let written = compile_record(&hash, &bytes).and_then(|fresh| {
                    serde_json::to_string(&fresh)
                        .map_err(|e| {
                            Failure::unexpected(format!("cache record not serialisable: {e}"))
                        })
                        .and_then(|json| write_atomically(&self.cache_path(&key), &json))
                });
                match written {
                    Ok(()) => recompiled += 1,
                    Err(e) => tracing::warn!(effect = %key, "cache not compiled again: {e}"),
                }
            }
        }
        recompiled
    }

    /// An effect's executable JavaScript: what the engine loads.
    ///
    /// For a file, only the JavaScript compiled from its **current** bytes: the
    /// engine and the tray never run code that differs from what is on disk.
    pub fn effect_js(&self, key: &EffectKey) -> CmdResult<String> {
        self.require(key)?;
        let hash = sha256_hex(
            &fs::read(self.source_path(key))
                .map_err(|e| Failure::unexpected(format!("cannot read “{key}”: {e}")))?,
        );
        match self.read_cache(key).filter(|r| r.hash == hash) {
            Some(CacheRecord {
                error: Some(error), ..
            }) => Err(Failure::new("effectBroken")
                .with("name", &key.name)
                .with("error", error)),
            Some(record) => Ok(record.js),
            None => Err(Failure::new("effectNotCompiled").with("name", &key.name)),
        }
    }

    /// Renames one of the user's effects, and its cache with it, and returns its
    /// new key.
    ///
    /// The references in `settings.json` and in the engine are the command's
    /// business: see [`rename_effect`].
    pub fn rename_effect(&self, from: &EffectKey, to: &str) -> CmdResult<EffectKey> {
        self.require(from)?;
        if from.source == Source::Shipped {
            return Err(Failure::new("builtinNotRenamed").with("name", &from.name));
        }
        validate_name(to)?;
        if let Some(existing) = self.existing(Source::User, to)? {
            // The same file under another case is a rename too: `Wave` → `wave`.
            if existing != from.name {
                return Err(Failure::new("effectExists").with("name", existing));
            }
        }
        let target = EffectKey::user(to);
        if *from == target {
            return Ok(target);
        }
        let (source, path) = (self.source_path(from), self.source_path(&target));
        fs::rename(&source, &path).map_err(|e| failed(&source, "rename", &e))?;
        // A cache that does not follow only costs a compilation at the next
        // Refresh: not a reason to undo a rename that succeeded.
        let _ = fs::rename(self.cache_path(from), self.cache_path(&target));
        Ok(target)
    }

    /// Adds an effect written by an assistant, and compiles it: its entry and
    /// its version. It lights nothing. An effect whose file is gone may still be
    /// applied, or shown by a rule, and would start under its name with this
    /// source: that name is refused.
    pub(crate) fn add_effect(&self, name: &str, source: &str) -> CmdResult<(EffectEntry, String)> {
        let key = EffectKey::user(name);
        if self.existing(Source::User, name)?.is_none()
            && self.read_settings()?.lights_up(&key.to_string())
        {
            return Err(Failure::new("effectNameInUse").with("name", name));
        }
        let hash = self.save_effect_source(&key, source, true)?;
        Ok((self.compile_effect(&key, &hash)?, hash))
    }

    /// The person's effect of this name in any case, as an assistant replacing
    /// one names it.
    pub(crate) fn user_effect(&self, name: &str) -> CmdResult<Option<EffectKey>> {
        Ok(self
            .existing(Source::User, name)?
            .map(|name| EffectKey::user(&name)))
    }

    /// Tells whether this effect can be deleted, **without deleting anything**.
    ///
    /// Separate from [`Self::delete_effect`] because the command stops the loops
    /// **between** the refusal and the erasure: refusing afterwards would make a
    /// running effect pay for a stop it was not owed.
    pub fn check_deletable(&self, key: &EffectKey) -> CmdResult<()> {
        self.require(key)?;
        if key.source == Source::Shipped {
            return Err(Failure::new("builtinNotDeleted").with("name", &key.name));
        }
        Ok(())
    }

    /// What `settings.json` records about shipped effects. Unreadable settings
    /// only lose the built-in mark, not the library.
    fn shipped_records(&self) -> BTreeMap<String, Option<String>> {
        self.read_settings()
            .map(|s| s.shipped_effects)
            .unwrap_or_default()
    }

    /// Copies an effect into the user's folder and returns the copy's key: its
    /// own name when the user's folder has none of that name — a built-in's
    /// first copy keeps its name, under `user:` — then `<name> (2)`, `(3)`…
    ///
    /// Numbered like every other name made free ([`free_name`]), rather than a
    /// word in the interface language: a file name does not change with the
    /// language, and a folder shared between two languages stays consistent.
    ///
    /// The cache is copied too: same bytes, same hash, so the copy is ready
    /// without a compilation. A copy of a built-in is the user's.
    pub fn duplicate_effect(&self, key: &EffectKey) -> CmdResult<EffectKey> {
        self.require(key)?;
        let source = read(&self.source_path(key))?;
        let taken: BTreeSet<String> = self
            .names(Source::User)?
            .iter()
            .map(|n| n.to_lowercase())
            .collect();
        let copy = EffectKey::user(&free_name(&key.name, &taken));

        create_dir(&self.user_dir)?;
        write_atomically(&self.source_path(&copy), &source)?;
        if let Ok(record) = fs::read_to_string(self.cache_path(key)) {
            // A cache that does not follow only costs a compilation at the next
            // Refresh.
            let path = self.cache_path(&copy);
            let _ = create_dir(path.parent().unwrap_or(&self.cache_dir))
                .and_then(|()| write_atomically(&path, &record));
        }
        Ok(copy)
    }

    /// The user's effects folder, created if it does not exist yet: opening it
    /// must work on a first launch too, since saving a file there is how an
    /// effect is added.
    pub fn user_effects_dir(&self) -> CmdResult<&Path> {
        create_dir(&self.user_dir)?;
        Ok(&self.user_dir)
    }

    /// Where your device definitions are read from, beside your effects
    /// (`docs/design/device-sdk.md` §9). Not created by reading it: a folder
    /// nobody made holds none.
    pub fn user_devices_path(&self) -> PathBuf {
        self.user_dir
            .parent()
            .unwrap_or(&self.user_dir)
            .join("devices")
    }

    /// Reads your device definitions again, with the choices the settings
    /// keep. Unreadable settings choose nothing: the defaults drive.
    pub fn reload_catalog(&self) -> &'static crate::catalog::Catalog {
        let choices = self
            .read_settings()
            .map(|s| s.definition_choices())
            .unwrap_or_default();
        crate::catalog::reload(Some(&self.user_devices_path()), choices)
    }

    /// The same folder, created if it does not exist yet: opening it is how a
    /// first definition gets added.
    pub fn user_devices_dir(&self) -> CmdResult<PathBuf> {
        let dir = self.user_devices_path();
        create_dir(&dir)?;
        Ok(dir)
    }

    /// Deletes one of the user's effects, and its cache.
    pub fn delete_effect(&self, key: &EffectKey) -> CmdResult<()> {
        // Checked again rather than assumed: between the command's refusal and
        // this call, the file may have disappeared — and this is where it is
        // reported.
        self.check_deletable(key)?;
        let path = self.source_path(key);
        fs::remove_file(&path).map_err(|e| failed(&path, "delete", &e))?;
        let _ = fs::remove_file(self.cache_path(key));
        Ok(())
    }

    /// Moves effects from the directory layout — `effects/<id>/source.ts` next to
    /// `effect.js`, `manifest.json` and `swatch.json` — to `effects/<name>.ts`,
    /// and rewrites the settings that refer to them. Returns the old ids and the
    /// names they became.
    ///
    /// Runs at every startup and does nothing once no such directory remains.
    ///
    /// # The order
    ///
    /// Names are planned first, then **`settings.json` is rewritten**, then the
    /// files are moved. A crash in the middle then leaves settings pointing at
    /// names whose files the next startup writes, under the same names: the plan
    /// depends only on what is on disk. The other order would leave moved files
    /// whose settings still name directories that no longer exist.
    ///
    /// The directory is removed only once its file is written: the source is the
    /// one thing that cannot be rebuilt.
    pub fn migrate_directories(&self) -> CmdResult<BTreeMap<String, String>> {
        let entries = match fs::read_dir(&self.shipped_dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
            Err(e) => {
                return Err(Failure::unexpected(format!(
                    "cannot read {}: {e}",
                    crate::paths::shown(&self.shipped_dir)
                )))
            }
        };
        let mut dirs: Vec<(String, PathBuf)> = entries
            .filter_map(Result::ok)
            .filter(|e| e.path().join(LEGACY_SOURCE_FILE).is_file())
            .filter_map(|e| Some((e.file_name().to_str()?.to_owned(), e.path())))
            .collect();
        if dirs.is_empty() {
            return Ok(BTreeMap::new());
        }
        dirs.sort();

        // Written in the folder the directories were in, which is now the shipped
        // one: [`Self::migrate_sources`] moves them to the user's next.
        let mut taken: BTreeSet<String> = self
            .names(Source::Shipped)?
            .iter()
            .map(|n| n.to_lowercase())
            .collect();
        let mut plan = Vec::with_capacity(dirs.len());
        for (id, dir) in dirs {
            let wanted = fs::read_to_string(dir.join(LEGACY_MANIFEST_FILE))
                .ok()
                .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
                .and_then(|m| m.get("name")?.as_str().map(str::to_owned))
                .unwrap_or_else(|| id.clone());
            let source = read(&dir.join(LEGACY_SOURCE_FILE))?;
            let base = sanitize_name(&wanted);
            // A file already holding this very source was written by a run
            // interrupted before it removed the directory: it is this effect,
            // not a name to avoid.
            let name = if fs::read_to_string(self.source_path(&EffectKey::shipped(&base)))
                .is_ok_and(|s| s == source)
            {
                base
            } else {
                free_name(&base, &taken)
            };
            taken.insert(name.to_lowercase());
            plan.push((id, dir, name, source));
        }
        let renames: BTreeMap<String, String> = plan
            .iter()
            .map(|(id, _, name, _)| (id.clone(), name.clone()))
            .collect();

        let mut settings = self.read_settings()?;
        if settings.version < 1 {
            settings.rename_effects(&renames);
            settings.version = 1;
            self.write_settings(&settings)?;
        }

        create_dir(&self.shipped_dir)?;
        for (_, dir, name, source) in &plan {
            write_atomically(&self.source_path(&EffectKey::shipped(name)), source)?;
            fs::remove_dir_all(dir).map_err(|e| failed(dir, "delete", &e))?;
        }
        Ok(renames)
    }

    /// Moves the references to effects that were compiled into the binary from
    /// their ids to the names of their files, **once**. Returns the ids it
    /// renamed, and the names they became.
    ///
    /// Only the table in [`crate::shipped`] knows those ids: nothing on disk
    /// holds them any more.
    pub fn migrate_former_ids(&self, shipped: &[Shipped]) -> CmdResult<BTreeMap<String, String>> {
        let renames: BTreeMap<String, String> = shipped
            .iter()
            .filter_map(|s| Some((s.former_id?.to_owned(), s.name.to_owned())))
            .collect();
        let mut settings = self.read_settings()?;
        if settings.version >= 2 {
            return Ok(BTreeMap::new());
        }
        settings.rename_effects(&renames);
        settings.version = 2;
        self.write_settings(&settings)?;
        Ok(renames)
    }

    /// Copies the shipped effects into the shipped folder, once each, and updates
    /// the copies nobody changed.
    ///
    /// | State | Action |
    /// |---|---|
    /// | not recorded, no file of that name | copy it, record its hash |
    /// | not recorded, a file of that name exists | leave the file, record it as not ours |
    /// | recorded, file unchanged, shipped version changed | overwrite it, record the new hash |
    /// | recorded, file already this version's | record the new hash |
    /// | recorded, file modified | leave it |
    /// | recorded, file missing (deleted or renamed) | leave it: never copied again |
    /// | recorded, no longer shipped | forget the record |
    ///
    /// "Unchanged" means the file still has the hash recorded when it was copied:
    /// an update never overwrites a line someone wrote. The hashes are recorded
    /// after the last file, so an update cut short leaves files of this version
    /// under the former hash: they are recognized by their bytes, or they would
    /// pass for changed and never be updated again. A file left without a
    /// record is not Candeo's: [`Self::migrate_sources`] moves it to the user's
    /// folder.
    pub fn seed_shipped(&self, shipped: &[Shipped]) -> CmdResult<Seeding> {
        let before = self.read_settings()?;
        let mut settings = before.clone();
        let mut seeding = Seeding::default();

        for effect in shipped {
            let hash = sha256_hex(effect.source.as_bytes());
            let recorded = settings.shipped_effects.get(effect.name).cloned();
            let on_disk = self.existing(Source::Shipped, effect.name)?;
            let path = self.source_path(&EffectKey::shipped(effect.name));

            let record = match (recorded, on_disk) {
                (None, Some(_)) => None,
                (None, None) => {
                    create_dir(&self.shipped_dir)?;
                    write_atomically(&path, effect.source)?;
                    seeding.copied += 1;
                    Some(hash)
                }
                (Some(Some(recorded)), Some(existing))
                    if recorded != hash && existing == effect.name =>
                {
                    match fs::read(&path).map(|bytes| sha256_hex(&bytes)) {
                        Ok(current) if current == hash => Some(hash),
                        Ok(current) if current == recorded => {
                            write_atomically(&path, effect.source)?;
                            seeding.updated += 1;
                            Some(hash)
                        }
                        _ => Some(recorded),
                    }
                }
                (Some(record), _) => record,
            };
            settings
                .shipped_effects
                .insert(effect.name.to_owned(), record);
        }
        // An effect this version no longer ships becomes the user's: nothing
        // could restore or update it, and the built-in mark would keep it from
        // being deleted.
        settings
            .shipped_effects
            .retain(|name, _| shipped.iter().any(|s| s.name == name));

        if settings != before {
            self.write_settings(&settings)?;
        }
        Ok(seeding)
    }

    /// Moves to the user's folder every file of the shipped folder Candeo did not
    /// put there, rewriting the references to it, and brings `settings.json` to
    /// effect keys once. Returns, when it did so, each name of that time with the
    /// key it became, for the window's drafts.
    ///
    /// Runs at every startup: a file dropped among the shipped effects, or one
    /// this version no longer ships, moves at the next launch. See
    /// `docs/design/effects-sources.md` §5.
    ///
    /// # The order
    ///
    /// As in [`Self::migrate_directories`]: names are planned from what is on
    /// disk, `settings.json` is rewritten, then files move. A run interrupted in
    /// between plans the same moves again, and a file already copied with the
    /// same bytes is recognized rather than copied twice.
    pub fn migrate_sources(&self) -> CmdResult<BTreeMap<String, String>> {
        let before = self.read_settings()?;
        let mut settings = before.clone();
        let recorded = |name: &str| matches!(before.shipped_effects.get(name), Some(Some(_)));

        let mut taken: BTreeSet<String> = self
            .names(Source::User)?
            .iter()
            .map(|n| n.to_lowercase())
            .collect();
        let mut keys = BTreeMap::new();
        let mut moves = Vec::new();
        for name in self.names(Source::Shipped)? {
            if recorded(&name) {
                keys.insert(name.clone(), EffectKey::shipped(&name).to_string());
                continue;
            }
            let from = EffectKey::shipped(&name);
            let same = EffectKey::user(&name);
            let already_copied = fs::read(self.source_path(&same))
                .is_ok_and(|bytes| fs::read(self.source_path(&from)).is_ok_and(|b| b == bytes));
            let to = if already_copied {
                same
            } else {
                EffectKey::user(&free_name(&name, &taken))
            };
            taken.insert(to.name.to_lowercase());
            keys.insert(name, to.to_string());
            moves.push((from, to));
        }

        let mut renames: BTreeMap<String, String> = moves
            .iter()
            .map(|(from, to)| (from.to_string(), to.to_string()))
            .collect();
        let migrating = settings.version < 3;
        if migrating {
            // Names, as version 2 wrote them. One that names no file is the
            // user's: it stays a missing effect, as it was.
            for name in settings.effect_references() {
                if !name.contains(':') {
                    let key = keys
                        .get(&name)
                        .cloned()
                        .unwrap_or_else(|| EffectKey::user(&name).to_string());
                    renames.insert(name, key);
                }
            }
            settings.version = 3;
        }
        settings.rename_effects(&renames);
        settings
            .shipped_effects
            .retain(|_, record| record.is_some());
        if settings != before {
            self.write_settings(&settings)?;
        }

        let mut failure = None;
        for (from, to) in &moves {
            let (source, target) = (self.source_path(from), self.source_path(to));
            let moved = create_dir(&self.user_dir).and_then(|()| {
                if target.exists() {
                    fs::remove_file(&source).map_err(|e| failed(&source, "delete", &e))
                } else {
                    move_file(&source, &target)
                }
            });
            match moved {
                // Compiled again from its new place.
                Ok(()) => {
                    let _ = fs::remove_file(self.cache_path(from));
                }
                // The others still move; the next launch retries this one.
                Err(e) => failure = failure.or(Some(e)),
            }
        }
        if migrating {
            // The cache of version 2 was one flat folder: compiled again.
            if let Ok(entries) = fs::read_dir(&self.cache_dir) {
                for entry in entries.filter_map(Result::ok) {
                    if entry.path().is_file() {
                        let _ = fs::remove_file(entry.path());
                    }
                }
            }
        }
        match failure {
            Some(e) => Err(e),
            None => Ok(if migrating { keys } else { BTreeMap::new() }),
        }
    }

    /// The shipped effects with no file of their name, to offer them back.
    pub fn missing_shipped(&self, shipped: &[Shipped]) -> CmdResult<Vec<String>> {
        let names: BTreeSet<String> = self
            .names(Source::Shipped)?
            .iter()
            .map(|n| n.to_lowercase())
            .collect();
        Ok(shipped
            .iter()
            .filter(|s| !names.contains(&s.name.to_lowercase()))
            .map(|s| s.name.to_owned())
            .collect())
    }

    /// Writes a shipped effect's file again and records it: a missing one comes
    /// back, a modified one is overwritten, and updates resume for both.
    ///
    /// The application refuses to delete, rename or save over a built-in, because
    /// each of those loses the same thing: an edited copy stops receiving updates
    /// without a word, a renamed or deleted one never comes back. Duplicating is
    /// how a built-in becomes someone's own. The folder stays theirs, though, and
    /// this is what repairs what was done there.
    ///
    /// Refused when a file Candeo did not put there holds the name in the shipped
    /// folder: restoring never overwrites a line of someone's own.
    pub fn restore_shipped(&self, shipped: &[Shipped], name: &str) -> CmdResult<()> {
        let effect = shipped
            .iter()
            .find(|s| s.name == name)
            .ok_or_else(|| Failure::new("notBuiltin").with("name", name))?;
        let mut settings = self.read_settings()?;
        if let Some(existing) = self.existing(Source::Shipped, name)? {
            let recorded = matches!(settings.shipped_effects.get(name), Some(Some(_)));
            if existing != name || !recorded {
                return Err(Failure::new("builtinNameTaken").with("name", existing));
            }
        }
        // Recorded first: a file that then fails to be written is simply still
        // missing, and offered again.
        settings
            .shipped_effects
            .insert(name.to_owned(), Some(sha256_hex(effect.source.as_bytes())));
        self.write_settings(&settings)?;
        create_dir(&self.shipped_dir)?;
        write_atomically(&self.source_path(&EffectKey::shipped(name)), effect.source)
    }

    /// Every startup step that brings the library up to date, in order, and the
    /// old effect ids with the keys they became, for the window's drafts.
    ///
    /// Directories first, since their migration assumes version 0 settings; then
    /// the former built-in ids; then the copies, which record themselves in the
    /// settings the first two steps wrote; then the move of what is not Candeo's
    /// to the user's folder, which reads those records. Seeding runs once more:
    /// a shipped effect whose name a moved file held can be copied now.
    pub fn migrate(&self, shipped: &[Shipped]) -> CmdResult<(BTreeMap<String, String>, Seeding)> {
        let mut renames = self.migrate_directories()?;
        renames.extend(self.migrate_former_ids(shipped)?);
        let mut seeding = self.seed_shipped(shipped)?;
        let keys = self.migrate_sources()?;
        let again = self.seed_shipped(shipped)?;
        seeding.copied += again.copied;
        seeding.updated += again.updated;

        // A draft kept under a directory id went through a name to a key.
        for target in renames.values_mut() {
            if let Some(key) = keys.get(target.as_str()) {
                target.clone_from(key);
            }
        }
        renames.extend(keys);
        Ok((renames, seeding))
    }

    /// Reads `settings.json`, or returns the default values if it does not exist.
    pub fn read_settings(&self) -> CmdResult<Settings> {
        let raw = match fs::read_to_string(&self.settings_file) {
            Ok(raw) => raw,
            // First launch: no file, so the defaults. An error here would force
            // the interface to treat the nominal case as an incident.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Settings::default()),
            Err(e) => {
                return Err(Failure::unexpected(format!(
                    "cannot read {}: {e}",
                    crate::paths::shown(&self.settings_file)
                )))
            }
        };
        let mut settings = Settings::from_file(&raw).map_err(|e| {
            Failure::new("settingsUnreadable")
                .with("path", crate::paths::shown(&self.settings_file))
                .with("detail", e)
        })?;
        // Here and nowhere else: this is the only path by which a file enters the
        // application, so the only place where a legacy key can be translated
        // once and for all.
        settings.absorb_legacy();
        Ok(settings)
    }

    /// Writes `settings.json`.
    ///
    /// Goes through a temporary file then a rename: a power cut in the middle of
    /// writing would otherwise leave truncated settings, and so an application
    /// that no longer starts.
    ///
    /// A single temporary name, and it can stay that way: **synchronous** Tauri
    /// commands run on the main thread, so two read-modify-write sequences do not
    /// interleave. A unique name per write was tried then removed — it defended
    /// against an interleaving nothing produces, and left a file behind on every
    /// failure, where a fixed name is simply overwritten on the next attempt.
    ///
    /// ⚠️ **This reasoning holds within one process, not between two.** Two Candeo
    /// instances would write to the *same* `settings.json.tmp`, and one would
    /// rename what the other is writing: the rename would stay atomic, but what it
    /// published would not — truncated settings, or the other instance's. What
    /// keeps this name fixed is therefore [`crate::single_instance`], and the two
    /// decisions are not undone one without the other: making Candeo
    /// multi-instance would require revisiting this name, and revisiting it
    /// without that would buy nothing.
    pub fn write_settings(&self, settings: &Settings) -> CmdResult<()> {
        let Some(parent) = self.settings_file.parent() else {
            return Err(Failure::unexpected("settings path has no parent folder"));
        };
        create_dir(parent)?;

        let json = settings
            .to_file()
            .map_err(|e| Failure::unexpected(format!("settings not serialisable: {e}")))?;
        let tmp = self.settings_file.with_extension("json.tmp");
        write(&tmp, &json)?;
        fs::rename(&tmp, &self.settings_file).map_err(|e| {
            Failure::unexpected(format!(
                "cannot write {}: {e}",
                crate::paths::shown(&self.settings_file)
            ))
        })
    }

    /// Rewrites `settings.json` with the default values.
    ///
    /// **Touches no effect**, and could not: it only writes to `settings_file`.
    /// This is the distinction the whole module carries — an effect is content,
    /// the choice of the active effect is configuration — and here it protects
    /// something: whoever only wants to un-adopt a keyboard must not lose
    /// hand-written code.
    ///
    /// The file is rewritten rather than deleted. Both read back the same —
    /// [`Self::read_settings`] returns the defaults when there is no file — but a
    /// file that disappears looks like damage, whereas a file reset to defaults
    /// can be read and compared.
    ///
    /// The record of shipped effects stays: it describes the folder, not a
    /// preference, and without it every built-in would become the user's at the
    /// next launch.
    pub fn reset_settings(&self) -> CmdResult<()> {
        self.write_settings(&Settings {
            shipped_effects: self.shipped_records(),
            ..Settings::default()
        })
    }
}

/// The source file of an effect in the directory layout, before named files.
const LEGACY_SOURCE_FILE: &str = "source.ts";
/// Its manifest, which held the name the file is given.
const LEGACY_MANIFEST_FILE: &str = "manifest.json";

/// The library entry of a file, from what its cache holds for its current hash.
///
/// A shipped effect is modified when its file no longer has the hash recorded
/// when it was copied.
fn library_entry(
    key: EffectKey,
    hash: String,
    record: Option<CacheRecord>,
    shipped: &BTreeMap<String, Option<String>>,
) -> EffectEntry {
    let (state, error, swatch, declared) = match record {
        None => (EffectState::Stale, None, Swatch::new(), Declared::nothing()),
        Some(r) if r.error.is_some() => (
            EffectState::Broken,
            r.error,
            Swatch::new(),
            Declared::nothing(),
        ),
        Some(r) => (
            EffectState::Ready,
            None,
            r.swatch,
            Declared {
                description: r.description,
                params: r.params,
                api_version: r.api_version,
                reads_keys: r.reads_keys,
                reads_clock: r.reads_clock,
                reads_signals: r.reads_signals,
                reads_audio: r.reads_audio,
                reads_system: r.reads_system,
                game: r.game,
                kinds: r.kinds,
                requires: r.requires,
            },
        ),
    };
    let (kind, modified) = match key.source {
        Source::Shipped => (
            EffectKind::Builtin,
            !matches!(shipped.get(&key.name), Some(Some(recorded)) if *recorded == hash),
        ),
        Source::User => (EffectKind::User, false),
    };
    EffectEntry {
        id: key.to_string(),
        kind,
        state,
        error,
        hash: Some(hash),
        modified,
        swatch,
        manifest: declared.into_manifest(key.name),
    }
}

/// Compiles a version of a file, loads the result once, and records what it
/// declares, or why it does not compile or load.
///
/// On a thread of its own ([`crate::runtime::on_engine_thread`]): the commands
/// and the startup that call this run on the main thread, whose stack is too
/// small for QuickJS to stop a deep nesting itself. The error is the effect's,
/// for its author: English, like a load error. Its first problem only, as the
/// window's compiler gave it.
fn compile_record(hash: &str, bytes: &[u8]) -> CmdResult<CacheRecord> {
    crate::runtime::on_engine_thread(|| {
        let compiled = std::str::from_utf8(bytes)
            .map_err(|_| "the file is not UTF-8 text".to_owned())
            .and_then(|source| {
                crate::runtime::compile(source).map_err(|problems| problems[0].to_string())
            });
        match compiled {
            Ok(compiled) => load_record(hash, compiled.js),
            Err(problem) => broken_record(
                hash,
                String::new(),
                format!("compiling the effect: {problem}"),
            ),
        }
    })
}

/// Loads the JavaScript once and records what it declares, or why it does not
/// load.
///
/// The swatch is sampled **here**, once per version of the file, and not every
/// time the list is shown: it is a thumbnail that does not move as long as the
/// effect does not. **Nothing is reported about the swatch**, not even a failure:
/// an effect that loads but throws while sampling is ready, just without a
/// thumbnail.
fn load_record(hash: &str, js: String) -> CacheRecord {
    let declared = crate::runtime::declared_manifest(&js).and_then(|raw| declared_fields(&raw));
    match declared {
        Ok(declared) => CacheRecord {
            format: CACHE_FORMAT,
            hash: hash.to_owned(),
            // The default layout, never the one of the plugged-in keyboard: a
            // swatch that depended on the hardware present would be comparable
            // neither from one effect to another, nor from one machine to another.
            swatch: swatch::sample(&js, crate::default_layout()),
            js,
            description: declared.description,
            params: declared.params,
            api_version: declared.api_version,
            reads_keys: declared.reads_keys,
            reads_clock: declared.reads_clock,
            reads_signals: declared.reads_signals,
            reads_audio: declared.reads_audio,
            reads_system: declared.reads_system,
            game: declared.game,
            kinds: declared.kinds,
            requires: declared.requires,
            error: None,
        },
        Err(error) => broken_record(hash, js, error),
    }
}

/// A record of what does not run, saying why.
fn broken_record(hash: &str, js: String, error: String) -> CacheRecord {
    CacheRecord {
        format: CACHE_FORMAT,
        hash: hash.to_owned(),
        js,
        description: empty_text(),
        params: serde_json::Map::new(),
        api_version: EFFECTS_API_VERSION,
        reads_keys: false,
        reads_clock: false,
        reads_signals: false,
        reads_audio: false,
        reads_system: false,
        game: None,
        kinds: keys_only(),
        requires: Vec::new(),
        swatch: Swatch::new(),
        error: Some(error),
    }
}

/// Text shown to the user, when an effect declares none.
fn empty_text() -> serde_json::Value {
    serde_json::Value::String(String::new())
}

/// Text an effect declares for the interface: a string, or a map from language
/// codes to strings — `{ en: 'Speed', fr: 'Vitesse' }` — kept as is for the
/// window, which picks the language. Anything else is dropped, not refused: a
/// description is no reason to keep an effect from loading.
fn text_or_empty(value: Option<&serde_json::Value>) -> serde_json::Value {
    match value {
        Some(text @ serde_json::Value::String(_)) => text.clone(),
        Some(serde_json::Value::Object(map))
            if !map.is_empty() && map.values().all(serde_json::Value::is_string) =>
        {
            serde_json::Value::Object(map.clone())
        }
        _ => empty_text(),
    }
}

/// What a module declares that the library keeps.
struct Declared {
    description: serde_json::Value,
    params: serde_json::Map<String, serde_json::Value>,
    api_version: u32,
    reads_keys: bool,
    reads_clock: bool,
    reads_signals: bool,
    reads_audio: bool,
    reads_system: bool,
    game: Option<String>,
    kinds: Vec<String>,
    requires: Vec<String>,
}

impl Declared {
    /// For an effect not compiled, or that does not load.
    fn nothing() -> Self {
        Self {
            description: empty_text(),
            params: serde_json::Map::new(),
            api_version: EFFECTS_API_VERSION,
            reads_keys: false,
            reads_clock: false,
            reads_signals: false,
            reads_audio: false,
            reads_system: false,
            game: None,
            kinds: keys_only(),
            requires: Vec::new(),
        }
    }

    fn into_manifest(self, name: String) -> Manifest {
        Manifest {
            name,
            description: self.description,
            params: self.params,
            api_version: self.api_version,
            reads_keys: self.reads_keys,
            reads_clock: self.reads_clock,
            reads_signals: self.reads_signals,
            reads_audio: self.reads_audio,
            reads_system: self.reads_system,
            game: self.game,
            kinds: self.kinds,
            requires: self.requires,
        }
    }
}

/// The manifest of a module that is in no file yet, so with no name, or why the
/// library would refuse it.
pub(crate) fn manifest_of(raw: &str) -> Result<Manifest, String> {
    declared_fields(raw).map(|declared| declared.into_manifest(String::new()))
}

/// The fields of a declared manifest the library keeps, and the API version check.
///
/// Its error is the effect's, for its author: English, like TypeScript's.
fn declared_fields(raw: &str) -> Result<Declared, String> {
    let value: serde_json::Value =
        serde_json::from_str(raw).map_err(|e| format!("unreadable manifest: {e}"))?;
    let description = text_or_empty(value.get("description"));
    let params = value
        .get("params")
        .and_then(|p| p.as_object())
        .cloned()
        .unwrap_or_default();
    // A version that is not a whole number is refused, not read as 1: `'2'` or
    // `2.5` would otherwise pass for an effect of this API (#44).
    let api_version = match value.get("apiVersion") {
        None | Some(serde_json::Value::Null) => EFFECTS_API_VERSION,
        Some(v) => v
            .as_u64()
            .map(|n| u32::try_from(n).unwrap_or(u32::MAX))
            .ok_or_else(|| format!("apiVersion must be a whole number, not {v}"))?,
    };
    if api_version == 0 || api_version > EFFECTS_API_VERSION {
        return Err(format!(
            "effect written for version {api_version} of the effects API; this version of Candeo only knows version {EFFECTS_API_VERSION}"
        ));
    }
    // Where it makes sense: `keyboard`, its name before lights had kinds, is
    // read as `keys`.
    let kinds = match value.get("kinds") {
        None | Some(serde_json::Value::Null) => keys_only(),
        Some(serde_json::Value::String(all)) if all == "all" => vec!["all".to_owned()],
        Some(serde_json::Value::Array(list)) if !list.is_empty() => list
            .iter()
            .map(|k| match k.as_str() {
                Some("keys" | "keyboard") => Ok("keys".to_owned()),
                Some("zones") => Ok("zones".to_owned()),
                _ => Err(format!("kinds: {k} is neither 'keys' nor 'zones'")),
            })
            .collect::<Result<_, _>>()?,
        Some(other) => {
            return Err(format!(
                "kinds must be 'all' or a list of 'keys' and 'zones', not {other}"
            ))
        }
    };
    let requires = match value.get("requires") {
        None | Some(serde_json::Value::Null) => Vec::new(),
        Some(serde_json::Value::Array(list)) => list
            .iter()
            .map(|c| match c.as_str() {
                Some(c) if CAPABILITIES.contains(&c) => Ok(c.to_owned()),
                _ => Err(format!(
                    "requires: {c} is not one of {}",
                    CAPABILITIES.join(", ")
                )),
            })
            .collect::<Result<_, _>>()?,
        Some(other) => return Err(format!("requires must be a list, not {other}")),
    };
    let declares = |input: &str| {
        value
            .get("inputs")
            .and_then(|i| i.as_array())
            .is_some_and(|inputs| inputs.iter().any(|i| i == input))
    };
    Ok(Declared {
        description,
        params,
        api_version,
        reads_keys: declares("keys"),
        reads_clock: declares("clock"),
        reads_signals: declares("signals"),
        reads_audio: declares("audio"),
        reads_system: declares("system"),
        game: value
            .get("game")
            .and_then(|g| g.as_str())
            .filter(|g| !g.is_empty())
            .map(str::to_owned),
        kinds,
        requires,
    })
}

/// Why `doing` something to `path` failed: Windows' Controlled folder access
/// when it is what refused it (#394), the system's own words otherwise.
///
/// Every change on disk comes here, in `Documents` or not: the protection only
/// refuses there, and [`crate::controlled_folders::failure`] tells which.
fn failed(path: &Path, doing: &str, e: &std::io::Error) -> Failure {
    crate::controlled_folders::failure(
        path,
        e,
        format!("cannot {doing} {}: {e}", crate::paths::shown(path)),
    )
}

fn create_dir(path: &Path) -> CmdResult<()> {
    fs::create_dir_all(path).map_err(|e| failed(path, "create", &e))
}

fn read(path: &Path) -> CmdResult<String> {
    fs::read_to_string(path)
        .map_err(|e| Failure::unexpected(format!("cannot read {}: {e}", crate::paths::shown(path))))
}

pub(crate) fn write(path: &Path, contents: &str) -> CmdResult<()> {
    fs::write(path, contents).map_err(|e| failed(path, "write", &e))
}

/// Moves a file, across volumes too: `Documents` is often on another drive, or
/// redirected to OneDrive, where a rename fails.
fn move_file(from: &Path, to: &Path) -> CmdResult<()> {
    if fs::rename(from, to).is_ok() {
        return Ok(());
    }
    fs::copy(from, to).map_err(|e| failed(to, "write", &e))?;
    fs::remove_file(from).map_err(|e| failed(from, "delete", &e))
}

/// Writes through a temporary file and a rename, so that a reader never sees
/// half a file.
///
/// The temporary name ends in `.tmp`, which the library does not list.
fn write_atomically(path: &Path, contents: &str) -> CmdResult<()> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    write(&tmp, contents)?;
    // Not Controlled folder access: it would have refused the temporary file.
    fs::rename(&tmp, path).map_err(|e| {
        Failure::unexpected(format!("cannot write {}: {e}", crate::paths::shown(path)))
    })
}

// ---------------------------------------------------------------- commands

/// Resolves the system locations. No path is hard-coded: on Windows the data and
/// configuration calls return the same directory, on Linux they do not.
pub(crate) fn store(app: &AppHandle) -> CmdResult<Store> {
    let data = app
        .path()
        .app_data_dir()
        .map_err(|e| Failure::unexpected(format!("no data folder: {e}")))?;
    let config = app
        .path()
        .app_config_dir()
        .map_err(|e| Failure::unexpected(format!("no configuration folder: {e}")))?;
    let cache = app
        .path()
        .app_cache_dir()
        .map_err(|e| Failure::unexpected(format!("no cache folder: {e}")))?;
    Ok(Store::new(&data, &user_dir(app, &data), &config, &cache))
}

/// The user's effects folder: `Documents/candeo/effects`, or, where the system
/// names no documents folder, `app_data_dir()/user-effects`.
fn user_dir(app: &AppHandle, data: &Path) -> PathBuf {
    match app.path().document_dir() {
        Ok(documents) => documents.join("candeo").join("effects"),
        Err(e) => {
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| {
                tracing::warn!("no documents folder, user effects kept with the application: {e}");
            });
            data.join("user-effects")
        }
    }
}

/// The library: every file of both sources, with its state.
#[tauri::command]
pub fn list_effects(app: AppHandle) -> CmdResult<Vec<EffectEntry>> {
    store(&app)?.list_effects()
}

/// Writes one of the user's effects, and returns its hash: a new one, or one
/// that exists over the version `expected`, the last the editor saw. See
/// [`Store::save_effect_source`] and [`Store::replace_effect_source`].
#[tauri::command]
pub fn save_effect_source(
    app: AppHandle,
    key: String,
    source: String,
    expected: Option<String>,
) -> CmdResult<String> {
    let (store, key) = (store(&app)?, EffectKey::parse(&key)?);
    match expected {
        None => store.save_effect_source(&key, &source, true),
        Some(expected) => store.replace_effect_source(&key, &source, &expected),
    }
}

/// Compiles this version of an effect and records the result. See
/// [`Store::compile_effect`].
#[tauri::command]
pub fn compile_effect(app: AppHandle, key: String, hash: String) -> CmdResult<EffectEntry> {
    let entry = store(&app)?.compile_effect(&EffectKey::parse(&key)?, &hash)?;
    // An applied effect edited outside Candeo waits for this compilation to
    // resume: see [`crate::runtime::resume_applied`].
    crate::runtime::resume_waiting(&app, &key);
    Ok(entry)
}

/// Renames one of the user's effects, **and everything that refers to it**: its
/// settings on every device, and the loops running it. Returns its new key.
///
/// A running effect keeps running: the loops keep the code they loaded, only
/// the id they report changes. Stopping them would turn a rename into a gesture
/// that switches the lighting off.
#[tauri::command]
pub fn rename_effect(
    app: AppHandle,
    state: State<'_, AppState>,
    from: String,
    to: String,
) -> CmdResult<String> {
    let store = store(&app)?;
    let target = store
        .rename_effect(&EffectKey::parse(&from)?, &to)?
        .to_string();
    crate::automations::rename_effect(&app, &state.engine, &from, &target);

    let mut settings = store.read_settings()?;
    if settings.rename_effect(&from, &target) {
        store.write_settings(&settings)?;
    }
    crate::scenes::forget_deletion(&app);
    Ok(target)
}

/// Deletes an effect, **and what `settings.json` kept about it**: its
/// parameters, and where it is applied on devices. A scene keeps naming it
/// (`docs/design/scenes.md` §5).
///
/// Both go together: leaving the parameters behind would grow `settings.json`
/// with entries pointing at a name nothing holds any more, and an effect written
/// later under the same name would silently inherit the parameters of its
/// vanished namesake. Leaving the **applied effect** behind would also leave a
/// dangling name — see [`Settings::forget_effect`], where this choice is made.
///
/// Forgetting comes **after** the deletion: if the deletion fails, the effect is
/// still there and its parameters must be too.
///
/// # Three steps, in this order
///
/// 1. **the refusal**, before everything else: a name that designates nothing
///    gets a no without anything having been stopped;
/// 2. **stopping the loops**, on every device where the effect runs, and before
///    the erasure: the engine runs JavaScript loaded at start and kept in memory,
///    so it would carry on with no visible error on a file that is gone;
/// 3. **the erasure**, then forgetting the parameters.
///
/// Stopping on the Rust side rather than in the window: it is the only place that
/// guarantees it whoever the caller is, and the invariant — no loop runs a deleted
/// effect — only holds if it holds everywhere.
#[tauri::command]
pub fn delete_effect(app: AppHandle, state: State<'_, AppState>, id: String) -> CmdResult<()> {
    let key = EffectKey::parse(&id)?;
    let store = store(&app)?;
    store.check_deletable(&key)?;
    let stopped = state.engine.stop_everywhere(&id);
    store.delete_effect(&key)?;
    // A rule's layer may have been made from the file between the two lines
    // above; from here on, none can be.
    state.engine.stop_everywhere(&id);

    let mut settings = store.read_settings()?;
    if settings.forget_effect(&id) {
        store.write_settings(&settings)?;
    }
    for device in stopped {
        let change = Change::Deleted { effect: id.clone() };
        crate::activity::record(&app, device, None, change, Cause::Window);
    }
    Ok(())
}

/// Copies an effect into the user's folder, and returns the copy's key. See
/// [`Store::duplicate_effect`].
#[tauri::command]
pub fn duplicate_effect(app: AppHandle, id: String) -> CmdResult<String> {
    let copy = store(&app)?.duplicate_effect(&EffectKey::parse(&id)?)?;
    Ok(copy.to_string())
}

/// The shipped effects the folder no longer holds. See [`Store::missing_shipped`].
#[tauri::command]
pub fn missing_builtins(app: AppHandle) -> CmdResult<Vec<String>> {
    store(&app)?.missing_shipped(&crate::shipped::ALL)
}

/// Writes a shipped effect's file again. See [`Store::restore_shipped`].
///
/// Loops running a modified version keep the code they loaded, as after any
/// change to a file: applying it again runs the restored one.
#[tauri::command]
pub fn restore_builtin(app: AppHandle, name: String) -> CmdResult<()> {
    store(&app)?.restore_shipped(&crate::shipped::ALL, &name)
}

/// Opens the folder of your device definitions, created if needed.
#[tauri::command]
pub fn open_devices_dir(app: AppHandle) -> CmdResult<()> {
    let store = store(&app)?;
    let dir = store.user_devices_dir()?;
    app.opener()
        .open_path(dir.display().to_string(), None::<&str>)
        .map_err(|e| Failure::unexpected(format!("cannot open {}: {e}", crate::paths::shown(&dir))))
}

/// The site's list of devices, with the definitions still to verify
/// (`docs/design/device-sdk.md` §9). A fixed address: the window names no page.
const SITE_DEVICES: &str = "https://o2csi.github.io/candeo/devices.html";

/// Opens the site's list of devices in the browser. Candeo itself fetches
/// nothing: finding a definition there and saving it in your folder is yours
/// to do.
#[tauri::command]
pub fn open_site_devices(app: AppHandle) -> CmdResult<()> {
    app.opener()
        .open_url(SITE_DEVICES, None::<&str>)
        .map_err(|e| Failure::unexpected(format!("cannot open the site's devices: {e}")))
}

/// Copies a built-in device's definition into your folder, where it replaces
/// the built-in one from the next reading on: the start of a corrected
/// drawing, or of a neighbouring model. An existing file of that name is not
/// overwritten — it is yours already.
#[tauri::command]
pub fn copy_device_definition(app: AppHandle, file: String) -> CmdResult<String> {
    let json = candeo_device::definition::builtin_text(&file)
        .ok_or_else(|| Failure::unexpected(format!("no built-in definition {file:?}")))?;
    let store = store(&app)?;
    let path = store.user_devices_dir()?.join(&file);
    if path.exists() {
        return Err(Failure::new("definitionExists").with("file", &file));
    }
    write(&path, json)?;
    // Made to be changed: the copy drives its device from now on. Its text is
    // the built-in one, so an open device has nothing to open again for.
    if let Some(layout) = candeo_device::definition::builtin_layout(&file) {
        let mut settings = store.read_settings()?;
        settings.choose_definition(layout.vid, layout.pid, Some(&file));
        store.write_settings(&settings)?;
    }
    store.reload_catalog();
    Ok(file)
}

/// Chooses which definition drives a device, `None` for the default, and
/// opens it again on it if it is open.
#[tauri::command]
pub fn choose_device_definition(
    app: AppHandle,
    device: DeviceRef,
    file: Option<String>,
) -> CmdResult<()> {
    if let Some(file) = &file {
        definition_file(file)?;
    }
    let store = store(&app)?;
    let mut settings = store.read_settings()?;
    settings.choose_definition(device.vid, device.pid, file.as_deref());
    store.write_settings(&settings)?;
    crate::catalog::choose(settings.definition_choices());
    crate::reopen(&app, device);
    // Another definition may name the device otherwise.
    crate::tray::refresh(&app);
    Ok(())
}

/// Your files that drive nothing, as last read, without reading them again.
#[tauri::command]
pub fn device_definition_problems() -> Vec<crate::catalog::Problem> {
    crate::catalog::current().problems.clone()
}

/// Checks that `file` names a definition in your folder and nothing else: the
/// window only sends back names it was given, so any other is a bug.
fn definition_file(file: &str) -> CmdResult<()> {
    let json = Path::new(file)
        .extension()
        .is_some_and(|x| x.eq_ignore_ascii_case("json"));
    if validate_name(file).is_err() || !json {
        return Err(Failure::unexpected(format!(
            "not a definition file name: {file:?}"
        )));
    }
    Ok(())
}

/// A device definition's text, built in or yours, for the editor.
#[tauri::command]
pub fn read_device_definition(
    app: AppHandle,
    origin: crate::catalog::Origin,
    file: String,
) -> CmdResult<String> {
    if origin == crate::catalog::Origin::BuiltIn {
        return candeo_device::definition::builtin_text(&file)
            .map(str::to_owned)
            .ok_or_else(|| Failure::unexpected(format!("no built-in definition {file:?}")));
    }
    definition_file(&file)?;
    let path = store(&app)?.user_devices_path().join(&file);
    fs::read_to_string(&path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => Failure::new("definitionNotFound").with("file", &file),
        _ => Failure::unexpected(format!("cannot read {}: {e}", crate::paths::shown(&path))),
    })
}

/// Saves a file of yours and reads the folder again. Comes back with why the
/// file drives nothing, or `None` once it does; the device it defines, if
/// open, opens again on it, so that a change shows as soon as it is saved.
#[tauri::command]
pub fn save_device_definition(
    app: AppHandle,
    file: String,
    text: String,
) -> CmdResult<Option<String>> {
    definition_file(&file)?;
    let store = store(&app)?;
    write_atomically(&store.user_devices_dir()?.join(&file), &text)?;
    let catalog = store.reload_catalog();
    if let Some(problem) = catalog.problems.iter().find(|p| p.file == file) {
        return Ok(Some(problem.reason.clone()));
    }
    // Only the device this file drives: saving a variant nobody chose changes
    // nothing on the keyboard.
    let drives = catalog.layouts.iter().find(|l| {
        catalog
            .definition(l)
            .is_some_and(|d| d.origin == crate::catalog::Origin::Yours && d.file == file)
    });
    if let Some(layout) = drives {
        crate::reopen(&app, DeviceRef::of(layout));
    }
    Ok(None)
}

/// Reads the folder of your device definitions again, and says which files
/// drive nothing and why. A device already open keeps the definition it was
/// opened with until it opens again.
#[tauri::command]
pub fn reload_device_definitions(app: AppHandle) -> CmdResult<Vec<crate::catalog::Problem>> {
    let store = store(&app)?;
    Ok(store.reload_catalog().problems.clone())
}

/// Opens the user's effects folder in the system file manager.
///
/// Adding an effect is saving a `.ts` file there: the folder has to be one click
/// away, not a path to look up.
#[tauri::command]
pub fn open_effects_dir(app: AppHandle) -> CmdResult<()> {
    let store = store(&app)?;
    let dir = store.user_effects_dir()?;
    app.opener()
        .open_path(dir.display().to_string(), None::<&str>)
        .map_err(|e| Failure::unexpected(format!("cannot open {}: {e}", crate::paths::shown(dir))))
}

/// Forgets what `settings.json` keeps about an effect the folder no longer holds:
/// its parameters on every device, and where it was applied.
///
/// Only on request: putting the file back under its name restores everything as
/// long as nobody asked to forget.
#[tauri::command]
pub fn forget_effect_settings(app: AppHandle, id: String) -> CmdResult<()> {
    EffectKey::parse(&id)?;
    let store = store(&app)?;
    let mut settings = store.read_settings()?;
    if settings.forget_effect(&id) {
        store.write_settings(&settings)?;
    }
    Ok(())
}

/// Returns an effect's source, to open it in the editor.
#[tauri::command]
pub fn read_effect_source(app: AppHandle, id: String) -> CmdResult<String> {
    store(&app)?.effect_source(&EffectKey::parse(&id)?)
}

/// What the effects were called before this run's migration, and the keys they
/// became, when it migrated some.
///
/// For the editor's drafts, kept in the web view's storage, which the migration
/// cannot reach. Empty on every later run: the drafts were renamed by the window
/// of the run that migrated.
#[tauri::command]
pub fn legacy_effect_ids(migrated: State<'_, MigratedEffects>) -> BTreeMap<String, String> {
    migrated.0.lock().unwrap().clone()
}

#[tauri::command]
pub fn get_settings(app: AppHandle) -> CmdResult<Settings> {
    store(&app)?.read_settings()
}

#[tauri::command]
pub fn set_settings(app: AppHandle, settings: Settings) -> CmdResult<()> {
    store(&app)?.write_settings(&settings)
}

/// Turns resuming applied effects on or off. Read, changed and written here, so a
/// decision taken meanwhile elsewhere in the file is kept.
#[tauri::command]
pub fn set_resume_effects(app: AppHandle, on: bool) -> CmdResult<()> {
    let store = store(&app)?;
    let mut settings = store.read_settings()?;
    if settings.preferences.resume_effects == on {
        return Ok(());
    }
    settings.preferences.resume_effects = on;
    store.write_settings(&settings)
}

/// Saves the interface theme; the window applies it itself.
#[tauri::command]
pub fn set_theme(app: AppHandle, theme: Theme) -> CmdResult<()> {
    let store = store(&app)?;
    let mut settings = store.read_settings()?;
    if !settings.preferences.set_theme(theme) {
        return Ok(());
    }
    store.write_settings(&settings)
}

/// Resets the configuration to the default, and releases the devices.
///
/// # What it does not do
///
/// **No effect is touched.** Written effects live in `app_data_dir()/effects/`,
/// the configuration in `settings.json`: two locations, two actions. Removing an
/// effect is another command, [`delete_effect`], one per effect — mixing the two
/// would make whoever only wanted to un-adopt a keyboard lose hand-written code.
///
/// Nor is it a place to free resources on the effects side: each loop owns its
/// QuickJS `Runtime` and `Context`, and both are destroyed with it — the whole
/// JavaScript heap goes with them.
///
/// # The order
///
/// Devices are released **before** the write: resetting the device table while an
/// effect runs would leave loops that no decision designates any more. See
/// [`crate::release_devices`] for what "release" means in detail.
///
/// The store is resolved first, even before stopping: a configuration directory
/// that cannot be found must be reported without having turned anything off.
///
/// The log level goes back to the default with the rest, **and right away**: it
/// was just erased from the file, and leaving it applied until the next launch
/// would make the screen showing it lie.
#[tauri::command]
pub fn reset_settings(app: AppHandle, state: State<'_, AppState>) -> CmdResult<()> {
    let store = store(&app)?;
    for device in state.open_devices() {
        crate::activity::record(&app, device, None, Change::Released, Cause::Window);
    }
    crate::release_devices(&state);
    store.reset_settings()?;
    crate::scenes::forget_deletion(&app);
    state.engine.set_dimmings(Default::default());
    crate::journal::reset_level_to_default();
    // The API goes off with the rest, and stops listening now rather than at
    // the next look.
    crate::signals::reconcile(&app);
    // MCP off again: the pipe closes, and every assistant is dropped.
    crate::mcp::reconcile(&app);
    // *Check for new versions* is on again: the window reads it.
    crate::update::changed(&app);
    Ok(())
}

/// Keeps an effect's parameters for a device, without touching the rest.
///
/// A dedicated command rather than a `set_settings` from the interface: the read,
/// the change and the write happen here, in one go.
///
/// It is not a guard against interleaving — synchronous commands run on the main
/// thread, they do not overlap. It is a guard against a **stale copy**: the window
/// reads the settings once, when the screen mounts, and a `set_settings` posted on
/// the first slider move would send that snapshot back as is, erasing everything
/// decided since. This is not a textbook case — the Rust side writes
/// `settings.json` on every `adopt_device`, and adopting a device is exactly what
/// one does between two adjustments.
///
/// It changes **nothing** in the running effect: adjusting live is
/// [`crate::runtime::set_effect_params`]. The two are separate because they have
/// neither the same rate nor the same destination — dozens of calls per second to
/// the render loop, a single one to disk when the slider stops.
///
/// On a split device, a region's: kept with the split device's entry, per
/// region and effect (`docs/design/regions.md` §8).
#[tauri::command]
pub fn remember_effect_params(
    app: AppHandle,
    device: DeviceRef,
    region: Option<String>,
    effect: String,
    params: serde_json::Map<String, serde_json::Value>,
) -> CmdResult<()> {
    EffectKey::settings_of(&effect)?;
    let part = crate::part_of(&app, device, region.as_deref(), false)?;
    store(&app)?.remember_params((device.vid, device.pid), part.region(), &effect, params)
}

/// Keeps which parameters of an effect read a signal on a device (§2.3.1), as
/// [`remember_effect_params`] keeps their values: the running loop is set apart,
/// through [`crate::runtime::set_effect_bindings`]. A binding follows the effect
/// on the device, or on the region of a split device.
#[tauri::command]
pub fn remember_effect_bindings(
    app: AppHandle,
    device: DeviceRef,
    region: Option<String>,
    effect: String,
    bindings: crate::runtime::Bindings,
) -> CmdResult<()> {
    EffectKey::settings_of(&effect)?;
    let bindings = crate::runtime::checked_bindings(bindings)?;
    let part = crate::part_of(&app, device, region.as_deref(), false)?;
    store(&app)?.remember_bindings((device.vid, device.pid), part.region(), &effect, bindings)
}

// ---------------------------------------------------------------- tests

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::language::Language;

    /// The editor names a file of yours, never a path: anything else is refused
    /// before touching the disk.
    #[test]
    fn a_definition_is_named_by_a_json_file_name_only() {
        assert!(definition_file("razer-deathstalker-v2-pro.json").is_ok());
        assert!(definition_file("Mine.JSON").is_ok());
        for refused in [
            "../settings.json",
            "a/b.json",
            r"a\b.json",
            "notes.txt",
            "",
            ".json.",
        ] {
            assert!(definition_file(refused).is_err(), "{refused}");
        }
    }

    /// Separate directories, as on Linux: a test that merged them would let a
    /// data / documents / configuration / cache mix-up slip through.
    fn temp_store() -> (tempfile::TempDir, Store) {
        let tmp = tempfile::tempdir().expect("temp dir");
        let store = Store::new(
            &tmp.path().join("data"),
            &effects_dir(&tmp),
            &tmp.path().join("config"),
            &tmp.path().join("cache"),
        );
        (tmp, store)
    }

    /// The user's effects folder.
    fn effects_dir(tmp: &tempfile::TempDir) -> PathBuf {
        tmp.path().join("documents").join("candeo").join("effects")
    }

    fn shipped_dir(tmp: &tempfile::TempDir) -> PathBuf {
        tmp.path().join("data").join("effects")
    }

    /// A user effect's cache file.
    /// The editor writes over the version it saw, and over no other.
    #[test]
    fn a_source_is_replaced_only_over_the_version_that_was_read() {
        let (tmp, store) = temp_store();
        let key = user("Mine");
        let file = effects_dir(&tmp).join("Mine.ts");
        store.save_effect_source(&key, "// one", true).unwrap();
        store
            .replace_effect_source(&key, "// two", "// one")
            .unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "// two");

        // Changed since, by an assistant or outside Candeo.
        fs::write(&file, "// theirs").unwrap();
        let refused = store.replace_effect_source(&key, "// three", "// two");
        assert_eq!(refused.unwrap_err().code, "effectFileChanged");
        assert_eq!(fs::read_to_string(&file).unwrap(), "// theirs");
        assert_eq!(
            store.expect_source(&key, "// two").unwrap_err().code,
            "effectFileChanged"
        );
        assert!(store.expect_source(&key, "// theirs").is_ok());

        fs::remove_file(&file).unwrap();
        let gone = store.replace_effect_source(&key, "// three", "// theirs");
        assert_eq!(gone.unwrap_err().code, "effectNotFound");
        assert!(!file.exists());
    }

    /// A slider's last write, arriving once the effect is deleted, brings
    /// nothing back.
    #[test]
    fn no_setting_is_kept_for_an_effect_whose_file_is_gone() {
        let (tmp, store) = temp_store();
        let key = user("Mine");
        store.save_effect_source(&key, "// one", true).unwrap();
        let mut empty = Settings::default();
        empty.set_split(1, 2, Some(&["lid"]));
        store.write_settings(&empty).unwrap();
        let values = || {
            let values = serde_json::json!({ "speed": 3 });
            values.as_object().cloned().unwrap()
        };
        let bindings = || {
            let bound = [("speed".to_owned(), "sound:bass".to_owned())];
            crate::runtime::Bindings::from(bound)
        };
        let keep = |region: Option<&str>| {
            let id = key.to_string();
            store
                .remember_params((1, 2), region, &id, values())
                .unwrap();
            store
                .remember_bindings((1, 2), region, &id, bindings())
                .unwrap();
            let settings = store.read_settings().unwrap();
            let (values, bound) = settings.kept(1, 2, region, &id);
            (values.cloned(), bound)
        };
        for region in [None, Some("lid")] {
            assert_eq!(keep(region), (Some(values()), bindings()));
        }
        // Nothing new writes nothing: a write would fail here.
        let blocked = tmp.path().join("config").join("settings.json.tmp");
        fs::create_dir(&blocked).unwrap();
        for region in [None, Some("lid")] {
            assert_eq!(keep(region), (Some(values()), bindings()));
        }
        fs::remove_dir(&blocked).unwrap();
        fs::remove_file(effects_dir(&tmp).join("Mine.ts")).unwrap();
        store.write_settings(&empty).unwrap();
        for region in [None, Some("lid")] {
            assert_eq!(keep(region), (None, Default::default()));
        }
        // An effect that is not one of the person's files keeps its settings.
        let wave = "hardware:wave";
        store.remember_params((1, 2), None, wave, values()).unwrap();
        let settings = store.read_settings().unwrap();
        assert_eq!(settings.effect_params(1, 2, wave), Some(&values()));
    }

    fn cache_file(tmp: &tempfile::TempDir, name: &str) -> PathBuf {
        tmp.path()
            .join("cache")
            .join("effects")
            .join("user")
            .join(format!("{name}.json"))
    }

    fn user(name: &str) -> EffectKey {
        EffectKey::user(name)
    }

    fn shipped(name: &str) -> EffectKey {
        EffectKey::shipped(name)
    }

    /// The user's effects in the library.
    fn user_effects(store: &Store) -> Vec<EffectEntry> {
        store
            .list_effects()
            .unwrap()
            .into_iter()
            .filter(|e| e.kind == EffectKind::User)
            .collect()
    }

    fn user_effect(store: &Store, name: &str) -> EffectEntry {
        user_effects(store)
            .into_iter()
            .find(|e| e.id == user(name).to_string())
            .unwrap_or_else(|| panic!("\"{name}\" is not listed"))
    }

    fn user_names(store: &Store) -> Vec<String> {
        user_effects(store)
            .into_iter()
            .map(|e| e.manifest.name)
            .collect()
    }

    /// A module that loads, declares a parameter and paints one color: valid
    /// JavaScript, and so valid TypeScript.
    fn solid_effect(hex: &str) -> String {
        format!(
            "export default {{ description: 'Uni', \
             params: {{ speed: {{ kind: 'number', label: 'Vitesse', min: 0, max: 400, default: 120 }} }}, \
             render({{ layout, frame }}) {{ \
             for (const key of layout.keys) frame.set(key, {{ r: 0x{}, g: 0x{}, b: 0x{} }}) }} }}",
            &hex[0..2],
            &hex[2..4],
            &hex[4..6]
        )
    }

    /// Creates then compiles, as the window does.
    fn create_and_compile(store: &Store, name: &str, source: &str) -> EffectEntry {
        let hash = store.save_effect_source(&user(name), source, true).unwrap();
        store.compile_effect(&user(name), &hash).unwrap()
    }

    /// What the engine is handed for this source.
    fn js_of(source: &str) -> String {
        crate::runtime::compile(source).unwrap().js
    }

    /// What the gallery marks: an effect declaring keys, and only that one.
    #[test]
    fn the_library_knows_which_effects_read_keys() {
        let (_tmp, store) = temp_store();
        let keys = "export default { inputs: ['keys'], render() {} }";

        assert!(
            create_and_compile(&store, "Frappes", keys)
                .manifest
                .reads_keys
        );
        assert!(user_effect(&store, "Frappes").manifest.reads_keys);
        assert!(
            !create_and_compile(&store, "Uni", &solid_effect("00ff00"))
                .manifest
                .reads_keys
        );
    }

    /// A module declaring `color, background, speed`, an order no sort gives back.
    const ORDERED: &str = "export default { params: { \
        color: { kind: 'color', label: 'Color', default: '#ffffff' }, \
        background: { kind: 'color', label: 'Background', default: '#000000' }, \
        speed: { kind: 'number', label: 'Speed', min: 1, max: 10, default: 6 } }, \
        render() {} }";

    fn param_keys(entry: &EffectEntry) -> Vec<&str> {
        entry.manifest.params.keys().map(String::as_str).collect()
    }

    /// Settings reach the window in the order the effect declares them, not
    /// sorted by key (#177).
    #[test]
    fn declared_settings_keep_their_order() {
        let (_tmp, store) = temp_store();
        let declared = ["color", "background", "speed"];

        assert_eq!(
            param_keys(&create_and_compile(&store, "Ordered", ORDERED)),
            declared
        );
        assert_eq!(
            param_keys(&user_effect(&store, "Ordered")),
            declared,
            "read back from the cache"
        );
    }

    /// One effect is what the listing says of it. A file another program holds is
    /// not an effect that is gone: a rule waiting for it asks again.
    #[test]
    fn one_effect_is_read_without_the_others() {
        let (tmp, store) = temp_store();
        create_and_compile(&store, "Ordered", ORDERED);
        let entry = store.effect(&user("Ordered")).unwrap();
        assert_eq!(entry.id, "user:Ordered");
        assert_eq!(entry.state, EffectState::Ready);
        assert_eq!(
            store.effect(&user("Gone")).unwrap_err().code,
            "effectNotFound"
        );
        // Not compiled, what lights it is for is not known yet.
        store
            .save_effect_source(&user("New"), ORDERED, true)
            .unwrap();
        assert_eq!(
            store.effect(&user("New")).unwrap_err().code,
            "effectNotCompiled"
        );

        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            let mut alone = fs::OpenOptions::new();
            let _held = alone
                .read(true)
                .share_mode(0)
                .open(effects_dir(&tmp).join("Ordered.ts"))
                .unwrap();
            assert_eq!(
                store.effect(&user("Ordered")).unwrap_err().code,
                "unexpected"
            );
        }
        drop(tmp);
    }

    /// A cache written by an older version is compiled again from its file,
    /// once: what it declares in the shape this version reads, and the
    /// JavaScript of the compiler this version has.
    #[test]
    fn a_cache_of_an_older_format_is_compiled_again() {
        let (tmp, store) = temp_store();
        create_and_compile(&store, "Ordered", ORDERED);

        // As an older version wrote it: no format, settings sorted by key, and
        // the JavaScript the window's TypeScript gave.
        let path = cache_file(&tmp, "Ordered");
        let mut record: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        let fields = record.as_object_mut().unwrap();
        fields.remove("format");
        fields.insert("js".into(), ORDERED.into());
        let mut params: Vec<_> = fields["params"]
            .as_object()
            .unwrap()
            .clone()
            .into_iter()
            .collect();
        params.sort_by(|a, b| a.0.cmp(&b.0));
        fields.insert(
            "params".into(),
            serde_json::Value::Object(params.into_iter().collect()),
        );
        fs::write(&path, record.to_string()).unwrap();
        assert_eq!(
            param_keys(&user_effect(&store, "Ordered")),
            ["background", "color", "speed"]
        );

        assert_eq!(store.recompile_cache(), 1);
        assert_eq!(
            param_keys(&user_effect(&store, "Ordered")),
            ["color", "background", "speed"]
        );
        assert_eq!(store.effect_js(&user("Ordered")).unwrap(), js_of(ORDERED));
        assert_eq!(store.recompile_cache(), 0, "compiled again once");
    }

    /// A shipped effect this version updated is ready before the window opens;
    /// one somebody changed in the folder waits for it, and one never compiled
    /// is used by nothing.
    #[test]
    fn an_updated_shipped_effect_is_compiled_at_startup() {
        let (tmp, store) = temp_store();
        store.seed_shipped(&shipped_v1()).unwrap();
        assert_eq!(store.recompile_cache(), 0, "never compiled");
        let livre = shipped("Livré");
        let hash = |s: &Shipped| sha256_hex(s.source.as_bytes());
        store
            .compile_effect(&livre, &hash(&shipped_v1()[0]))
            .unwrap();

        store.seed_shipped(&shipped_v2()).unwrap();
        assert_eq!(store.recompile_cache(), 1);
        assert_eq!(
            store.effect_js(&livre).unwrap(),
            js_of(shipped_v2()[0].source)
        );
        assert_eq!(store.recompile_cache(), 0, "compiled again once");

        fs::write(shipped_dir(&tmp).join("Livré.ts"), solid_effect("ff0000")).unwrap();
        assert_eq!(store.recompile_cache(), 0);
        let changed = store.list_effects().unwrap().remove(0);
        assert_eq!(changed.state, EffectState::Stale);
        let hash = changed.hash.expect("a file");
        store.compile_effect(&livre, &hash).unwrap();
        assert_eq!(store.recompile_cache(), 0, "compiled already");
    }

    /// An old record of a file changed since describes no file any more: it
    /// stays stale, for the next Refresh, rather than compiled from a version
    /// nobody asked about at startup.
    #[test]
    fn an_old_record_of_a_changed_file_is_left_stale() {
        let (tmp, store) = temp_store();
        create_and_compile(&store, "Onde", &solid_effect("00ff00"));
        let path = cache_file(&tmp, "Onde");
        let mut record: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        record.as_object_mut().unwrap().remove("format");
        fs::write(&path, record.to_string()).unwrap();
        fs::write(effects_dir(&tmp).join("Onde.ts"), solid_effect("ff0000")).unwrap();

        assert_eq!(store.recompile_cache(), 0);
        assert_eq!(user_effect(&store, "Onde").state, EffectState::Stale);
    }

    /// A file that does not compile is recorded broken, saying where, like a
    /// module that does not load: the effects list and the editor show that
    /// error, and it is not retried until the file changes.
    #[test]
    fn a_file_that_does_not_compile_is_broken_and_says_where() {
        let (_tmp, store) = temp_store();
        let missing = [
            "import { defineEffect } from '@candeo/effects-api'",
            "export default defineEffect({",
            "  render({ layout, frame }) {",
            "    for (const key of layout.keys frame.set(key, { r: 0, g: 0, b: 0 })",
            "  },",
            "})",
        ]
        .join("\n");
        let entry = create_and_compile(&store, "Parenthèse", &missing);
        assert_eq!(entry.state, EffectState::Broken);
        let error = entry.error.unwrap();
        assert!(
            error.starts_with("compiling the effect: line 4, column 35: "),
            "{error}"
        );
        assert_eq!(
            store.effect_js(&user("Parenthèse")).unwrap_err().code,
            "effectBroken"
        );

        // What the window's TypeScript lowered and the engine cannot parse.
        let decorated = "function sealed(c: unknown, _: unknown) {}\n@sealed\nclass A {}\nexport default { render() {} }\n";
        let error = create_and_compile(&store, "Décoré", decorated)
            .error
            .unwrap();
        assert_eq!(
            error,
            "compiling the effect: line 2, column 1: decorators are not supported by the effects engine"
        );
    }

    #[test]
    fn a_file_that_is_not_text_is_broken_and_says_so() {
        let (tmp, store) = temp_store();
        let hash = store
            .save_effect_source(&user("Binaire"), "export default {}", true)
            .unwrap();
        let bytes = [0xff, 0xfe, 0x00, 0x41];
        fs::write(effects_dir(&tmp).join("Binaire.ts"), bytes).unwrap();
        assert_ne!(sha256_hex(&bytes), hash);

        let entry = store
            .compile_effect(&user("Binaire"), &sha256_hex(&bytes))
            .unwrap();
        assert_eq!(entry.state, EffectState::Broken);
        assert_eq!(
            entry.error.as_deref(),
            Some("compiling the effect: the file is not UTF-8 text")
        );
    }

    /// Nesting the window's TypeScript refused (more than 585 arrays) now
    /// reaches the engine, and loading it on a thread of 1 MiB, what a Windows
    /// main thread has and where Tauri runs this command, aborted the whole
    /// process at 744 levels (`docs/design/headless-transpile-poc.md` §3.9).
    /// Compiled from such a thread, it is an effect that does not load.
    #[test]
    fn deep_nesting_from_a_small_stack_is_an_effect_that_does_not_load() {
        let (_tmp, store) = temp_store();
        let depth = 20_000;
        let source = format!(
            "export default {{ deep: {}{}, render() {{}} }}\n",
            "[".repeat(depth),
            "]".repeat(depth)
        );
        let hash = store
            .save_effect_source(&user("Profond"), &source, true)
            .unwrap();

        let entry = std::thread::scope(|scope| {
            std::thread::Builder::new()
                .stack_size(1024 * 1024)
                .spawn_scoped(scope, || store.compile_effect(&user("Profond"), &hash))
                .unwrap()
                .join()
                .unwrap()
        })
        .unwrap();
        assert_eq!(entry.state, EffectState::Broken);
        let error = entry.error.unwrap();
        assert!(error.starts_with("loading the effect: "), "{error}");
    }

    // ------------------------------------------------------------ files

    #[test]
    fn a_saved_effect_is_a_file_named_after_it() {
        let (tmp, store) = temp_store();
        let js = solid_effect("00ff00");

        let key = user("Onde circulaire");
        let hash = store.save_effect_source(&key, &js, true).unwrap();
        assert_eq!(
            fs::read_to_string(effects_dir(&tmp).join("Onde circulaire.ts")).unwrap(),
            js
        );
        assert_eq!(hash, sha256_hex(js.as_bytes()));

        // Listed right away, as a name only, until it is compiled.
        let stale = user_effect(&store, "Onde circulaire");
        assert_eq!(stale.state, EffectState::Stale);
        assert_eq!(stale.hash.as_deref(), Some(hash.as_str()));
        assert!(store.effect_js(&key).is_err());

        let entry = store.compile_effect(&key, &hash).unwrap();
        assert_eq!(entry.state, EffectState::Ready);
        assert_eq!(entry.id, "user:Onde circulaire");
        assert_eq!(entry.manifest.name, "Onde circulaire");
        assert_eq!(entry.manifest.description, serde_json::json!("Uni"));
        assert!(entry.manifest.params.contains_key("speed"));
        assert_eq!(entry.manifest.api_version, EFFECTS_API_VERSION);
        assert_eq!(entry.swatch, vec!["#00ff00"; 4]);

        assert_eq!(user_effect(&store, "Onde circulaire"), entry);
        assert_eq!(store.effect_js(&key).unwrap(), js_of(&js));
        assert_eq!(store.effect_source(&key).unwrap(), js);
    }

    /// **The engine never runs code that differs from the file.** A file changed
    /// outside the application is stale again, and refused until recompiled.
    #[test]
    fn a_file_changed_on_disk_is_stale_until_recompiled() {
        let (tmp, store) = temp_store();
        create_and_compile(&store, "Onde", &solid_effect("00ff00"));

        fs::write(effects_dir(&tmp).join("Onde.ts"), solid_effect("ff0000")).unwrap();

        assert_eq!(user_effect(&store, "Onde").state, EffectState::Stale);
        let err = store.effect_js(&user("Onde")).unwrap_err();
        assert_eq!(err.code, "effectNotCompiled");
    }

    /// Compiling for a hash the file no longer has would answer for another
    /// version of the source than the one asked about.
    #[test]
    fn compiling_refuses_a_version_the_file_no_longer_has() {
        let (tmp, store) = temp_store();
        let hash = store
            .save_effect_source(&user("Onde"), &solid_effect("00ff00"), true)
            .unwrap();
        fs::write(effects_dir(&tmp).join("Onde.ts"), solid_effect("ff0000")).unwrap();

        let err = store.compile_effect(&user("Onde"), &hash).unwrap_err();
        assert_eq!(err.code, "effectChanged");
        assert!(!cache_file(&tmp, "Onde").exists());
    }

    /// A module that does not load is recorded with its error, so that it is not
    /// retried at every startup — and it stays openable, to be fixed.
    #[test]
    fn a_module_that_does_not_load_is_broken_until_it_changes() {
        let (tmp, store) = temp_store();
        let entry = create_and_compile(
            &store,
            "Cassé",
            "export default { description: 'sans render' }",
        );

        assert_eq!(entry.state, EffectState::Broken);
        assert!(entry.error.as_deref().is_some_and(|e| !e.is_empty()));
        assert_eq!(user_effect(&store, "Cassé").state, EffectState::Broken);
        let err = store.effect_js(&user("Cassé")).unwrap_err();
        assert_eq!(err.code, "effectBroken");
        assert_eq!(
            store.effect_source(&user("Cassé")).unwrap(),
            "export default { description: 'sans render' }"
        );

        fs::write(effects_dir(&tmp).join("Cassé.ts"), solid_effect("00ff00")).unwrap();
        assert_eq!(user_effect(&store, "Cassé").state, EffectState::Stale);
    }

    /// **A swatch that cannot be sampled does not break the effect**: it loads,
    /// it only throws while rendering, and it must stay runnable and editable.
    #[test]
    fn an_effect_that_throws_while_rendering_is_ready_without_a_swatch() {
        let (_tmp, store) = temp_store();
        let js = "export default { render() { throw new Error('boum') } }";
        let entry = create_and_compile(&store, "Instable", js);

        assert_eq!(entry.state, EffectState::Ready);
        assert!(entry.swatch.is_empty());
        assert_eq!(store.effect_js(&user("Instable")).unwrap(), js_of(js));
    }

    #[test]
    fn an_effect_written_for_a_future_api_is_broken() {
        let (_tmp, store) = temp_store();
        let js = format!(
            "export default {{ apiVersion: {}, render() {{}} }}",
            EFFECTS_API_VERSION + 1
        );
        let entry = create_and_compile(&store, "Futur", &js);

        assert_eq!(entry.state, EffectState::Broken);
        let error = entry.error.unwrap();
        assert!(error.contains("effects API"), "message: {error}");
    }

    #[test]
    fn an_api_version_that_is_not_a_whole_number_is_broken() {
        let (_tmp, store) = temp_store();
        for (name, version) in [("Chaine", "'1'"), ("Decimale", "1.5")] {
            let js = format!("export default {{ apiVersion: {version}, render() {{}} }}");
            let entry = create_and_compile(&store, name, &js);
            assert_eq!(entry.state, EffectState::Broken, "{version}");
            let error = entry.error.unwrap();
            assert!(error.contains("whole number"), "{version}: {error}");
        }
    }

    /// A description in several languages is kept for the window; one that is
    /// not text is dropped without keeping the effect from loading.
    #[test]
    fn a_localized_description_is_kept_and_anything_else_dropped() {
        let (_tmp, store) = temp_store();
        let localized = create_and_compile(
            &store,
            "Bilingue",
            "export default { description: { en: 'A wave', fr: 'Une onde' }, render() {} }",
        );
        assert_eq!(localized.state, EffectState::Ready);
        assert_eq!(
            localized.manifest.description,
            serde_json::json!({ "en": "A wave", "fr": "Une onde" })
        );

        for (name, js) in [
            ("Nombre", "export default { description: 42, render() {} }"),
            (
                "Carte mixte",
                "export default { description: { en: 1 }, render() {} }",
            ),
            (
                "Carte vide",
                "export default { description: {}, render() {} }",
            ),
        ] {
            let entry = create_and_compile(&store, name, js);
            assert_eq!(entry.state, EffectState::Ready, "{name}");
            assert_eq!(entry.manifest.description, serde_json::json!(""), "{name}");
        }
    }

    /// Creating never overwrites, saving again never creates: neither gesture can
    /// do the other's job by accident.
    #[test]
    fn creating_never_overwrites_and_saving_again_never_creates() {
        let (_tmp, store) = temp_store();
        store
            .save_effect_source(&user("Onde"), &solid_effect("00ff00"), true)
            .unwrap();

        for name in ["Onde", "onde", "ONDE"] {
            let err = store
                .save_effect_source(&user(name), "x", true)
                .unwrap_err();
            assert_eq!(err.code, "effectExists", "\"{name}\"");
        }
        let err = store
            .save_effect_source(&user("Absent"), "x", false)
            .unwrap_err();
        assert_eq!(err.code, "effectNotFound");
        // Saving again under another case is not this effect.
        assert!(store.save_effect_source(&user("onde"), "x", false).is_err());

        store
            .save_effect_source(&user("Onde"), "v2", false)
            .unwrap();
        assert_eq!(store.effect_source(&user("Onde")).unwrap(), "v2");
        assert_eq!(user_effects(&store).len(), 1);
    }

    /// A key names its source, and nothing else is a key.
    #[test]
    fn a_key_is_a_source_and_a_valid_name() {
        assert_eq!(EffectKey::parse("user:Rain").unwrap(), user("Rain"));
        assert_eq!(EffectKey::parse("shipped:Rain").unwrap(), shipped("Rain"));
        assert_eq!(user("Rain").to_string(), "user:Rain");
        for bad in [
            "Rain",
            "hardware:wave",
            "user:",
            "user:a/b",
            ":Rain",
            "user:a:b",
        ] {
            assert!(EffectKey::parse(bad).is_err(), "\"{bad}\" was accepted");
        }
    }

    /// **A firmware effect is not a key, and still keeps settings.** It is run by
    /// the device, so it has no source and no folder — but it has a colour, kept
    /// per device like any other effect's values.
    #[test]
    fn a_firmware_effect_keeps_settings_without_being_a_key() {
        assert!(EffectKey::parse("hardware:m18-01").is_err());
        assert!(EffectKey::settings_of("hardware:m18-01").is_ok());
        assert!(EffectKey::settings_of("shipped:Rain").is_ok());
        for bad in ["hardware:", "nowhere:Rain", "Rain"] {
            assert!(
                EffectKey::settings_of(bad).is_err(),
                "\"{bad}\" was accepted"
            );
        }
    }

    /// A built-in and one of the user's may share a name: two effects, two keys.
    #[test]
    fn a_shipped_and_a_user_effect_may_share_a_name() {
        let (_tmp, store) = temp_store();
        store.seed_shipped(&shipped_v1()).unwrap();
        create_and_compile(&store, "Livré", &solid_effect("00ff00"));

        let ids: Vec<String> = store
            .list_effects()
            .unwrap()
            .into_iter()
            .map(|e| e.id)
            .collect();
        assert_eq!(ids, ["shipped:Livré", "user:Livré"]);
        assert_eq!(
            store.effect_source(&shipped("Livré")).unwrap(),
            shipped_v1()[0].source
        );
        assert_eq!(
            store.effect_js(&user("Livré")).unwrap(),
            js_of(&solid_effect("00ff00"))
        );
    }

    /// Only `.ts` files with an acceptable name make the library: a temporary
    /// file, a directory or a foreign file do not.
    #[test]
    fn the_library_lists_only_effect_files() {
        let (tmp, store) = temp_store();
        let dir = effects_dir(&tmp);
        fs::create_dir_all(dir.join("dossier.ts")).unwrap();
        fs::write(dir.join("Onde.ts.tmp"), "x").unwrap();
        fs::write(dir.join("notes.txt"), "x").unwrap();
        fs::write(dir.join(" espace.ts"), "x").unwrap();
        fs::write(dir.join("Vague.ts"), "x").unwrap();

        assert_eq!(user_names(&store), ["Vague"]);
    }

    /// Two names differing only by case can sit side by side on Linux; they are
    /// one file on Windows, and one library key: the first stays.
    #[test]
    fn names_differing_only_by_case_are_listed_once() {
        let (tmp, store) = temp_store();
        let dir = effects_dir(&tmp);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("Onde.ts"), "first").unwrap();
        fs::write(dir.join("onde.ts"), "second").unwrap();

        // A case-insensitive file system already made them one file.
        if fs::read_dir(&dir).unwrap().count() == 2 {
            assert_eq!(user_names(&store), ["Onde"]);
        }
    }

    #[test]
    fn the_library_is_empty_before_any_effect() {
        let (_tmp, store) = temp_store();
        assert!(store.list_effects().unwrap().is_empty());
    }

    // ------------------------------------------------------------ names

    #[test]
    fn names_follow_the_windows_rules_everywhere() {
        let too_long = "a".repeat(MAX_NAME_LEN + 1);
        for bad in [
            "",
            "a/b",
            "a\\b",
            "C:",
            "a*b",
            "a?b",
            "\"guillemets\"",
            "<chevrons>",
            "a|b",
            " devant",
            "derrière ",
            "point.",
            ".caché",
            "CON",
            "con.txt",
            "Nul",
            "lpt1",
            "cloche\u{7}",
            too_long.as_str(),
        ] {
            assert!(validate_name(bad).is_err(), "\"{bad}\" was accepted");
        }

        let longest = "é".repeat(MAX_NAME_LEN);
        for good in [
            "Onde radiale (copie)",
            "été à l'ombre",
            "v1.2",
            "Mon effet 2",
            "console",
            longest.as_str(),
        ] {
            validate_name(good).unwrap_or_else(|e| panic!("\"{good}\": {e}"));
        }
    }

    /// The refusal must come from validation, never from the disk: a name that
    /// reached it would have been taken for an acceptable path.
    #[test]
    fn dangerous_names_never_reach_the_disk() {
        let (tmp, store) = temp_store();
        let sibling = tmp.path().join("documents").join("candeo").join("secrets");
        fs::create_dir_all(&sibling).unwrap();
        fs::write(sibling.join("x.ts"), "secret").unwrap();

        for name in [
            "..",
            "../secrets/x",
            "..\\secrets\\x",
            "C:\\Windows",
            "/etc/passwd",
            "a/b",
        ] {
            for err in [
                store.delete_effect(&user(name)).unwrap_err(),
                store.effect_source(&user(name)).unwrap_err(),
                store
                    .save_effect_source(&user(name), "x", true)
                    .unwrap_err(),
            ] {
                assert!(
                    !["effectNotFound", "unexpected"].contains(&err.code),
                    "\"{name}\" reached the disk: {err}"
                );
            }
        }
        assert_eq!(fs::read_to_string(sibling.join("x.ts")).unwrap(), "secret");
    }

    #[test]
    fn sanitized_names_are_valid() {
        let taken = BTreeSet::from(["onde".to_owned(), "onde (2)".to_owned()]);
        for wanted in [
            "Onde / Vague : v2",
            "CON",
            "  ..  ",
            "🙂🙂🙂",
            &"x".repeat(200),
            "fin.",
        ] {
            let name = free_name(&sanitize_name(wanted), &taken);
            validate_name(&name).unwrap_or_else(|e| panic!("\"{wanted}\" -> \"{name}\": {e}"));
        }
        assert_eq!(sanitize_name("Onde / Vague : v2"), "Onde - Vague - v2");
        assert_eq!(sanitize_name("CON"), "CON effect");
        assert_eq!(sanitize_name("  ..  "), "Effect");
        assert_eq!(free_name("Onde", &taken), "Onde (3)");
        assert_eq!(free_name("ONDE", &taken), "ONDE (3)");
        assert_eq!(free_name("Vague", &taken), "Vague");
    }

    // ------------------------------------------------------------ rename, delete

    /// Renaming moves the file and its cache: the effect stays compiled.
    #[test]
    fn renaming_moves_the_file_and_its_cache() {
        let (tmp, store) = temp_store();
        let js = solid_effect("00ff00");
        create_and_compile(&store, "Onde", &js);
        create_and_compile(&store, "Autre", &solid_effect("ff0000"));

        assert_eq!(
            store.rename_effect(&user("Onde"), "Vague").unwrap(),
            user("Vague")
        );
        assert!(!effects_dir(&tmp).join("Onde.ts").exists());
        assert!(!cache_file(&tmp, "Onde").exists());
        let entry = user_effect(&store, "Vague");
        assert_eq!(entry.state, EffectState::Ready);
        assert_eq!(store.effect_js(&user("Vague")).unwrap(), js_of(&js));

        let err = store.rename_effect(&user("Vague"), "autre").unwrap_err();
        assert_eq!(err.code, "effectExists");
        assert!(store.rename_effect(&user("Absent"), "Nouveau").is_err());
        assert!(store.rename_effect(&user("Vague"), "a:b").is_err());

        // Only the case changes: the same file, renamed.
        store.rename_effect(&user("Vague"), "vague").unwrap();
        assert_eq!(user_effect(&store, "vague").state, EffectState::Ready);
    }

    #[test]
    fn delete_removes_the_file_and_its_cache() {
        let (tmp, store) = temp_store();
        create_and_compile(&store, "Onde", &solid_effect("00ff00"));

        store.check_deletable(&user("Onde")).unwrap();
        assert!(
            effects_dir(&tmp).join("Onde.ts").is_file(),
            "the check took the file away"
        );
        store.delete_effect(&user("Onde")).unwrap();
        assert!(!effects_dir(&tmp).join("Onde.ts").exists());
        assert!(!cache_file(&tmp, "Onde").exists());
        assert!(user_effects(&store).is_empty());

        let err = store.delete_effect(&user("Onde")).unwrap_err();
        assert_eq!(err.code, "effectNotFound");
    }

    /// A copy is a new effect: the same source, already compiled, numbered only
    /// when the user's folder already holds its name.
    #[test]
    fn duplicating_makes_a_ready_copy_under_a_free_name() {
        let (tmp, store) = temp_store();
        let js = solid_effect("00ff00");
        create_and_compile(&store, "Onde", &js);

        let duplicate = |key: EffectKey| store.duplicate_effect(&key).unwrap();
        assert_eq!(duplicate(user("Onde")), user("Onde (2)"));
        assert_eq!(duplicate(user("Onde")), user("Onde (3)"));
        assert_eq!(duplicate(user("Onde (2)")), user("Onde (2) (2)"));

        let copy = user_effect(&store, "Onde (2)");
        assert_eq!(copy.state, EffectState::Ready);
        assert_eq!(store.effect_js(&user("Onde (2)")).unwrap(), js_of(&js));
        assert!(effects_dir(&tmp).join("Onde (3).ts").is_file());
        assert!(store.duplicate_effect(&user("Absent")).is_err());
    }

    /// A built-in's first copy keeps its name, under `user:`: nothing of that
    /// name is the user's yet. The next ones are numbered.
    #[test]
    fn a_builtins_first_copy_keeps_its_name() {
        let (_tmp, store) = temp_store();
        store.seed_shipped(&shipped_v1()).unwrap();

        let first = store.duplicate_effect(&shipped("Livré")).unwrap();
        assert_eq!(first, user("Livré"));
        assert_eq!(user_effect(&store, "Livré").kind, EffectKind::User);
        builtin(&store, "Livré");

        assert_eq!(
            store.duplicate_effect(&shipped("Livré")).unwrap(),
            user("Livré (2)")
        );
    }

    #[test]
    fn a_numbered_name_stays_valid() {
        let long = "a".repeat(MAX_NAME_LEN);
        let taken = BTreeSet::from([long.clone()]);
        let name = free_name(&long, &taken);
        validate_name(&name).unwrap_or_else(|e| panic!("\"{name}\": {e}"));
        assert!(name.ends_with(" (2)"), "name: {name}");
    }

    // ------------------------------------------------------------ migration

    /// A data folder as the directory layout left it: two effects with the same
    /// name, one whose name is not a valid file name, and settings pointing at
    /// them, at a built-in and at an effect removed by hand.
    fn plant_directory_layout(tmp: &tempfile::TempDir) {
        for (id, name, source) in [
            ("onde-circulaire", "Onde circulaire", "source circulaire"),
            ("onde-vague-v2", "Onde / Vague : v2", "source vague"),
            ("onde-circulaire-bis", "Onde circulaire", "source bis"),
        ] {
            let dir = shipped_dir(tmp).join(id);
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("source.ts"), source).unwrap();
            fs::write(dir.join("effect.js"), "compiled").unwrap();
            fs::write(dir.join("swatch.json"), "[]").unwrap();
            fs::write(
                dir.join("manifest.json"),
                format!(
                    "{{\n  \"name\": {},\n  \"description\": \"\",\n  \"params\": {{}},\n  \"apiVersion\": 1\n}}",
                    serde_json::to_string(name).unwrap()
                ),
            )
            .unwrap();
        }

        let config = tmp.path().join("config");
        fs::create_dir_all(&config).unwrap();
        fs::write(
            config.join("settings.json"),
            r#"{
              "preferences": {},
              "devices": [{ "vid": 5426, "pid": 658, "state": "adopted" }],
              "activeEffects": [
                { "vid": 5426, "pid": 658, "effect": "onde-circulaire-bis" },
                { "vid": 5426, "pid": 659, "effect": "respiration" }
              ],
              "effectParams": [
                { "vid": 5426, "pid": 658, "effect": "onde-vague-v2", "values": { "speed": 4 } },
                { "vid": 5426, "pid": 658, "effect": "disparu", "values": { "speed": 1 } }
              ]
            }"#,
        )
        .unwrap();
    }

    #[test]
    fn the_directory_layout_moves_to_named_files() {
        let (tmp, store) = temp_store();
        plant_directory_layout(&tmp);

        let renames = store.migrate_directories().unwrap();
        assert_eq!(
            renames,
            BTreeMap::from([
                ("onde-circulaire".to_owned(), "Onde circulaire".to_owned()),
                (
                    "onde-circulaire-bis".to_owned(),
                    "Onde circulaire (2)".to_owned()
                ),
                ("onde-vague-v2".to_owned(), "Onde - Vague - v2".to_owned()),
            ])
        );

        // In the folder the directories were in: `migrate_sources` moves them next.
        let dir = shipped_dir(&tmp);
        for (name, source) in [
            ("Onde circulaire", "source circulaire"),
            ("Onde circulaire (2)", "source bis"),
            ("Onde - Vague - v2", "source vague"),
        ] {
            assert_eq!(
                fs::read_to_string(dir.join(format!("{name}.ts"))).unwrap(),
                source
            );
        }
        for id in renames.keys() {
            assert!(!dir.join(id).exists(), "\"{id}\" was not removed");
        }

        let settings = store.read_settings().unwrap();
        assert_eq!(settings.version, 1);
        assert_eq!(
            settings.active_effect(VID, PID),
            Some("Onde circulaire (2)")
        );
        // Former built-in ids are the next step's: see `migrate_former_ids`.
        assert_eq!(settings.active_effect(VID, PID + 1), Some("respiration"));
        assert_eq!(
            settings.effect_params(VID, PID, "Onde - Vague - v2"),
            Some(&to_map(&[("speed", serde_json::json!(4))]))
        );
        // An id that names nothing is left as it was, not guessed.
        assert!(settings.effect_params(VID, PID, "disparu").is_some());
        assert_eq!(settings.device_state(VID, PID, None), DeviceState::Adopted);
    }

    #[test]
    fn migrating_twice_changes_nothing() {
        let (tmp, store) = temp_store();
        plant_directory_layout(&tmp);
        store.migrate_directories().unwrap();
        let settings = fs::read_to_string(tmp.path().join("config").join("settings.json")).unwrap();

        assert!(store.migrate_directories().unwrap().is_empty());
        assert_eq!(store.names(Source::Shipped).unwrap().len(), 3);
        assert_eq!(
            fs::read_to_string(tmp.path().join("config").join("settings.json")).unwrap(),
            settings
        );
    }

    /// A run interrupted after writing a file but before removing its directory:
    /// the next one recognizes the file instead of writing a second copy.
    #[test]
    fn an_interrupted_migration_does_not_duplicate_an_effect() {
        let (tmp, store) = temp_store();
        plant_directory_layout(&tmp);
        fs::write(
            shipped_dir(&tmp).join("Onde circulaire.ts"),
            "source circulaire",
        )
        .unwrap();

        store.migrate_directories().unwrap();
        let names = store.names(Source::Shipped).unwrap();
        assert_eq!(
            names,
            [
                "Onde - Vague - v2",
                "Onde circulaire",
                "Onde circulaire (2)"
            ]
        );
    }

    #[test]
    fn without_directories_the_settings_are_not_touched() {
        let (tmp, store) = temp_store();
        assert!(store.migrate_directories().unwrap().is_empty());
        assert!(!tmp.path().join("config").join("settings.json").exists());
    }

    // ------------------------------------------------------------ shipped effects

    /// Two versions of a shipped effect, to watch an update happen.
    fn shipped_v1() -> [Shipped; 1] {
        [Shipped {
            name: "Livré",
            former_id: Some("livre"),
            source: "export default { render() {} } // v1",
        }]
    }

    fn shipped_v2() -> [Shipped; 1] {
        [Shipped {
            name: "Livré",
            former_id: Some("livre"),
            source: "export default { render() {} } // v2",
        }]
    }

    #[test]
    fn a_first_launch_copies_every_shipped_effect() {
        let (tmp, store) = temp_store();

        let seeding = store.seed_shipped(&crate::shipped::ALL).unwrap();
        assert_eq!(seeding.copied, crate::shipped::ALL.len());

        let settings = store.read_settings().unwrap();
        assert_eq!(settings.version, SETTINGS_VERSION);
        for s in &crate::shipped::ALL {
            assert_eq!(
                fs::read_to_string(shipped_dir(&tmp).join(format!("{}.ts", s.name))).unwrap(),
                s.source
            );
            assert_eq!(
                settings.shipped_effects.get(s.name),
                Some(&Some(sha256_hex(s.source.as_bytes())))
            );
        }
        let library = store.list_effects().unwrap();
        assert_eq!(library.len(), crate::shipped::ALL.len());
        assert!(library.iter().all(|e| e.kind == EffectKind::Builtin));
        assert!(library.iter().all(|e| e.id.starts_with("shipped:")));
        assert!(!effects_dir(&tmp).exists(), "the user's folder was created");
        // Copied, not compiled: the window has them compiled at startup.
        assert!(library.iter().all(|e| e.state == EffectState::Stale));

        // And the next launch finds nothing to do.
        assert_eq!(
            store.seed_shipped(&crate::shipped::ALL).unwrap(),
            Seeding::default()
        );
    }

    /// A shipped effect is its code and nothing else: pasted into a new effect of
    /// one's own, or duplicated from the gallery, it gives the same effect — the
    /// same settings, description, inputs, swatch and state. Nothing the gallery
    /// shows, a setting following a signal included, is kept for shipped effects
    /// alone; only the section they are listed in differs.
    #[test]
    fn every_shipped_effect_is_its_code_and_nothing_else() {
        let (tmp, store) = temp_store();
        store.seed_shipped(&crate::shipped::ALL).unwrap();
        fs::create_dir_all(effects_dir(&tmp)).unwrap();

        for s in &crate::shipped::ALL {
            let hash = sha256_hex(s.source.as_bytes());
            let shipped = store
                .compile_effect(&EffectKey::shipped(s.name), &hash)
                .unwrap();

            let pasted_name = format!("Pasted {}", s.name);
            fs::write(
                effects_dir(&tmp).join(format!("{pasted_name}.ts")),
                s.source,
            )
            .unwrap();
            let pasted = store
                .compile_effect(&EffectKey::user(&pasted_name), &hash)
                .unwrap();

            let copy = store
                .duplicate_effect(&EffectKey::shipped(s.name))
                .unwrap()
                .to_string();
            let duplicated = store
                .list_effects()
                .unwrap()
                .into_iter()
                .find(|e| e.id == copy)
                .unwrap_or_else(|| panic!("{}: the copy is not listed", s.name));

            for (how, other) in [("pasted", &pasted), ("duplicated", &duplicated)] {
                let what = format!("{}, {how}", s.name);
                assert_eq!(other.kind, EffectKind::User, "{what}");
                assert_eq!(other.state, shipped.state, "{what}: state");
                assert_eq!(other.error, shipped.error, "{what}: error");
                assert_eq!(
                    serde_json::to_value(&other.swatch).unwrap(),
                    serde_json::to_value(&shipped.swatch).unwrap(),
                    "{what}: swatch"
                );
                assert_eq!(
                    Manifest {
                        name: shipped.manifest.name.clone(),
                        ..other.manifest.clone()
                    },
                    shipped.manifest,
                    "{what}: manifest"
                );
            }
        }
    }

    /// An update never overwrites a line someone wrote: only a copy that still
    /// has the hash recorded when it was copied is replaced.
    #[test]
    fn an_unchanged_copy_is_updated_and_a_modified_one_is_not() {
        let (tmp, store) = temp_store();
        let file = shipped_dir(&tmp).join("Livré.ts");

        store.seed_shipped(&shipped_v1()).unwrap();
        let seeding = store.seed_shipped(&shipped_v2()).unwrap();
        assert_eq!(seeding.updated, 1);
        assert_eq!(fs::read_to_string(&file).unwrap(), shipped_v2()[0].source);

        fs::write(&file, "export default { render() {} } // mine").unwrap();
        let seeding = store
            .seed_shipped(&[Shipped {
                name: "Livré",
                former_id: Some("livre"),
                source: "export default { render() {} } // v3",
            }])
            .unwrap();
        assert_eq!(seeding, Seeding::default());
        assert_eq!(
            fs::read_to_string(&file).unwrap(),
            "export default { render() {} } // mine"
        );
        // Modified, it is still the shipped one.
        assert_eq!(user_effects(&store).len(), 0);
    }

    /// An update stopped after the files, before `settings.json`: the next start
    /// finds this version's file under the former hash.
    #[test]
    fn an_update_cut_short_is_taken_up_at_the_next_start() {
        let (_tmp, store) = temp_store();
        store.migrate(&shipped_v1()).unwrap();
        let before = store.read_settings().unwrap();
        store.migrate(&shipped_v2()).unwrap();
        store.write_settings(&before).unwrap();
        assert!(builtin(&store, "Livré").modified, "the state left behind");

        let (_, seeding) = store.migrate(&shipped_v2()).unwrap();

        assert_eq!(seeding, Seeding::default(), "nothing left to write");
        assert!(!builtin(&store, "Livré").modified);
        // And the versions after it update it.
        let (_, seeding) = store.migrate(&shipped_v1()).unwrap();
        assert_eq!(seeding.updated, 1);
    }

    /// A shipped effect someone deleted in the folder does not come back by
    /// itself; renamed there, it is not Candeo's any more, and moves to the
    /// user's folder.
    #[test]
    fn a_deleted_or_renamed_copy_never_comes_back() {
        let (tmp, store) = temp_store();
        store.seed_shipped(&shipped_v1()).unwrap();
        fs::remove_file(shipped_dir(&tmp).join("Livré.ts")).unwrap();
        assert_eq!(
            store.seed_shipped(&shipped_v2()).unwrap(),
            Seeding::default()
        );
        assert!(!shipped_dir(&tmp).join("Livré.ts").exists());

        let (tmp, store) = temp_store();
        store.seed_shipped(&shipped_v1()).unwrap();
        fs::rename(
            shipped_dir(&tmp).join("Livré.ts"),
            shipped_dir(&tmp).join("Le mien.ts"),
        )
        .unwrap();
        let (_, seeding) = store.migrate(&shipped_v2()).unwrap();
        assert_eq!(seeding, Seeding::default());
        assert!(!shipped_dir(&tmp).join("Livré.ts").exists());
        assert!(effects_dir(&tmp).join("Le mien.ts").is_file());
        assert_eq!(user_effect(&store, "Le mien").kind, EffectKind::User);
    }

    /// A file of the user's among the shipped effects, under a shipped effect's
    /// name, moves to the user's folder, and the shipped effect is copied then.
    /// Without a record it is theirs, even when its text is the shipped one.
    #[test]
    fn a_users_file_with_a_shipped_name_moves_to_the_users_folder() {
        for text in ["mine", shipped_v1()[0].source] {
            let (tmp, store) = temp_store();
            fs::create_dir_all(shipped_dir(&tmp)).unwrap();
            fs::write(shipped_dir(&tmp).join("Livré.ts"), text).unwrap();

            let (_, seeding) = store.migrate(&shipped_v1()).unwrap();
            assert_eq!(seeding.copied, 1);
            assert_eq!(
                fs::read_to_string(effects_dir(&tmp).join("Livré.ts")).unwrap(),
                text
            );
            assert_eq!(
                fs::read_to_string(shipped_dir(&tmp).join("Livré.ts")).unwrap(),
                shipped_v1()[0].source
            );
            builtin(&store, "Livré");
            assert_eq!(user_effect(&store, "Livré").kind, EffectKind::User);
        }
    }

    fn builtin(store: &Store, name: &str) -> EffectEntry {
        store
            .list_effects()
            .unwrap()
            .into_iter()
            .find(|e| e.id == shipped(name).to_string() && e.kind == EffectKind::Builtin)
            .unwrap_or_else(|| panic!("\"{name}\" is not a listed built-in"))
    }

    #[test]
    fn a_builtin_is_not_deleted_renamed_or_saved_over() {
        let (tmp, store) = temp_store();
        store.seed_shipped(&shipped_v1()).unwrap();
        let effect = shipped("Livré");

        let codes = [
            store.delete_effect(&effect).unwrap_err().code,
            store.rename_effect(&effect, "Le mien").unwrap_err().code,
            store
                .save_effect_source(&effect, "mine", false)
                .unwrap_err()
                .code,
        ];
        assert_eq!(
            codes,
            ["builtinNotDeleted", "builtinNotRenamed", "builtinNotSaved"]
        );
        assert_eq!(
            fs::read_to_string(shipped_dir(&tmp).join("Livré.ts")).unwrap(),
            shipped_v1()[0].source
        );

        // Duplicating is how it becomes someone's own.
        let copy = store.duplicate_effect(&effect).unwrap();
        store.save_effect_source(&copy, "mine", false).unwrap();
        let renamed = store.rename_effect(&copy, "Le mien").unwrap();
        store.delete_effect(&renamed).unwrap();
    }

    #[test]
    fn a_builtin_edited_in_the_folder_is_marked_and_restored() {
        let (tmp, store) = temp_store();
        let file = shipped_dir(&tmp).join("Livré.ts");
        store.seed_shipped(&shipped_v1()).unwrap();
        assert!(!builtin(&store, "Livré").modified);

        fs::write(&file, "export default { render() {} } // mine").unwrap();
        assert!(builtin(&store, "Livré").modified);

        store.restore_shipped(&shipped_v1(), "Livré").unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), shipped_v1()[0].source);
        assert!(!builtin(&store, "Livré").modified);
    }

    #[test]
    fn a_missing_builtin_comes_back_on_request_and_is_updated_again() {
        let (tmp, store) = temp_store();
        store.seed_shipped(&shipped_v1()).unwrap();
        assert!(store.missing_shipped(&shipped_v1()).unwrap().is_empty());

        fs::remove_file(shipped_dir(&tmp).join("Livré.ts")).unwrap();
        assert_eq!(store.missing_shipped(&shipped_v1()).unwrap(), ["Livré"]);

        store.restore_shipped(&shipped_v1(), "Livré").unwrap();
        assert!(store.missing_shipped(&shipped_v1()).unwrap().is_empty());
        assert!(!builtin(&store, "Livré").modified);
        assert_eq!(store.seed_shipped(&shipped_v2()).unwrap().updated, 1);
    }

    /// An effect of the user's named after a missing built-in lives in another
    /// folder: the built-in stays missing, and restoring it touches neither.
    #[test]
    fn a_users_effect_named_after_a_missing_builtin_does_not_hide_it() {
        let (tmp, store) = temp_store();
        store.seed_shipped(&shipped_v1()).unwrap();
        fs::remove_file(shipped_dir(&tmp).join("Livré.ts")).unwrap();
        store
            .save_effect_source(&user("Livré"), "mine", true)
            .unwrap();

        assert_eq!(store.missing_shipped(&shipped_v1()).unwrap(), ["Livré"]);
        store.restore_shipped(&shipped_v1(), "Livré").unwrap();
        assert_eq!(
            fs::read_to_string(effects_dir(&tmp).join("Livré.ts")).unwrap(),
            "mine"
        );
        assert!(!builtin(&store, "Livré").modified);
    }

    #[test]
    fn only_shipped_effects_are_restored() {
        let (_tmp, store) = temp_store();
        let err = store.restore_shipped(&shipped_v1(), "Autre").unwrap_err();
        assert_eq!(err.code, "notBuiltin");
    }

    /// No longer shipped, it moves to the user's folder, with what refers to it.
    #[test]
    fn an_effect_no_longer_shipped_becomes_the_users() {
        let (tmp, store) = temp_store();
        store.migrate(&shipped_v1()).unwrap();
        let mut settings = store.read_settings().unwrap();
        settings.set_active_effect(VID, PID, Some("shipped:Livré"));
        store.write_settings(&settings).unwrap();

        store.migrate(&[]).unwrap();

        let settings = store.read_settings().unwrap();
        assert!(settings.shipped_effects.is_empty());
        assert_eq!(settings.active_effect(VID, PID), Some("user:Livré"));
        assert!(!shipped_dir(&tmp).join("Livré.ts").exists());
        assert_eq!(user_effect(&store, "Livré").kind, EffectKind::User);
        store.delete_effect(&user("Livré")).unwrap();
    }

    #[test]
    fn a_compiled_builtin_is_still_listed_as_one() {
        let (_tmp, store) = temp_store();
        store.seed_shipped(&shipped_v1()).unwrap();
        let hash = sha256_hex(shipped_v1()[0].source.as_bytes());

        let entry = store.compile_effect(&shipped("Livré"), &hash).unwrap();

        assert_eq!(entry.kind, EffectKind::Builtin);
        assert_eq!(entry.id, "shipped:Livré");
    }

    #[test]
    fn reset_keeps_the_record_of_shipped_effects() {
        let (_tmp, store) = temp_store();
        store.seed_shipped(&shipped_v1()).unwrap();

        store.reset_settings().unwrap();

        assert_eq!(
            store.seed_shipped(&shipped_v1()).unwrap(),
            Seeding::default()
        );
        builtin(&store, "Livré");
    }

    #[test]
    fn former_builtin_ids_move_to_names_once() {
        let (tmp, store) = temp_store();
        let config = tmp.path().join("config");
        fs::create_dir_all(&config).unwrap();
        fs::write(
            config.join("settings.json"),
            r#"{
              "version": 1,
              "activeEffects": [{ "vid": 5426, "pid": 658, "effect": "onde-matricielle" }],
              "effectParams": [
                { "vid": 5426, "pid": 658, "effect": "respiration", "values": { "period": 7 } },
                { "vid": 5426, "pid": 658, "effect": "Mon effet", "values": { "speed": 1 } }
              ]
            }"#,
        )
        .unwrap();

        let renames = store.migrate_former_ids(&crate::shipped::ALL).unwrap();
        assert_eq!(
            renames.get("respiration").map(String::as_str),
            Some("Breathing")
        );

        let settings = store.read_settings().unwrap();
        assert_eq!(settings.version, 2);
        assert_eq!(settings.active_effect(VID, PID), Some("Diagonal wave"));
        assert!(settings.effect_params(VID, PID, "Breathing").is_some());
        assert!(settings.effect_params(VID, PID, "Mon effet").is_some());

        assert!(store
            .migrate_former_ids(&crate::shipped::ALL)
            .unwrap()
            .is_empty());
    }

    /// Every step together, on a folder of the directory layout: the library the
    /// application starts with afterwards.
    #[test]
    fn an_old_installation_is_brought_up_to_date() {
        let (tmp, store) = temp_store();
        plant_directory_layout(&tmp);

        let (renames, seeding) = store.migrate(&crate::shipped::ALL).unwrap();
        // Directory ids and names, each to the key it became, for the drafts.
        assert_eq!(
            renames.get("onde-circulaire").map(String::as_str),
            Some("user:Onde circulaire")
        );
        assert_eq!(
            renames.get("respiration").map(String::as_str),
            Some("shipped:Breathing")
        );
        assert_eq!(
            renames.get("Onde circulaire").map(String::as_str),
            Some("user:Onde circulaire")
        );
        assert_eq!(seeding.copied, crate::shipped::ALL.len());

        let settings = store.read_settings().unwrap();
        assert_eq!(settings.version, SETTINGS_VERSION);
        assert_eq!(
            settings.active_effect(VID, PID),
            Some("user:Onde circulaire (2)")
        );
        assert_eq!(
            settings.active_effect(VID, PID + 1),
            Some("shipped:Breathing")
        );
        // A name that designated nothing stays missing, as one of the user's.
        assert!(settings.effect_params(VID, PID, "user:disparu").is_some());
        assert_eq!(
            store.list_effects().unwrap().len(),
            3 + crate::shipped::ALL.len()
        );
        assert_eq!(
            user_names(&store),
            [
                "Onde - Vague - v2",
                "Onde circulaire",
                "Onde circulaire (2)"
            ]
        );
        // Nothing but Candeo's files stays among the shipped effects.
        assert_eq!(
            store.names(Source::Shipped).unwrap().len(),
            crate::shipped::ALL.len()
        );

        // And the next launch finds nothing to do.
        let settings = store.read_settings().unwrap();
        let (renames, seeding) = store.migrate(&crate::shipped::ALL).unwrap();
        assert!(renames.is_empty());
        assert_eq!(seeding, Seeding::default());
        assert_eq!(store.read_settings().unwrap(), settings);
    }

    /// Version 2 of an installation: every effect in one folder, referenced by
    /// its name, with a compiled cache.
    #[test]
    fn a_version_2_folder_is_split_by_source() {
        let (tmp, store) = temp_store();
        let config = tmp.path().join("config");
        fs::create_dir_all(&config).unwrap();
        fs::create_dir_all(shipped_dir(&tmp)).unwrap();
        let shipped_source = shipped_v1()[0].source;
        fs::write(shipped_dir(&tmp).join("Livré.ts"), shipped_source).unwrap();
        fs::write(shipped_dir(&tmp).join("Mon effet.ts"), "mine").unwrap();
        let old_cache = tmp.path().join("cache").join("effects");
        fs::create_dir_all(&old_cache).unwrap();
        fs::write(old_cache.join("Mon effet.json"), "{}").unwrap();
        fs::write(
            config.join("settings.json"),
            format!(
                r#"{{
                  "version": 2,
                  "activeEffects": [
                    {{ "vid": 5426, "pid": 658, "effect": "Mon effet" }},
                    {{ "vid": 5426, "pid": 659, "effect": "Livré" }}
                  ],
                  "effectParams": [{{ "vid": 5426, "pid": 658, "effect": "Livré", "values": {{ "speed": 2 }} }}],
                  "shippedEffects": {{ "Livré": "{}" }}
                }}"#,
                sha256_hex(shipped_source.as_bytes())
            ),
        )
        .unwrap();

        let (renames, _) = store.migrate(&shipped_v1()).unwrap();
        assert_eq!(
            renames,
            BTreeMap::from([
                ("Livré".to_owned(), "shipped:Livré".to_owned()),
                ("Mon effet".to_owned(), "user:Mon effet".to_owned()),
            ])
        );

        assert_eq!(
            fs::read_to_string(effects_dir(&tmp).join("Mon effet.ts")).unwrap(),
            "mine"
        );
        assert!(!shipped_dir(&tmp).join("Mon effet.ts").exists());
        assert!(
            !old_cache.join("Mon effet.json").exists(),
            "the flat cache was kept"
        );
        let settings = store.read_settings().unwrap();
        assert_eq!(settings.version, 3);
        assert_eq!(settings.active_effect(VID, PID), Some("user:Mon effet"));
        assert_eq!(settings.active_effect(VID, PID + 1), Some("shipped:Livré"));
        assert!(settings.effect_params(VID, PID, "shipped:Livré").is_some());
        builtin(&store, "Livré");
        assert_eq!(user_effect(&store, "Mon effet").state, EffectState::Stale);
    }

    /// A run interrupted after copying a file to the user's folder, before
    /// removing it from the shipped one: the next run recognizes the copy.
    #[test]
    fn an_interrupted_move_does_not_duplicate_an_effect() {
        let (tmp, store) = temp_store();
        fs::create_dir_all(shipped_dir(&tmp)).unwrap();
        fs::create_dir_all(effects_dir(&tmp)).unwrap();
        fs::write(shipped_dir(&tmp).join("Mon effet.ts"), "mine").unwrap();
        fs::write(effects_dir(&tmp).join("Mon effet.ts"), "mine").unwrap();

        store.migrate_sources().unwrap();

        assert_eq!(user_names(&store), ["Mon effet"]);
        assert!(!shipped_dir(&tmp).join("Mon effet.ts").exists());
    }

    /// A file written before the version field reads as version 0 — not as the
    /// current version the defaults carry, which would skip the migration.
    #[test]
    fn a_file_without_version_reads_as_version_zero() {
        let (tmp, store) = temp_store();
        let config = tmp.path().join("config");
        fs::create_dir_all(&config).unwrap();
        fs::write(config.join("settings.json"), r#"{"devices":[]}"#).unwrap();

        assert_eq!(store.read_settings().unwrap().version, 0);
        assert_eq!(Settings::default().version, SETTINGS_VERSION);
    }

    #[test]
    fn without_a_file_settings_are_the_default() {
        let (_tmp, store) = temp_store();
        assert_eq!(store.read_settings().unwrap(), Settings::default());
    }

    /// An error names the file it is about, without the home directory: it is
    /// logged, and the log goes into bug reports. The temporary folder sits in
    /// the home directory on Windows.
    #[test]
    fn an_error_names_its_file_without_the_home_directory() {
        let (tmp, store) = temp_store();
        let config = tmp.path().join("config");
        fs::create_dir_all(&config).unwrap();
        fs::write(config.join("settings.json"), "{ not json").unwrap();

        let message = store.read_settings().unwrap_err().to_string();
        assert!(message.contains("settings.json"), "{message}");
        let home = std::env::var(if cfg!(windows) { "USERPROFILE" } else { "HOME" });
        if let Some(home) = home.ok().filter(|h| !h.is_empty()) {
            assert!(!message.contains(&home), "{message}");
        }
    }

    /// The default keeps no entry: the file says only what someone chose.
    #[test]
    fn choosing_the_default_definition_removes_the_choice() {
        let mut settings = Settings::default();
        settings.choose_definition(0x187c, 0x0551, Some("a.json"));
        settings.choose_definition(0x187c, 0x0551, Some("b.json"));
        assert_eq!(
            settings.definition_choices(),
            crate::catalog::Choices::from([((0x187c, 0x0551), "b.json".to_owned())])
        );
        settings.choose_definition(0x187c, 0x0551, None);
        assert!(settings.definitions.is_empty());
        let json = serde_json::to_value(&settings).unwrap();
        assert!(json.get("definitions").is_none());
    }

    #[test]
    fn settings_round_trip() {
        let (tmp, store) = temp_store();
        let settings = Settings {
            version: SETTINGS_VERSION,
            preferences: Preferences {
                log_level: Some(LogLevel::Debug),
                language: LanguageSetting::Chosen(Language::Fr),
                resume_effects: false,
                log_files_kept: 30,
                theme: Theme::Light,
                check_for_updates: false,
                automations_paused: true,
                kept: BTreeMap::new(),
                unknown: serde_json::Map::new(),
            },
            devices: vec![DeviceRecord {
                vid: 0x1532,
                pid: 0x0292,
                fingerprint: Some(crate::journal::fingerprint("XY01")),
                legacy_serial: None,
                state: DeviceState::Adopted,
                brightness: Some(128),
                dimming: None,
                kept_state: None,
                unknown: serde_json::Map::new(),
            }],
            definitions: vec![DefinitionChoice {
                vid: 0x1532,
                pid: 0x0292,
                file: "mine.json".into(),
            }],
            active_effects: vec![ActiveEffectRecord {
                vid: 0x1532,
                pid: 0x0292,
                effect: "onde".into(),
            }],
            effect_params: vec![EffectParamsRecord {
                vid: 0x1532,
                pid: 0x0292,
                effect: "respiration".into(),
                values: to_map(&[("period", serde_json::json!(12.5))]),
                bindings: [("period".to_string(), "signal:tempo".to_string())].into(),
            }],
            split_devices: vec![SplitDeviceRecord {
                vid: 0x187c,
                pid: 0x0550,
                regions: vec![RegionRecord {
                    region: "lid".into(),
                    effect: Some("shipped:Rain".into()),
                    dimming: Some(Dimming {
                        source: "sound:bass".into(),
                        floor: 30,
                    }),
                }],
                effect_params: vec![RegionEffectParamsRecord {
                    region: "lid".into(),
                    effect: "shipped:Rain".into(),
                    values: to_map(&[("speed", serde_json::json!(2))]),
                    bindings: crate::runtime::Bindings::new(),
                }],
            }],
            presets: vec![crate::presets::PresetRecord {
                effect: "shipped:Rain".into(),
                name: "Storm".into(),
                values: to_map(&[("speed", serde_json::json!(3))]),
                bindings: [("hue".to_string(), "sound:tone".to_string())].into(),
                unknown: serde_json::Map::new(),
            }],
            layers: serde_json::from_value(serde_json::json!([{
                "vid": 5426, "pid": 658,
                "stack": [{
                    "id": "l1",
                    "effect": "shipped:Equalizer",
                    "values": { "bands": 16 },
                    "mask": { "group": "numberRow" },
                    "follows": { "source": "sound:volume", "floor": 0 }
                }, {
                    "id": "l2",
                    "effect": "shipped:Breathing",
                    "mask": { "saved": "k1" },
                    "blend": "cover",
                    "opacity": 80
                }]
            }]))
            .unwrap(),
            saved_layers: serde_json::from_value(serde_json::json!([{
                "name": "CI on Escape",
                "effect": "shipped:Breathing",
                "values": { "speed": 1 },
                "mask": { "group": "escape" },
                "blend": "cover"
            }]))
            .unwrap(),
            saved_masks: serde_json::from_value(serde_json::json!([
                { "id": "k1", "name": "Game keys", "keys": ["11", "1e", "1f", "20"] },
                { "id": "k2", "name": "Lid logo", "vid": 6268, "pid": 1360, "lights": [3, 7] }
            ]))
            .unwrap(),
            scenes: vec![serde_json::json!({
                "name": "Calm", "vid": 5426, "pid": 658, "effect": "shipped:Rain",
                "values": { "speed": 2 }
            })],
            shipped_effects: BTreeMap::from([
                ("Breathing".to_owned(), Some("abc".to_owned())),
                ("Sweep".to_owned(), None),
            ]),
            rules: vec![serde_json::json!({
                "id": "hourly", "name": "Hourly clock", "enabled": true,
                "devices": [{ "vid": 5426, "pid": 658 }],
                "when": { "kind": "cron", "expr": "0 * * * *" },
                "show": { "effect": "shipped:Clock", "params": {} },
                "for": { "seconds": 10 }
            })],
            signals: crate::signals::SignalsConfig {
                enabled: true,
                port: 7400,
                token: "0f".repeat(32),
                interfaces: vec!["Wi-Fi".into()],
                game_token: "ab".repeat(32),
                valve_games: true,
            },
            mcp: crate::mcp::McpConfig {
                enabled: true,
                lighting_without_asking: true,
                unknown: serde_json::Map::new(),
            },
            sound: crate::audio::analysis::Tuning {
                gain: 1.5,
                sensitivity: 0.7,
            },
            legacy_log_level: None,
            unknown: serde_json::Map::new(),
        };

        store.write_settings(&settings).unwrap();
        assert_eq!(store.read_settings().unwrap(), settings);
        assert!(
            tmp.path().join("config").join("settings.json").is_file(),
            "settings go to the configuration directory, not the data directory"
        );
    }

    #[test]
    fn a_setting_missing_from_the_file_takes_its_default() {
        let (tmp, store) = temp_store();
        let config = tmp.path().join("config");
        fs::create_dir_all(&config).unwrap();
        fs::write(
            config.join("settings.json"),
            r#"{"devices":[{"vid":5426,"pid":658,"state":"adopted","brightness":10}]}"#,
        )
        .unwrap();

        let settings = store.read_settings().unwrap();
        assert_eq!(settings.brightness(VID, PID, None), 10);
        assert_eq!(settings.active_effect(VID, PID), None);
        assert_eq!(settings.preferences, Preferences::default());
        assert!(settings.rules.is_empty(), "a file from before automations");
    }

    /// A rule edited by hand into nonsense costs that rule, not the file: the
    /// settings still read, the rule keeps what was written, and says why it
    /// does nothing.
    #[test]
    fn an_unreadable_rule_does_not_make_the_settings_unreadable() {
        let (tmp, store) = temp_store();
        let config = tmp.path().join("config");
        fs::create_dir_all(&config).unwrap();
        fs::write(
            config.join("settings.json"),
            r#"{
              "devices": [{"vid":5426,"pid":658,"state":"adopted"}],
              "rules": [
                {"id": "odd", "when": "whenever", "show": 12},
                {"id": "hourly", "enabled": true, "devices": [{"vid":5426,"pid":658}],
                 "when": {"kind":"cron","expr":"0 * * * *"}, "show": {"effect":"shipped:Clock"}}
              ]
            }"#,
        )
        .unwrap();

        let settings = store.read_settings().expect("the file still reads");
        assert_eq!(settings.rules.len(), 2, "both kept as written");
        let rules = settings.rules();
        assert!(rules[0].is_err());
        assert_eq!(rules[1].as_ref().expect("the good one").id, "hourly");

        store.write_settings(&settings).unwrap();
        let written = fs::read_to_string(config.join("settings.json")).unwrap();
        assert!(
            written.contains("whenever"),
            "the broken rule is written back, not dropped"
        );
    }

    /// **The three single-device leftovers are gone from the file.** Keeping them
    /// would have produced a `settings.json` describing one active effect, one
    /// chosen device and one brightness level, while the engine has run one per
    /// device since issue #26.
    #[test]
    fn the_file_no_longer_has_single_device_fields() {
        let (_tmp, store) = temp_store();
        let mut settings = Settings::default();
        settings.set_device_state(VID, PID, Some("XY01"), DeviceState::Adopted);
        settings.set_active_effect(VID, PID, Some("onde"));
        settings.set_brightness(VID, PID, Some("XY01"), 40);
        store.write_settings(&settings).unwrap();

        let json = serde_json::to_string(&settings).unwrap();
        for dead in [r#""activeEffect""#, r#""device":"#, r#""brightness":40,"#] {
            assert!(!json.contains(dead), "\"{dead}\" remains: {json}");
        }
        // What replaces them is there, and indexed by device.
        assert!(json.contains(r#""activeEffects":[{"vid":5426,"pid":658,"effect":"onde"}]"#));
        assert!(json.contains(r#""brightness":40"#));
    }

    /// Brightness is a decision **of the device**: two keyboards do not share a
    /// level, and that is the whole point of the move.
    #[test]
    fn brightness_is_stored_per_device() {
        let mut settings = Settings::default();
        settings.set_device_state(VID, PID, Some("XY01"), DeviceState::Adopted);
        settings.set_device_state(VID, PID + 1, Some("ZZ02"), DeviceState::Adopted);

        assert!(settings.set_brightness(VID, PID, Some("XY01"), 40));
        assert_eq!(settings.brightness(VID, PID, Some("XY01")), 40);
        assert_eq!(
            settings.brightness(VID, PID + 1, Some("ZZ02")),
            DEFAULT_BRIGHTNESS,
            "the first device's level spilled over onto the second"
        );

        // Nothing new: no file rewrite for the same value.
        assert!(!settings.set_brightness(VID, PID, Some("XY01"), 40));
    }

    fn following(source: &str) -> Dimming {
        Dimming {
            source: source.into(),
            floor: 20,
        }
    }

    /// What a brightness follows is kept per device, survives a reload, and
    /// going back to nothing leaves no entry that decides nothing (§2.2.2).
    #[test]
    fn what_a_brightness_follows_is_kept_per_device() {
        let (_tmp, store) = temp_store();
        let mut settings = Settings::default();

        assert!(settings.set_dimming(VID, PID, None, Some(following("sound:bass"))));
        assert!(!settings.set_dimming(VID, PID, None, Some(following("sound:bass"))));
        assert_eq!(
            settings.dimmings().get(&(
                DeviceRef {
                    vid: VID,
                    pid: PID + 1
                },
                None
            )),
            None
        );
        store.write_settings(&settings).unwrap();

        let mut reloaded = store.read_settings().unwrap();
        assert_eq!(
            reloaded
                .dimmings()
                .get(&(DeviceRef { vid: VID, pid: PID }, None)),
            Some(&following("sound:bass"))
        );

        assert!(reloaded.set_dimming(VID, PID, None, None));
        assert!(
            reloaded.devices.is_empty(),
            "an entry that no longer decides anything stayed: {:?}",
            reloaded.devices
        );
    }

    /// A source edited by hand into one nothing reads is left out at startup,
    /// rather than refused at every frame.
    #[test]
    fn a_stored_source_nothing_reads_is_left_out() {
        let mut settings = Settings::default();
        settings.set_dimming(VID, PID, None, Some(following("sound:pitch")));
        assert!(settings.dimmings().is_empty());
    }

    /// The engine is handed each region's follow beside the device's own, which
    /// the split leaves as it was (`regions.md` §4).
    #[test]
    fn the_regions_follows_go_to_the_engine_beside_the_device_s() {
        let mut settings = Settings::default();
        settings.set_dimming(VID, PID, None, Some(following("sound:bass")));
        settings.set_split(VID, PID, Some(&["keyboard", "lid"]));
        settings.set_region_dimming(VID, PID, "lid", Some(following("system:cpuTemp")));
        settings.set_region_dimming(VID, PID, "keyboard", None);

        let device = DeviceRef { vid: VID, pid: PID };
        let all = settings.dimmings();
        assert_eq!(all.len(), 2, "{all:?}");
        assert_eq!(all[&(device, None)], following("sound:bass"));
        assert_eq!(
            all[&(device, Some("lid".to_owned()))],
            following("system:cpuTemp")
        );
    }

    /// The default is not written, and going back to the maximum is what
    /// **removes**: the counterpart of "restore the declared values" on the
    /// effects side.
    #[test]
    fn default_brightness_leaves_no_entry() {
        let mut settings = Settings::default();

        // On a device we keep nothing about: no entry is created.
        assert!(!settings.set_brightness(VID, PID, None, DEFAULT_BRIGHTNESS));
        assert!(settings.devices.is_empty());

        // Set then brought back to the maximum: the entry appears then
        // disappears, because that was all it kept.
        assert!(settings.set_brightness(VID, PID, None, 40));
        assert_eq!(settings.devices.len(), 1);
        assert!(settings.set_brightness(VID, PID, None, DEFAULT_BRIGHTNESS));
        assert!(
            settings.devices.is_empty(),
            "an entry that no longer decides anything stayed: {:?}",
            settings.devices
        );

        // But an adoption decision does keep the entry.
        settings.set_device_state(VID, PID, None, DeviceState::Ignored);
        settings.set_brightness(VID, PID, None, 40);
        settings.set_brightness(VID, PID, None, DEFAULT_BRIGHTNESS);
        assert_eq!(settings.devices.len(), 1);
        assert_eq!(settings.device_state(VID, PID, None), DeviceState::Ignored);
    }

    /// The applied effect is an indexed list, not a scalar: two keyboards carry
    /// two effects, which is exactly what the engine does.
    #[test]
    fn the_applied_effect_is_stored_per_device() {
        let mut settings = Settings::default();

        assert!(settings.set_active_effect(VID, PID, Some("onde")));
        assert!(settings.set_active_effect(VID, PID + 1, Some("respiration")));
        assert_eq!(settings.active_effect(VID, PID), Some("onde"));
        assert_eq!(settings.active_effect(VID, PID + 1), Some("respiration"));

        // Starting the same effect again does not rewrite the file: it is a
        // double-click.
        assert!(!settings.set_active_effect(VID, PID, Some("onde")));
        // Switching effects replaces the entry, it does not stack a second one.
        assert!(settings.set_active_effect(VID, PID, Some("balayage")));
        assert_eq!(settings.active_effects.len(), 2);

        // Stopping forgets, rather than leaving an id that describes nothing.
        assert!(settings.set_active_effect(VID, PID, None));
        assert_eq!(settings.active_effect(VID, PID), None);
        assert_eq!(settings.active_effects.len(), 1);
        assert!(!settings.set_active_effect(VID, PID, None));
    }

    /// The log level **survives a restart** — the trade-off chosen for whoever
    /// tracks a bug at startup — but as long as nobody has changed it, it does not
    /// appear in the file: writing the default would suggest a decision where
    /// there was none.
    #[test]
    fn log_level_is_kept_and_written_only_when_chosen() {
        let (tmp, store) = temp_store();
        let settings_path = tmp.path().join("config").join("settings.json");

        store.write_settings(&Settings::default()).unwrap();
        let written = fs::read_to_string(&settings_path).unwrap();
        assert!(
            !written.contains("logLevel"),
            "the default was written: {written}"
        );

        let settings = Settings {
            preferences: Preferences {
                log_level: Some(LogLevel::Trace),
                ..Preferences::default()
            },
            ..Settings::default()
        };
        store.write_settings(&settings).unwrap();
        assert!(fs::read_to_string(&settings_path)
            .unwrap()
            .contains(r#""logLevel": "trace""#));
        assert_eq!(
            store.read_settings().unwrap().preferences.log_level,
            Some(LogLevel::Trace)
        );
    }

    /// The language follows the system until someone chooses, and only a choice
    /// is written.
    #[test]
    fn the_language_is_written_only_when_chosen() {
        let (tmp, store) = temp_store();
        let file = tmp.path().join("config").join("settings.json");
        store.write_settings(&Settings::default()).unwrap();
        assert!(!fs::read_to_string(&file).unwrap().contains("language"));

        let mut settings = store.read_settings().unwrap();
        settings.preferences.language = LanguageSetting::Chosen(Language::En);
        store.write_settings(&settings).unwrap();
        assert!(fs::read_to_string(&file)
            .unwrap()
            .contains(r#""language": "en""#));
        assert_eq!(
            store.read_settings().unwrap().preferences.language,
            LanguageSetting::Chosen(Language::En)
        );
    }

    /// Each language by the code `settings.json` holds, both ways.
    #[test]
    fn each_language_is_read_and_written_by_its_code() {
        let (tmp, store) = temp_store();
        let config = tmp.path().join("config");
        fs::create_dir_all(&config).unwrap();
        let file = config.join("settings.json");
        for (code, language) in [
            ("en", Language::En),
            ("fr", Language::Fr),
            ("es", Language::Es),
            ("de", Language::De),
            ("pt", Language::Pt),
            ("zh", Language::Zh),
            ("ja", Language::Ja),
        ] {
            fs::write(
                &file,
                format!(r#"{{"preferences":{{"language":"{code}"}}}}"#),
            )
            .unwrap();
            let settings = store.read_settings().unwrap();
            assert_eq!(
                settings.preferences.language,
                LanguageSetting::Chosen(language),
                "{code}"
            );
            // Without the language: only the write can put it back.
            fs::write(&file, "{}").unwrap();
            store.write_settings(&settings).unwrap();
            let written: serde_json::Value =
                serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
            assert_eq!(written["preferences"]["language"], code);
        }
    }

    /// A text no version knows. Quotes, backslashes and an accent: it comes back
    /// as it was.
    const NEWER: &str = r#"é "new" \\ one"#;

    type Choose = fn(&mut Settings) -> bool;

    /// The four choices from a list: the key, a file holding [`NEWER`] there and
    /// nothing else, how to make the choice again, with the default in effect
    /// when the file leaves it out, and what the file then holds.
    fn unknown_choices() -> [(
        &'static str,
        serde_json::Value,
        Choose,
        Option<&'static str>,
    ); 4] {
        let preference = |key: &str| serde_json::json!({ "preferences": { key: NEWER } });
        [
            (
                "/preferences/language",
                preference("language"),
                |s| s.preferences.set_language(LanguageSetting::System),
                None,
            ),
            (
                "/preferences/theme",
                preference("theme"),
                |s| s.preferences.set_theme(Theme::System),
                None,
            ),
            (
                "/preferences/logLevel",
                preference("logLevel"),
                |s| s.preferences.set_log_level(LogLevel::Info),
                Some("info"),
            ),
            (
                "/devices/0/state",
                serde_json::json!({ "devices": [{ "vid": VID, "pid": PID, "state": NEWER }] }),
                |s| {
                    s.set_device_state(VID, PID, None, DeviceState::Ignored);
                    true
                },
                Some("ignored"),
            ),
        ]
    }

    /// Writes `file` as `settings.json`, and gives its path.
    fn written_by_another_version(tmp: &tempfile::TempDir, file: &serde_json::Value) -> PathBuf {
        let config = tmp.path().join("config");
        fs::create_dir_all(&config).unwrap();
        let path = config.join("settings.json");
        fs::write(&path, file.to_string()).unwrap();
        path
    }

    fn on_disk(path: &Path) -> serde_json::Value {
        serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
    }

    /// The default is in effect, for the window too: `get_settings` sends what
    /// `read_settings` returns. Reading leaves the file alone.
    #[test]
    fn a_choice_unknown_to_this_version_reads_as_its_default() {
        for (key, newer, _, _) in unknown_choices() {
            let (tmp, store) = temp_store();
            let path = written_by_another_version(&tmp, &newer);
            let settings = store.read_settings().unwrap();
            assert_eq!(settings.preferences.language, LanguageSetting::System);
            assert_eq!(settings.preferences.theme, Theme::System);
            assert_eq!(settings.preferences.log_level, None);
            assert_eq!(settings.device_state(VID, PID, None), DeviceState::Detected);

            let window = serde_json::to_value(&settings).unwrap();
            assert!(window["preferences"].is_object(), "{key}");
            let shown = window.pointer(key);
            let default = key.ends_with("state").then(|| "detected".into());
            assert_eq!(shown, default.as_ref(), "{key}");
            let text = serde_json::to_string(NEWER).unwrap();
            assert!(
                !window.to_string().contains(&text),
                "{key}: the window got it"
            );
            assert_eq!(on_disk(&path), newer, "reading rewrote it");
        }
    }

    /// Controlling another device rewrites the file and drops the entries that
    /// keep no decision: a text this version does not know is one.
    #[test]
    fn a_choice_unknown_to_this_version_stays_in_the_file() {
        for (key, newer, _, _) in unknown_choices() {
            let (tmp, store) = temp_store();
            let path = written_by_another_version(&tmp, &newer);
            let mut settings = store.read_settings().unwrap();
            settings.set_device_state(VID, PID + 1, None, DeviceState::Adopted);
            store.write_settings(&settings).unwrap();

            let written = on_disk(&path);
            assert_eq!(settings.devices.last().unwrap().state, DeviceState::Adopted);
            assert_eq!(written.pointer(key), Some(&NEWER.into()), "{key}");
            let text = serde_json::to_string(NEWER).unwrap();
            let raw = fs::read_to_string(&path).unwrap();
            assert_eq!(raw.matches(&text).count(), 1, "{key}: {raw}");
            let name = format!("\"{}\":", key.rsplit('/').next().unwrap());
            let expected = if key.ends_with("state") { 2 } else { 1 };
            assert_eq!(raw.matches(&name).count(), expected, "{key}: {raw}");
        }
    }

    /// An unknown state is a decision of its own: its entry outlives the
    /// brightness, and what it follows, put back to their defaults.
    #[test]
    fn an_unknown_state_outlives_the_brightness() {
        let (tmp, store) = temp_store();
        let newer = serde_json::json!({ "devices": [{ "vid": VID, "pid": PID, "state": NEWER }] });
        let path = written_by_another_version(&tmp, &newer);
        let mut settings = store.read_settings().unwrap();
        settings.set_brightness(VID, PID, None, 128);
        settings.set_brightness(VID, PID, None, DEFAULT_BRIGHTNESS);
        store.write_settings(&settings).unwrap();
        assert_eq!(on_disk(&path)["devices"], newer["devices"]);

        settings.set_dimming(VID, PID, None, Some(following("sound:bass")));
        settings.set_dimming(VID, PID, None, None);
        store.write_settings(&settings).unwrap();
        assert_eq!(on_disk(&path)["devices"], newer["devices"]);
    }

    /// Made again, the choice replaces the text, the default in effect included;
    /// the other texts stay.
    #[test]
    fn making_a_choice_again_replaces_the_unknown_text() {
        for (key, newer, choose, expected) in unknown_choices() {
            let (tmp, store) = temp_store();
            let mut file = serde_json::json!({
                "preferences": { "language": "aa", "theme": "bb", "logLevel": "cc" },
                "devices": [
                    { "vid": VID, "pid": PID, "state": "dd" },
                    { "vid": VID, "pid": PID + 1, "state": "ee" }
                ]
            });
            let path = written_by_another_version(&tmp, &file);
            assert!(newer.pointer(key).is_some());
            let mut settings = store.read_settings().unwrap();
            // A brightness, or what it follows, is no state.
            settings.set_brightness(VID, PID + 1, None, 128);
            settings.set_dimming(VID, PID + 1, None, Some(following("sound:bass")));
            assert!(choose(&mut settings), "{key}: the file must be written");
            store.write_settings(&settings).unwrap();

            let written = on_disk(&path);
            assert_eq!(
                written.pointer(key),
                expected.map(Into::into).as_ref(),
                "{key}"
            );
            *file.pointer_mut(key).unwrap() = serde_json::Value::Null;
            for (other, ..) in unknown_choices().iter().filter(|(k, ..)| *k != key) {
                assert_eq!(written.pointer(other), file.pointer(other), "{key}");
            }
            assert_eq!(written["devices"][1]["state"], "ee", "{key}");
            let mut again = store.read_settings().unwrap();
            assert_eq!(again, settings);
            if !key.ends_with("state") {
                assert!(!choose(&mut again), "{key}: nothing left to write");
            }
        }
    }

    /// Only a text is a choice of another version. Anything else there refuses
    /// the file, left as it is; a level may be absent or `null`, a state not.
    #[test]
    fn a_choice_that_is_no_text_refuses_the_file() {
        let (tmp, store) = temp_store();
        for (key, mut file, _, _) in unknown_choices() {
            *file.pointer_mut(key).unwrap() = 5.into();
            // Beside another one that is tolerated.
            let other = if key.ends_with("theme") {
                "language"
            } else {
                "theme"
            };
            file["preferences"][other] = NEWER.into();
            let path = written_by_another_version(&tmp, &file);
            let refused = store.read_settings().unwrap_err();
            assert_eq!(refused.code, "settingsUnreadable", "{key}");
            assert_eq!(fs::read_to_string(&path).unwrap(), file.to_string());
        }
        let root = serde_json::json!({ "logLevel": NEWER, "preferences": { "theme": NEWER } });
        written_by_another_version(&tmp, &root);
        assert!(store.read_settings().is_err(), "the old key stays strict");
        let tagged = serde_json::json!({ "preferences": { "language": { "system": null } } });
        written_by_another_version(&tmp, &tagged);
        assert!(store.read_settings().is_err(), "a language is a text");

        let device = serde_json::json!([{ "vid": VID, "pid": PID }]);
        for stateless in [
            serde_json::json!({ "devices": device }),
            serde_json::json!({ "devices": device, "preferences": { "theme": NEWER } }),
        ] {
            let path = written_by_another_version(&tmp, &stateless);
            let refused = store.read_settings().unwrap_err();
            assert_eq!(refused.code, "settingsUnreadable");
            assert_eq!(on_disk(&path), stateless, "a device says its state");
        }

        let null = serde_json::json!({ "preferences": { "logLevel": null, "theme": NEWER } });
        written_by_another_version(&tmp, &null);
        assert_eq!(store.read_settings().unwrap().preferences.log_level, None);
    }

    /// An unknown state stays with its device when the serial an earlier version
    /// wrote becomes a fingerprint.
    #[test]
    fn an_unknown_state_follows_its_device() {
        let (tmp, store) = temp_store();
        let path = written_by_another_version(
            &tmp,
            &serde_json::json!({ "devices": [
                { "vid": VID, "pid": PID, "state": "adopted" },
                { "vid": VID, "pid": PID, "serial": "XY01", "state": NEWER }
            ]}),
        );
        let settings = store.read_settings().unwrap();
        store.write_settings(&settings).unwrap();
        let written = on_disk(&path);
        assert_eq!(written["devices"][0]["state"], "adopted");
        assert_eq!(written["devices"][1]["state"], NEWER);
        assert_eq!(
            written["devices"][1]["fingerprint"],
            crate::journal::fingerprint("XY01")
        );
    }

    /// What a version before this change reads: the same keys and values, a
    /// device's state always there.
    #[test]
    fn settings_without_anything_unknown_are_written_as_before() {
        let (tmp, store) = temp_store();
        let mut settings = Settings::default();
        settings.set_brightness(VID, PID, None, 128);
        store.write_settings(&settings).unwrap();
        let path = tmp.path().join("config").join("settings.json");
        let empty = serde_json::json!({
            "version": 3,
            "preferences": {},
            "devices": [{ "vid": 5426, "pid": 658, "state": "detected", "brightness": 128 }],
            "activeEffects": [],
            "effectParams": [],
            "shippedEffects": {},
            "rules": []
        });
        assert_eq!(on_disk(&path), empty);

        settings
            .preferences
            .set_language(LanguageSetting::Chosen(Language::Fr));
        settings.preferences.set_theme(Theme::Dark);
        settings.preferences.set_log_level(LogLevel::Debug);
        settings.sound.gain = 1.1;
        store.write_settings(&settings).unwrap();
        let mut chosen = empty;
        chosen["preferences"] =
            serde_json::json!({ "logLevel": "debug", "language": "fr", "theme": "dark" });
        chosen["sound"] = serde_json::json!({ "gain": 1.1, "sensitivity": 0.5 });
        assert_eq!(on_disk(&path), chosen);
    }

    /// On by default, so a file written before the setting existed resumes; only
    /// turning it off is written.
    #[test]
    fn resuming_effects_is_on_unless_turned_off() {
        let (tmp, store) = temp_store();
        let file = tmp.path().join("config").join("settings.json");
        store.write_settings(&Settings::default()).unwrap();
        assert!(!fs::read_to_string(&file).unwrap().contains("resumeEffects"));
        assert!(store.read_settings().unwrap().preferences.resume_effects);

        let mut settings = store.read_settings().unwrap();
        settings.preferences.resume_effects = false;
        store.write_settings(&settings).unwrap();
        assert!(fs::read_to_string(&file)
            .unwrap()
            .contains(r#""resumeEffects": false"#));
        assert!(!store.read_settings().unwrap().preferences.resume_effects);
    }

    /// **The v2.1 bridge.** `logLevel` left the root for [`Preferences`]; an
    /// earlier file must still get there, otherwise the level would drop back to
    /// the default under whoever was precisely chasing a failure.
    #[test]
    fn a_log_level_written_at_the_root_is_recovered() {
        let (tmp, store) = temp_store();
        let config = tmp.path().join("config");
        fs::create_dir_all(&config).unwrap();
        fs::write(config.join("settings.json"), r#"{"logLevel":"debug"}"#).unwrap();

        let settings = store.read_settings().unwrap();
        assert_eq!(settings.preferences.log_level, Some(LogLevel::Debug));

        // And it does not go back to the root: the bridge translates once.
        store.write_settings(&settings).unwrap();
        let written = fs::read_to_string(config.join("settings.json")).unwrap();
        assert!(written.contains(r#""preferences""#), "written: {written}");
        assert_eq!(
            written.matches(r#""logLevel""#).count(),
            1,
            "the level is written twice: {written}"
        );
    }

    /// What is already in place wins over the legacy key: a file written by this
    /// version is right against a root key a text editor may have left in it.
    #[test]
    fn preferences_win_over_the_legacy_key() {
        let (tmp, store) = temp_store();
        let config = tmp.path().join("config");
        fs::create_dir_all(&config).unwrap();
        fs::write(
            config.join("settings.json"),
            r#"{"logLevel":"debug","preferences":{"logLevel":"error"}}"#,
        )
        .unwrap();

        assert_eq!(
            store.read_settings().unwrap().preferences.log_level,
            Some(LogLevel::Error)
        );

        // A level of a newer version is in place too.
        let path = written_by_another_version(
            &tmp,
            &serde_json::json!({ "logLevel": "debug", "preferences": { "logLevel": NEWER } }),
        );
        let settings = store.read_settings().unwrap();
        assert_eq!(settings.preferences.log_level, None);
        store.write_settings(&settings).unwrap();
        let written = on_disk(&path);
        assert_eq!(written["preferences"]["logLevel"], NEWER);
        assert!(written.get("logLevel").is_none(), "{written}");

        // `null` is no choice: the legacy key counts.
        let path = written_by_another_version(
            &tmp,
            &serde_json::json!({ "logLevel": "debug", "preferences": { "logLevel": null } }),
        );
        let settings = store.read_settings().unwrap();
        assert_eq!(settings.preferences.log_level, Some(LogLevel::Debug));
        store.write_settings(&settings).unwrap();
        let raw = fs::read_to_string(&path).unwrap();
        assert_eq!(raw.matches(r#""logLevel""#).count(), 1, "{raw}");
    }

    #[test]
    fn unreadable_settings_give_a_readable_message() {
        let (tmp, store) = temp_store();
        let config = tmp.path().join("config");
        fs::create_dir_all(&config).unwrap();
        fs::write(config.join("settings.json"), "{ this is not JSON").unwrap();

        let err = store.read_settings().unwrap_err();
        assert_eq!(err.code, "settingsUnreadable");
    }

    /// **The distinction this whole module keeps**, checked where it is most
    /// costly to lose: resetting the configuration to the default does not empty
    /// the library. Whoever only wants to un-adopt a keyboard must not lose
    /// hand-written code in the process.
    #[test]
    fn reset_forgets_configuration_and_keeps_effects() {
        let (tmp, store) = temp_store();
        let js = solid_effect("00ff00");
        let id = create_and_compile(&store, "Onde", &js).id;

        let mut settings = Settings::default();
        settings.set_device_state(VID, PID, Some("XY01"), DeviceState::Adopted);
        settings.set_brightness(VID, PID, Some("XY01"), 12);
        settings.set_active_effect(VID, PID, Some(&id));
        settings.set_effect_params(VID, PID, &id, to_map(&[("speed", serde_json::json!(3))]));
        store.write_settings(&settings).unwrap();

        store.reset_settings().unwrap();

        assert_eq!(store.read_settings().unwrap(), Settings::default());
        assert!(
            tmp.path().join("config").join("settings.json").is_file(),
            "the file disappeared instead of being reset"
        );

        // And the library is intact, source included: that is what cannot be
        // reinstalled.
        assert_eq!(user_effects(&store).len(), 1);
        assert_eq!(store.effect_source(&user("Onde")).unwrap(), js);
        assert_eq!(store.effect_js(&user("Onde")).unwrap(), js_of(&js));
    }

    // ------------------------------------------------------- adoption

    const VID: u16 = 0x1532;
    const PID: u16 = 0x0292;

    /// The default, and it is the heart of the decision: plugging in is not
    /// adopting.
    #[test]
    fn a_never_seen_device_is_detected_not_controlled() {
        let settings = Settings::default();
        assert_eq!(
            settings.device_state(VID, PID, Some("XY01")),
            DeviceState::Detected
        );
        assert!(settings.devices.is_empty());
    }

    #[test]
    fn a_decision_is_stored_then_changed() {
        let (_tmp, store) = temp_store();
        let mut settings = Settings::default();

        settings.set_device_state(VID, PID, Some("XY01"), DeviceState::Adopted);
        store.write_settings(&settings).unwrap();
        assert_eq!(
            store
                .read_settings()
                .unwrap()
                .device_state(VID, PID, Some("XY01")),
            DeviceState::Adopted
        );

        settings.set_device_state(VID, PID, Some("XY01"), DeviceState::Ignored);
        store.write_settings(&settings).unwrap();
        let reloaded = store.read_settings().unwrap();
        assert_eq!(
            reloaded.device_state(VID, PID, Some("XY01")),
            DeviceState::Ignored
        );
        // Changing one's mind modifies the entry, it does not stack a second one:
        // otherwise the oldest would end up answering in place of the right one.
        assert_eq!(reloaded.devices.len(), 1);
    }

    /// The serial is the identity, and this is what it is for: two identical
    /// keyboards, a single decision. Without it, adopting one would adopt the
    /// other.
    #[test]
    fn two_units_of_the_same_model_differ_by_serial() {
        let mut settings = Settings::default();
        settings.set_device_state(VID, PID, Some("XY01"), DeviceState::Adopted);

        assert_eq!(
            settings.device_state(VID, PID, Some("XY01")),
            DeviceState::Adopted
        );
        assert_eq!(
            settings.device_state(VID, PID, Some("XY02")),
            DeviceState::Detected,
            "the second unit inherited the decision made for the first"
        );

        settings.set_device_state(VID, PID, Some("XY02"), DeviceState::Ignored);
        assert_eq!(settings.devices.len(), 2);
        assert_eq!(
            settings.device_state(VID, PID, Some("XY01")),
            DeviceState::Adopted
        );
    }

    /// The other way: an enumeration that reports no serial — hidraw without a
    /// udev rule — still finds the adopted device. Making the decision again on
    /// every plug-in would be exactly the ceremony being removed.
    #[test]
    fn a_silent_enumeration_finds_the_adopted_device() {
        let mut settings = Settings::default();
        settings.set_device_state(VID, PID, Some("XY01"), DeviceState::Adopted);

        assert_eq!(settings.device_state(VID, PID, None), DeviceState::Adopted);

        // And the serial is not erased along the way, otherwise the second unit
        // would become indistinguishable from the first.
        settings.set_device_state(VID, PID, None, DeviceState::Adopted);
        assert_eq!(
            settings.devices[0].fingerprint.as_deref(),
            Some(crate::journal::fingerprint("XY01").as_str())
        );
    }

    /// A decision made without a serial is completed as soon as the serial is
    /// learned, rather than leaving a broad entry next to a precise one.
    #[test]
    fn the_serial_completes_an_entry_that_had_none() {
        let mut settings = Settings::default();
        settings.set_device_state(VID, PID, None, DeviceState::Adopted);
        settings.set_device_state(VID, PID, Some("XY01"), DeviceState::Adopted);

        assert_eq!(settings.devices.len(), 1);
        assert_eq!(
            settings.devices[0].fingerprint.as_deref(),
            Some(crate::journal::fingerprint("XY01").as_str())
        );
    }

    /// A file from an earlier version knows neither `devices` nor the current
    /// shape. It must reload without error, and rewriting it must not lose what
    /// was just decided.
    ///
    /// What **does not survive**, and it is the subject of issue #64: the three
    /// single-device fields. `activeEffect` and `device` were neither read nor
    /// written by anyone, and `brightness` at the root described a shared level
    /// two keyboards have no reason to have. Recovering them would have required
    /// choosing *which* device they designated — a question with no answer.
    #[test]
    fn an_older_file_reloads_and_keeps_its_settings() {
        let (tmp, store) = temp_store();
        let config = tmp.path().join("config");
        fs::create_dir_all(&config).unwrap();
        fs::write(
            config.join("settings.json"),
            r#"{"activeEffect":"onde-radiale","brightness":90,"device":{"vid":5426,"pid":658}}"#,
        )
        .unwrap();

        let mut settings = store.read_settings().unwrap();
        assert!(settings.devices.is_empty());
        assert!(settings.active_effects.is_empty());
        settings.set_device_state(VID, PID, None, DeviceState::Adopted);
        store.write_settings(&settings).unwrap();

        let reloaded = store.read_settings().unwrap();
        assert_eq!(reloaded.device_state(VID, PID, None), DeviceState::Adopted);
        assert_eq!(reloaded.brightness(VID, PID, None), DEFAULT_BRIGHTNESS);
    }

    /// Fields go out in camelCase, like every DTO, and an entry without serial or
    /// brightness writes no empty key.
    #[test]
    fn devices_serialize_in_camel_case() {
        let mut settings = Settings::default();
        settings.set_device_state(VID, PID, None, DeviceState::Adopted);
        let json = serde_json::to_string(&settings).unwrap();

        assert!(json.contains(r#""devices":[{"vid":5426,"pid":658,"state":"adopted"}]"#));
        assert!(json.contains(r#""activeEffects":[]"#));
        assert!(!json.contains("serial"), "empty key written: {json}");
        assert!(!json.contains("brightness"), "default written: {json}");
    }

    // ------------------------------------------------- effect parameters

    /// A map of values, written the way the interface sends it.
    fn to_map(pairs: &[(&str, serde_json::Value)]) -> serde_json::Map<String, serde_json::Value> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), v.clone()))
            .collect()
    }

    /// The heart of issue #28: switching effects then coming back loses nothing,
    /// and two devices do not step on each other.
    #[test]
    fn params_are_stored_per_device_and_per_effect() {
        let mut settings = Settings::default();
        let slow = to_map(&[("speed", serde_json::json!(0.5))]);
        let fast = to_map(&[("speed", serde_json::json!(9.0))]);

        settings.set_effect_params(VID, PID, "balayage", slow.clone());
        settings.set_effect_params(VID, PID, "respiration", fast.clone());
        // Same effect, another device: one more entry, not an overwrite.
        settings.set_effect_params(VID, PID + 1, "balayage", fast.clone());

        assert_eq!(settings.effect_params(VID, PID, "balayage"), Some(&slow));
        assert_eq!(settings.effect_params(VID, PID, "respiration"), Some(&fast));
        assert_eq!(
            settings.effect_params(VID, PID + 1, "balayage"),
            Some(&fast)
        );
        assert_eq!(settings.effect_params(VID, PID, "onde-radiale"), None);
    }

    /// Moving the same slider a hundred times does not write a hundred entries:
    /// that is exactly what a mouse drag produces.
    #[test]
    fn tuning_the_same_effect_twice_replaces_the_entry() {
        let mut settings = Settings::default();
        for i in 0..5 {
            settings.set_effect_params(VID, PID, "balayage", to_map(&[("speed", i.into())]));
        }

        assert_eq!(settings.effect_params.len(), 1);
        assert_eq!(
            settings.effect_params(VID, PID, "balayage"),
            Some(&to_map(&[("speed", serde_json::json!(4))]))
        );
    }

    /// Restoring the declared values **forgets**, instead of writing a copy of
    /// them: the effect starts again from its manifest, including when a later
    /// version changes its defaults.
    #[test]
    fn restoring_declared_values_removes_the_entry() {
        let mut settings = Settings::default();
        settings.set_effect_params(VID, PID, "balayage", to_map(&[("speed", 3.into())]));
        settings.set_effect_params(VID, PID, "balayage", serde_json::Map::new());

        assert!(settings.effect_params.is_empty());
        assert_eq!(settings.effect_params(VID, PID, "balayage"), None);

        // And forgetting what was never set does not create an empty entry.
        settings.set_effect_params(VID, PID, "onde-radiale", serde_json::Map::new());
        assert!(settings.effect_params.is_empty());
    }

    /// A file from an earlier version does not know `effectParams`. It reloads —
    /// that is what `#[serde(default)]` on the struct guarantees — and rewriting it
    /// loses neither the adoption nor the brightness.
    #[test]
    fn a_file_without_effect_params_reloads_and_accepts_them() {
        let (tmp, store) = temp_store();
        let config = tmp.path().join("config");
        fs::create_dir_all(&config).unwrap();
        fs::write(
            config.join("settings.json"),
            r#"{"devices":[{"vid":5426,"pid":658,"state":"adopted","brightness":90}]}"#,
        )
        .unwrap();

        let mut settings = store.read_settings().unwrap();
        assert!(settings.effect_params.is_empty());

        let chosen = to_map(&[
            ("speed", serde_json::json!(0.5)),
            ("color", serde_json::json!({ "r": 0, "g": 180, "b": 255 })),
        ]);
        settings.set_effect_params(VID, PID, "balayage", chosen.clone());
        store.write_settings(&settings).unwrap();

        let reloaded = store.read_settings().unwrap();
        assert_eq!(reloaded.effect_params(VID, PID, "balayage"), Some(&chosen));
        assert_eq!(reloaded.brightness(VID, PID, None), 90);
        assert_eq!(reloaded.device_state(VID, PID, None), DeviceState::Adopted);
    }

    /// The four kinds of `ParamSpec` survive the disk as they are: the Rust side
    /// does not interpret them, and it must not damage them either. A color is a
    /// `{r,g,b}` object, not a string.
    #[test]
    fn the_four_kinds_of_values_round_trip() {
        let (_tmp, store) = temp_store();
        let chosen = to_map(&[
            ("speed", serde_json::json!(0.5)),
            ("bounce", serde_json::json!(true)),
            ("axis", serde_json::json!("vertical")),
            ("color", serde_json::json!({ "r": 255, "g": 96, "b": 0 })),
        ]);

        let mut settings = Settings::default();
        settings.set_effect_params(VID, PID, "balayage", chosen.clone());
        store.write_settings(&settings).unwrap();

        assert_eq!(
            store
                .read_settings()
                .unwrap()
                .effect_params(VID, PID, "balayage"),
            Some(&chosen)
        );
    }

    /// Deleting an effect takes its parameters away, on every device, and only
    /// its own. Otherwise `settings.json` would keep entries for an id nothing
    /// designates any more — and an effect reinstalled later under the same name
    /// would inherit the parameters of its namesake.
    #[test]
    fn forgetting_an_effect_removes_its_params_everywhere() {
        let mut settings = Settings::default();
        settings.set_effect_params(VID, PID, "balayage", to_map(&[("speed", 3.into())]));
        settings.set_effect_params(VID, PID + 1, "balayage", to_map(&[("speed", 9.into())]));
        settings.set_effect_params(VID, PID, "respiration", to_map(&[("period", 12.into())]));

        assert!(settings.forget_effect("balayage"));
        assert_eq!(settings.effect_params.len(), 1);
        assert_eq!(settings.effect_params(VID, PID, "balayage"), None);
        assert_eq!(settings.effect_params(VID, PID + 1, "balayage"), None);
        assert!(settings.effect_params(VID, PID, "respiration").is_some());

        // Nothing to remove: the file has no reason to be rewritten.
        assert!(!settings.forget_effect("balayage"));
        assert!(!settings.forget_effect("jamais-regle"));
    }

    /// **The trap of issue #48, settled.** Deleting the applied effect must purge
    /// its id, otherwise `settings.json` would name as applied an effect the
    /// library no longer knows — and the day the effect is resumed at startup, we
    /// would try to start an effect that is not there.
    #[test]
    fn forgetting_an_effect_also_purges_where_it_is_applied() {
        let mut settings = Settings::default();
        settings.set_active_effect(VID, PID, Some("a-supprimer"));
        settings.set_active_effect(VID, PID + 1, Some("a-supprimer"));
        settings.set_active_effect(VID, PID + 2, Some("epargne"));

        assert!(settings.forget_effect("a-supprimer"));
        assert_eq!(settings.active_effect(VID, PID), None);
        assert_eq!(settings.active_effect(VID, PID + 1), None);
        assert_eq!(
            settings.active_effect(VID, PID + 2),
            Some("epargne"),
            "the deletion took away another device's effect"
        );
    }

    /// Renaming moves an effect's references on every device, and only its own.
    #[test]
    fn renaming_an_effect_moves_its_settings_everywhere() {
        let mut settings = Settings::default();
        settings.set_active_effect(VID, PID, Some("Onde"));
        settings.set_active_effect(VID, PID + 1, Some("Autre"));
        settings.set_effect_params(VID, PID, "Onde", to_map(&[("speed", 3.into())]));

        assert!(settings.rename_effect("Onde", "Vague"));
        assert_eq!(settings.active_effect(VID, PID), Some("Vague"));
        assert_eq!(settings.active_effect(VID, PID + 1), Some("Autre"));
        assert!(settings.effect_params(VID, PID, "Vague").is_some());
        assert!(settings.effect_params(VID, PID, "Onde").is_none());

        // Nothing refers to it: the file has no reason to be rewritten.
        assert!(!settings.rename_effect("Absent", "Ailleurs"));
    }

    #[test]
    fn renaming_an_effect_reaches_the_scenes_that_can_be_read() {
        let scene = |name: &str, effect: &str, over: &str| {
            serde_json::json!({
                "name": name, "vid": 1, "pid": 2, "effect": effect,
                "layers": [{ "effect": over }, { "effect": "user:Rain" }]
            })
        };
        let mut broken = scene("Broken", "user:Wave", "user:Wave");
        broken["values"] = serde_json::json!(3);
        let mut settings = Settings {
            scenes: vec![
                scene("Calm", "user:Wave", "user:Swirl"),
                broken.clone(),
                // Hidden by the first one.
                scene("calm", "user:Glow", "user:Wave"),
            ],
            ..Settings::default()
        };
        assert_eq!(
            settings.effect_references(),
            ["user:Glow", "user:Rain", "user:Swirl", "user:Wave"]
        );
        settings.rename_effect("user:Wave", "user:Tide");
        assert_eq!(
            settings.scenes,
            vec![
                scene("Calm", "user:Tide", "user:Swirl"),
                broken,
                scene("calm", "user:Glow", "user:Tide"),
            ]
        );
    }

    /// What a rule shows or draws follows too, and nothing else of it changes,
    /// a rule that cannot be read included (#481).
    #[test]
    fn renaming_an_effect_reaches_the_rules() {
        let rules = |effect: &str| {
            vec![
                serde_json::json!({ "id": "a", "name": "user:Onde",
                    "show": { "effect": effect, "params": { "speed": 3 } } }),
                serde_json::json!({ "id": "b", "show": null,
                    "layer": { "effect": effect, "opacity": 40 } }),
                serde_json::json!({ "id": "c", "show": { "effect": "user:Autre" } }),
                serde_json::json!("broken"),
            ]
        };
        let mut settings = Settings {
            rules: rules("user:Onde"),
            ..Settings::default()
        };
        assert!(settings.rename_effect("user:Onde", "user:Vague"));
        assert_eq!(settings.rules, rules("user:Vague"));
    }

    /// Effect parameters go out in camelCase like the rest of the DTOs.
    #[test]
    fn effect_params_serialize_in_camel_case() {
        let mut settings = Settings::default();
        settings.set_effect_params(VID, PID, "balayage", to_map(&[("speed", 3.into())]));
        let json = serde_json::to_string(&settings).unwrap();

        assert!(
            json.contains(
                r#""effectParams":[{"vid":5426,"pid":658,"effect":"balayage","values":{"speed":3}}]"#
            ),
            "serialization: {json}"
        );
    }

    // ------------------------------------------------- regions

    const REGIONS: [&str; 3] = ["keyboard", "lid", "base"];

    /// Ticking *Split* changes how the device is driven, not what it shows:
    /// every region gets the device's effect, its settings for it and its
    /// follow; the device's own records stay as they were (`regions.md` §2, §8).
    #[test]
    fn splitting_gives_every_region_what_the_device_had() {
        let mut settings = Settings::default();
        settings.set_active_effect(VID, PID, Some("shipped:Wave"));
        settings.set_effect_params(VID, PID, "shipped:Wave", to_map(&[("speed", 3.into())]));
        settings.set_effect_bindings(
            VID,
            PID,
            "shipped:Wave",
            crate::runtime::Bindings::from([("hue".to_owned(), "sound:tone".to_owned())]),
        );
        settings.set_dimming(VID, PID, None, Some(following("sound:volume")));
        let whole = settings.clone();

        assert!(settings.set_split(VID, PID, Some(&REGIONS)));
        assert!(
            !settings.set_split(VID, PID, Some(&REGIONS)),
            "split twice copies nothing again"
        );
        for region in REGIONS {
            assert_eq!(
                settings.region_effect(VID, PID, region),
                Some("shipped:Wave")
            );
            assert_eq!(
                settings.region_effect_params(VID, PID, region, "shipped:Wave"),
                Some(&to_map(&[("speed", 3.into())]))
            );
            assert_eq!(
                settings.region_effect_bindings(VID, PID, region, "shipped:Wave")["hue"],
                "sound:tone"
            );
            assert_eq!(
                settings.region_dimming(VID, PID, region),
                Some(&following("sound:volume"))
            );
        }
        assert_eq!(settings.active_effects, whole.active_effects);
        assert_eq!(settings.effect_params, whole.effect_params);
        assert_eq!(settings.devices, whole.devices);
        assert!(settings.split(VID, PID + 1).is_none(), "another model");
    }

    /// Unticking gives the device back what it had before, untouched by the
    /// split, and forgets the regions' choices: ticking again starts from the
    /// device's effect.
    #[test]
    fn making_a_device_whole_forgets_its_regions() {
        let mut settings = Settings::default();
        settings.set_active_effect(VID, PID, Some("shipped:Wave"));
        let whole = settings.clone();
        settings.set_split(VID, PID, Some(&REGIONS));
        settings.set_region_effect(VID, PID, "lid", Some("shipped:Rain"));

        assert!(settings.set_split(VID, PID, None));
        assert_eq!(settings, whole);
        assert!(!settings.set_split(VID, PID, None), "already whole");

        settings.set_split(VID, PID, Some(&REGIONS));
        assert_eq!(
            settings.region_effect(VID, PID, "lid"),
            Some("shipped:Wave")
        );
    }

    /// A device split with nothing applied is its entry alone: no region
    /// record holding nothing, and the rest of the file left out.
    #[test]
    fn a_split_device_whose_regions_run_nothing_is_its_entry_alone() {
        let mut settings = Settings::default();
        settings.set_split(VID, PID, Some(&REGIONS));
        let json = serde_json::to_value(&settings).unwrap();
        assert_eq!(
            json["splitDevices"],
            serde_json::json!([{ "vid": VID, "pid": PID }])
        );
        assert!(settings.split(VID, PID).is_some());

        let whole = serde_json::to_value(Settings::default()).unwrap();
        assert!(whole.get("splitDevices").is_none(), "no key while whole");
    }

    /// A region keeps its effect, its settings per effect and its follow, and
    /// gives each up the way a device does: back to nothing, no record.
    #[test]
    fn a_region_keeps_its_own_choices() {
        let mut settings = Settings::default();
        assert!(
            !settings.set_region_effect(VID, PID, "lid", Some("shipped:Rain")),
            "a model the file does not split keeps nothing for a region"
        );
        assert!(settings.split_devices.is_empty());

        settings.set_split(VID, PID, Some(&REGIONS));
        assert!(settings.set_region_effect(VID, PID, "lid", Some("shipped:Rain")));
        assert!(!settings.set_region_effect(VID, PID, "lid", Some("shipped:Rain")));
        settings.set_region_effect_params(
            VID,
            PID,
            "lid",
            "shipped:Rain",
            to_map(&[("speed", 2.into())]),
        );
        settings.set_region_effect_bindings(
            VID,
            PID,
            "keyboard",
            "shipped:Rain",
            crate::runtime::Bindings::from([("hue".to_owned(), "signal:status".to_owned())]),
        );
        assert!(settings.set_region_dimming(VID, PID, "base", Some(following("signal:lux"))));

        assert_eq!(settings.region_effect(VID, PID, "keyboard"), None);
        assert_eq!(
            settings.region_effect_params(VID, PID, "lid", "shipped:Rain"),
            Some(&to_map(&[("speed", 2.into())]))
        );
        assert_eq!(
            settings.region_effect_params(VID, PID, "keyboard", "shipped:Rain"),
            Some(&serde_json::Map::new()),
            "bound, with no value moved"
        );
        assert!(settings
            .region_effect_bindings(VID, PID, "lid", "shipped:Rain")
            .is_empty());

        settings.set_region_effect(VID, PID, "lid", None);
        settings.set_region_effect_params(VID, PID, "lid", "shipped:Rain", serde_json::Map::new());
        settings.set_region_effect_bindings(
            VID,
            PID,
            "keyboard",
            "shipped:Rain",
            crate::runtime::Bindings::new(),
        );
        assert!(settings.set_region_dimming(VID, PID, "base", None));
        assert_eq!(
            settings.split(VID, PID),
            Some(&SplitDeviceRecord {
                vid: VID,
                pid: PID,
                regions: Vec::new(),
                effect_params: Vec::new(),
            }),
            "split still, holding nothing"
        );
    }

    /// Deleting or renaming an effect reaches what the regions kept too: a
    /// region running a deleted effect runs nothing, the split stays.
    #[test]
    fn forgetting_and_renaming_an_effect_reach_the_regions() {
        let mut settings = Settings::default();
        settings.set_split(VID, PID, Some(&REGIONS));
        settings.set_region_effect(VID, PID, "lid", Some("user:Onde"));
        settings.set_region_effect(VID, PID, "base", Some("user:Autre"));
        settings.set_region_effect_params(
            VID,
            PID,
            "lid",
            "user:Onde",
            to_map(&[("speed", 3.into())]),
        );

        assert!(settings.rename_effect("user:Onde", "user:Vague"));
        assert_eq!(settings.region_effect(VID, PID, "lid"), Some("user:Vague"));
        assert!(settings
            .region_effect_params(VID, PID, "lid", "user:Vague")
            .is_some());
        assert_eq!(
            settings.effect_references(),
            vec!["user:Autre".to_owned(), "user:Vague".to_owned()]
        );

        assert!(settings.forget_effect("user:Vague"));
        assert_eq!(settings.region_effect(VID, PID, "lid"), None);
        assert!(settings
            .region_effect_params(VID, PID, "lid", "user:Vague")
            .is_none());
        assert_eq!(settings.region_effect(VID, PID, "base"), Some("user:Autre"));
        assert!(settings.split(VID, PID).is_some(), "the split stays");
        assert!(!settings.forget_effect("user:Vague"));
    }

    /// A preset names its effect as a setting does: the migration of version 2
    /// names finds it among the references (`docs/design/presets.md` §6).
    #[test]
    fn a_preset_names_its_effect_among_the_references() {
        let mut settings = Settings::default();
        settings
            .save_preset("Wave", "Calm", serde_json::Map::new(), Default::default())
            .unwrap();
        assert_eq!(settings.effect_references(), vec!["Wave".to_owned()]);
    }

    /// The file as `regions.md` §11 b writes it reads back as it was written,
    /// and a file without the key reads as every device whole.
    #[test]
    fn split_devices_round_trip_and_a_file_without_them_is_whole() {
        let (tmp, store) = temp_store();
        let config = tmp.path().join("config");
        fs::create_dir_all(&config).unwrap();
        let split = serde_json::json!([{
            "vid": 6268,
            "pid": 1360,
            "regions": [
                { "region": "keyboard", "effect": "shipped:Radial wave",
                  "dimming": { "source": "sound:volume", "floor": 20 } },
                { "region": "lid", "effect": "shipped:Breathing",
                  "dimming": { "source": "system:cpuTemp", "floor": 20 } },
                { "region": "base", "effect": "shipped:Starry night" }
            ],
            "effectParams": [
                { "region": "keyboard", "effect": "shipped:Radial wave",
                  "values": { "speed": 120 }, "bindings": { "hue": "sound:tone" } }
            ]
        }]);
        fs::write(
            config.join("settings.json"),
            serde_json::json!({ "version": 3, "splitDevices": split }).to_string(),
        )
        .unwrap();

        let settings = store.read_settings().unwrap();
        assert_eq!(
            settings.region_effect(6268, 1360, "base"),
            Some("shipped:Starry night")
        );
        assert_eq!(
            settings.region_dimming(6268, 1360, "lid"),
            Some(&following("system:cpuTemp"))
        );
        store.write_settings(&settings).unwrap();
        let written: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(config.join("settings.json")).unwrap())
                .unwrap();
        assert_eq!(written["splitDevices"], split);

        fs::write(config.join("settings.json"), r#"{"version": 3}"#).unwrap();
        let whole = store.read_settings().unwrap();
        assert!(whole.split_devices.is_empty() && whole.split(6268, 1360).is_none());
    }

    // ------------------------------------------------- starting values

    /// Where an effect makes sense and what it needs, as its module says:
    /// absent, it was written for keys; `keyboard` is the older word for them;
    /// a kind or a capability nobody knows is refused with a sentence.
    #[test]
    fn an_effect_says_where_it_makes_sense_and_what_it_needs() {
        let read = |extra: &str| declared_fields(&format!(r#"{{"params": {{}}{extra}}}"#));
        let plain = read("").unwrap();
        assert_eq!(
            (plain.kinds, plain.requires),
            (vec!["keys".to_owned()], vec![])
        );
        assert_eq!(read(r#", "kinds": ["keyboard"]"#).unwrap().kinds, ["keys"]);
        assert_eq!(read(r#", "kinds": "all""#).unwrap().kinds, ["all"]);
        assert_eq!(
            read(r#", "kinds": ["keys", "zones"], "requires": ["matrix"]"#)
                .unwrap()
                .requires,
            ["matrix"]
        );
        assert!(read(r#", "kinds": ["mouse"]"#)
            .err()
            .unwrap()
            .contains("'keys'"));
        assert!(read(r#", "kinds": []"#).is_err());
        assert!(read(r#", "requires": ["hue"]"#)
            .err()
            .unwrap()
            .contains("matrix"));
    }

    /// A file the library leaves out, for its extension in capitals, is not
    /// written over where the system takes both names for one.
    #[test]
    fn a_file_the_library_does_not_list_is_not_replaced() {
        let (_guard, store) = temp_store();
        fs::create_dir_all(&store.user_dir).unwrap();
        let theirs = store.user_dir.join("Tide.TS");
        fs::write(&theirs, "theirs").unwrap();
        let added = store.add_effect("Tide", &solid_effect("00ff00"));
        if store.user_dir.join("tide.ts").exists() {
            assert_eq!(added.unwrap_err().code, "effectExists");
        }
        assert_eq!(fs::read_to_string(&theirs).unwrap(), "theirs");
    }

    /// What an assistant adds never lights up on its own: the name of an effect
    /// gone from the folder is refused as long as something would show it.
    #[test]
    fn an_effect_added_takes_no_name_something_still_shows() {
        let (_guard, store) = temp_store();
        let source = solid_effect("00ff00");
        let device = serde_json::json!({ "vid": 5426, "pid": 658 });
        let with = |part: serde_json::Value| -> serde_json::Value {
            let mut whole = device.clone();
            whole
                .as_object_mut()
                .unwrap()
                .extend(part.as_object().unwrap().clone());
            whole
        };
        let layer = serde_json::json!({ "id": "l1", "effect": "user:Tide" });
        let rule = |part: &str| {
            serde_json::json!({ "rules": [{
                "id": "r", "devices": [device.clone()], "when": { "kind": "cron", "expr": "0 * * * *" },
                part: { "effect": "user:Tide" },
            }] })
        };
        for shown in [
            serde_json::json!({ "activeEffects": [with(serde_json::json!({ "effect": "user:Tide" }))] }),
            serde_json::json!({ "splitDevices": [with(
                serde_json::json!({ "regions": [{ "region": "lid", "effect": "user:Tide" }] })
            )] }),
            serde_json::json!({ "layers": [with(serde_json::json!({ "stack": [layer] }))] }),
            rule("show"),
            rule("layer"),
        ] {
            let mut settings = shown.clone();
            settings["version"] = SETTINGS_VERSION.into();
            let settings: Settings = serde_json::from_value(settings).unwrap();
            store.write_settings(&settings).unwrap();
            for name in ["Tide", "tide"] {
                let refused = store.add_effect(name, &source).unwrap_err();
                assert_eq!(refused.code, "effectNameInUse", "{shown}");
            }
            assert!(store.list_effects().unwrap().is_empty(), "nothing written");
        }
        store.write_settings(&Settings::default()).unwrap();
        let (entry, hash) = store.add_effect("Tide", &source).unwrap();
        assert_eq!(entry.id, "user:Tide");
        assert_eq!(entry.hash, Some(hash));
    }

    /// Offered on a device when its lights are ones the effect makes sense on
    /// and the device has what it needs: a grid for an effect reading rows,
    /// keys for one reading presses.
    #[test]
    fn an_effect_is_offered_where_it_applies() {
        let keys = crate::default_layout();
        // Read from the built-in file, not from the layouts kept for the machine
        // the tests run on: the m18's zones now name their machine (#328).
        let zones = candeo_device::definition::BUILTIN
            .iter()
            .find(|(file, _)| *file == "alienware-m18-r1-zones.json")
            .map(|(_, json)| candeo_device::definition::load(json).unwrap())
            .expect("the zones around the m18");
        assert_eq!(zones.lights, candeo_device::Lights::Zones);
        assert!(keys.grid && !zones.grid);
        let effect = |kinds: &[&str], requires: &[&str], reads_keys: bool| Manifest {
            kinds: kinds.iter().map(|k| k.to_string()).collect(),
            requires: requires.iter().map(|c| c.to_string()).collect(),
            reads_keys,
            ..declared_manifest()
        };
        let pulse = effect(&["all"], &[], false);
        let rain = effect(&["all"], &["matrix"], false);
        let written_for_keys = effect(&["keys"], &[], false);
        let ripples = effect(&["all"], &["geometry"], true);
        assert!(pulse.applies_to(keys) && pulse.applies_to(zones));
        assert!(rain.applies_to(keys) && !rain.applies_to(zones));
        assert!(written_for_keys.applies_to(keys) && !written_for_keys.applies_to(zones));
        assert!(ripples.applies_to(keys) && !ripples.applies_to(zones));
        // The shipped Gauge, as it declares itself: on both.
        let (_guard, store) = temp_store();
        store.seed_shipped(&crate::shipped::ALL).unwrap();
        let hash = sha256_hex(crate::shipped::source("Gauge").as_bytes());
        let gauge = store.compile_effect(&shipped("Gauge"), &hash).unwrap();
        assert!(gauge.manifest.applies_to(keys) && gauge.manifest.applies_to(zones));
    }

    /// A manifest declaring three parameters, one of them without `default`.
    fn declared_manifest() -> Manifest {
        Manifest {
            name: "Balayage".into(),
            description: empty_text(),
            params: serde_json::json!({
                "speed":  { "kind": "number",  "label": "Vitesse", "default": 120 },
                "bounce": { "kind": "boolean", "label": "Rebond",  "default": false },
                "muet":   { "kind": "number",  "label": "Sans défaut" }
            })
            .as_object()
            .unwrap()
            .clone(),
            api_version: EFFECTS_API_VERSION,
            reads_keys: false,
            reads_clock: false,
            reads_signals: false,
            reads_audio: false,
            reads_system: false,
            game: None,
            kinds: keys_only(),
            requires: Vec::new(),
        }
    }

    /// **The nominal case of the tray icon**: starting an effect with no window
    /// must give the same lighting as starting it from the gallery — so the
    /// manifest defaults, overridden by what was kept.
    #[test]
    fn starting_values_come_from_the_manifest_and_are_overridden() {
        let stored = to_map(&[("speed", serde_json::json!(40))]);
        let starting = starting_params(&declared_manifest(), Some(&stored));

        assert_eq!(starting.get("speed"), Some(&serde_json::json!(40)));
        assert_eq!(starting.get("bounce"), Some(&serde_json::json!(false)));
    }

    /// With nothing kept, what the effect declares, and nothing more: a parameter
    /// without `default` is left to the effect rather than guessed.
    #[test]
    fn a_param_without_default_is_not_invented() {
        let starting = starting_params(&declared_manifest(), None);

        assert_eq!(starting.len(), 2, "starting values: {starting:?}");
        assert!(!starting.contains_key("muet"));
    }

    /// **Limited to declared parameters**, as on the window side: a value kept for
    /// a parameter the effect no longer has disappears on its own, instead of
    /// travelling to a loop that no longer reads it.
    #[test]
    fn an_orphan_setting_does_not_reach_the_loop() {
        let stored = to_map(&[
            ("speed", serde_json::json!(40)),
            ("disparu", serde_json::json!(7)),
        ]);
        let starting = starting_params(&declared_manifest(), Some(&stored));

        assert!(!starting.contains_key("disparu"));
        assert_eq!(starting.get("speed"), Some(&serde_json::json!(40)));
    }

    // ------------------------------------------------- TypeScript mirrors

    /// The mirror, read as is.
    const CANDEO_TS: &str = include_str!("../../src/api/candeo.ts");

    /// The field names of an interface in `candeo.ts`.
    ///
    /// A plain text scan, and that is enough: there is no attempt to understand
    /// TypeScript, only to pick the identifier at the start of the lines of an
    /// `export interface X { … }` block. A comment line carries none — the filter
    /// on identifier characters rules it out, including when the sentence contains
    /// a colon.
    fn ts_fields(name: &str) -> BTreeSet<String> {
        let header = format!("export interface {name} {{");
        let begin = CANDEO_TS
            .find(&header)
            .unwrap_or_else(|| panic!("\"{header}\" not found in src/api/candeo.ts"));
        let body = &CANDEO_TS[begin..];
        let end = body
            .find("\n}")
            .unwrap_or_else(|| panic!("interface \"{name}\" is not closed"));
        body[..end]
            .lines()
            .skip(1)
            .filter_map(|line| {
                let (field, _) = line.trim().split_once(':')?;
                let field = field.trim_end_matches('?');
                (!field.is_empty() && field.chars().all(|c| c.is_ascii_alphanumeric()))
                    .then(|| field.to_string())
            })
            .collect()
    }

    /// Compares the **serialized** fields of a struct with those `candeo.ts`
    /// declares for its mirror.
    ///
    /// Serialization rather than the declaration: it is what tells what actually
    /// lands in `settings.json`, `rename_all` and `skip_serializing` included.
    /// `legacy_log_level` is therefore rightly absent — it is read, never written
    /// back — and the mirror does not have to carry it.
    fn mirror(ts_name: &str, value: &impl Serialize) {
        let json = serde_json::to_value(value).expect("serialization");
        let rust: BTreeSet<String> = json
            .as_object()
            .unwrap_or_else(|| panic!("\"{ts_name}\" does not serialize to an object"))
            .keys()
            .cloned()
            .collect();
        let ts = ts_fields(ts_name);

        let missing_from_ts: Vec<&String> = rust.difference(&ts).collect();
        let missing_from_rust: Vec<&String> = ts.difference(&rust).collect();
        assert!(
            missing_from_ts.is_empty() && missing_from_rust.is_empty(),
            "\"{ts_name}\" diverged from its mirror:\n  \
             missing from src/api/candeo.ts: {missing_from_ts:?}\n  \
             missing from storage.rs: {missing_from_rust:?}"
        );
    }

    /// `Settings` is written on both sides of the IPC, and nothing ties the two
    /// together at compile time.
    ///
    /// A field added here and forgotten in `candeo.ts` does not show on read —
    /// `#[serde(default)]` fills it in — but the window that reads then rewrites
    /// the file **erases what its type does not name**. The field that nearly went
    /// that way is `logLevel`, precisely the one the log initialization depends
    /// on: the loss would have shown at the next startup, for whoever had just
    /// raised the level to understand a failure — the only moment this setting
    /// matters.
    ///
    /// Same guard as `STATE_CHANGED` and the window label: the word "mirror" is a
    /// promise, and this keeps it.
    /// PRIVACY.md: a unit's serial is never written down. A file an earlier
    /// version wrote with it reads as its fingerprint, the next write leaves the
    /// serial out, and the unit is still told apart from another of its model.
    #[test]
    fn a_serial_is_kept_as_its_fingerprint_only() {
        let serial = "XY24ABCDEFG0001";
        let mut settings: Settings = serde_json::from_value(serde_json::json!({
            "devices": [{ "vid": 5426, "pid": 658, "serial": serial, "state": "adopted" }]
        }))
        .expect("settings");
        settings.absorb_legacy();
        assert_eq!(
            settings.devices[0].fingerprint.as_deref(),
            Some(crate::journal::fingerprint(serial).as_str())
        );
        assert!(!serde_json::to_string(&settings).unwrap().contains(serial));
        assert_eq!(
            settings.device_state(5426, 658, Some(serial)),
            DeviceState::Adopted
        );
        assert_eq!(
            settings.device_state(5426, 658, Some("XY24ABCDEFG0002")),
            DeviceState::Detected,
            "another unit of the model is not the one adopted"
        );

        let mut fresh = Settings::default();
        fresh.set_device_state(5426, 658, Some(serial), DeviceState::Adopted);
        fresh.set_brightness(5426, 658, Some(serial), 40);
        assert!(!serde_json::to_string(&fresh).unwrap().contains(serial));
    }

    /// #373: a build writes back what it does not know. One that kept only its
    /// own fields erased what a newer one had added: every rule, once.
    #[test]
    fn what_this_version_does_not_know_is_written_back() {
        let file = serde_json::json!({
            "version": SETTINGS_VERSION,
            "preferences": { "language": "fr", "fromLater": { "on": true } },
            "devices": [{ "vid": 5426, "pid": 658, "state": "adopted", "fromLater": [1, 2] }],
            "activeEffects": [],
            "effectParams": [],
            "shippedEffects": {},
            "rules": [],
            "fromLater": { "kept": "as is" }
        });
        let settings: Settings = serde_json::from_value(file).expect("settings");
        assert_eq!(
            settings.preferences.language,
            LanguageSetting::Chosen(Language::Fr),
            "what it knows is read"
        );
        assert_eq!(settings.devices[0].state, DeviceState::Adopted);

        let written = serde_json::to_value(&settings).expect("serialization");
        assert_eq!(written["fromLater"], serde_json::json!({ "kept": "as is" }));
        assert_eq!(
            written["preferences"]["fromLater"],
            serde_json::json!({ "on": true })
        );
        assert_eq!(
            written["devices"][0]["fromLater"],
            serde_json::json!([1, 2])
        );
        assert!(
            written.get("logLevel").is_none(),
            "the legacy root key is still not written"
        );
    }

    /// A device entry back to `detected` goes, unless it holds what a newer
    /// version decided: that is a decision too, even unread.
    #[test]
    fn an_entry_holding_unknown_fields_is_not_inert() {
        let mut record: DeviceRecord = serde_json::from_value(serde_json::json!({
            "vid": 5426, "pid": 658, "state": "detected", "fromLater": true
        }))
        .expect("a record");
        assert!(!record.is_inert());
        record.unknown.clear();
        assert!(record.is_inert());
    }

    #[test]
    fn settings_have_the_same_fields_on_both_sides() {
        // Every `Option` filled in: a field omitted by `skip_serializing_if`
        // would be missing from the comparison, and the test would let through
        // exactly what it watches for.
        let preferences = Preferences {
            log_level: Some(LogLevel::Debug),
            language: LanguageSetting::Chosen(Language::En),
            resume_effects: false,
            log_files_kept: 0,
            theme: Theme::Dark,
            check_for_updates: false,
            automations_paused: true,
            kept: BTreeMap::new(),
            unknown: serde_json::Map::new(),
        };
        mirror("Preferences", &preferences);
        // A rule with every part present.
        let mut rule: crate::automations::resolver::Rule =
            serde_json::from_value(serde_json::json!({
                "id": "night", "name": "Night", "enabled": true,
                "devices": [{ "vid": 5426, "pid": 658 }],
                "when": { "kind": "cron", "expr": "0 22 * * *" },
                "show": {
                    "effect": "hardware:off", "params": {},
                    "bindings": { "colour": "signal:status" }
                },
                "for": { "seconds": 32400, "untilPressed": true },
                "game": "cs2"
            }))
            .expect("a rule");
        mirror("RuleShow", rule.show.as_ref().expect("a show"));
        mirror("RuleDuration", &rule.lasts);
        let layer: crate::automations::resolver::RuleLayer =
            serde_json::from_value(serde_json::json!({
                "effect": "shipped:Counter-Strike 2", "params": {},
                "bindings": { "colour": "signal:status" },
                "mask": { "group": "functionRow", "keys": ["29"] },
                "blend": "cover", "opacity": 40
            }))
            .expect("a layer");
        mirror("RuleLayer", &layer);
        mirror("RuleMask", &layer.mask);
        // A rule has one or the other; its type names both.
        rule.layer = Some(layer);
        mirror("Rule", &rule);
        let serialized = serde_json::to_value(&rule).expect("serialization");
        mirror("CronTrigger", &serialized["when"]);
        let idle = crate::automations::resolver::Trigger::Idle { minutes: 10 };
        mirror("IdleTrigger", &idle);
        let app = crate::automations::resolver::Trigger::App {
            name: "Code.exe".into(),
        };
        mirror("AppTrigger", &app);
        let region = RegionRecord {
            region: "lid".into(),
            effect: Some("shipped:Rain".into()),
            dimming: Some(following("sound:bass")),
        };
        let region_params = RegionEffectParamsRecord {
            region: "lid".into(),
            effect: "shipped:Rain".into(),
            values: serde_json::Map::new(),
            bindings: [("speed".to_string(), "signal:volume".to_string())].into(),
        };
        let split = SplitDeviceRecord {
            vid: 0x187c,
            pid: 0x0550,
            regions: vec![region.clone()],
            effect_params: vec![region_params.clone()],
        };
        mirror("SplitDeviceRecord", &split);
        mirror("RegionRecord", &region);
        mirror("RegionEffectParamsRecord", &region_params);
        let preset = crate::presets::PresetRecord {
            effect: "shipped:Rain".into(),
            name: "Storm".into(),
            values: serde_json::Map::new(),
            bindings: [("speed".to_string(), "sound:volume".to_string())].into(),
            unknown: serde_json::Map::new(),
        };
        mirror("PresetRecord", &preset);
        mirror(
            "Settings",
            &Settings {
                preferences,
                split_devices: vec![split],
                presets: vec![preset],
                layers: serde_json::from_value(serde_json::json!([
                    { "vid": 5426, "pid": 658, "stack": [{ "id": "l1", "effect": "shipped:Rain" }] }
                ]))
                .expect("a stack"),
                saved_layers: serde_json::from_value(serde_json::json!([
                    { "name": "Rain", "effect": "shipped:Rain" }
                ]))
                .expect("a saved layer"),
                saved_masks: serde_json::from_value(serde_json::json!([
                    { "id": "k1", "name": "Escape", "keys": ["01"] }
                ]))
                .expect("a saved mask"),
                ..Settings::default()
            },
        );
        mirror(
            "DeviceRecord",
            &DeviceRecord {
                vid: 0x1532,
                pid: 0x0290,
                fingerprint: Some("0123456789abcdef".into()),
                legacy_serial: None,
                state: DeviceState::Adopted,
                brightness: Some(DEFAULT_BRIGHTNESS),
                dimming: Some(following("sound:bass")),
                kept_state: None,
                unknown: serde_json::Map::new(),
            },
        );
        mirror("Dimming", &following("sound:bass"));
        mirror(
            "ActiveEffectRecord",
            &ActiveEffectRecord {
                vid: 0x1532,
                pid: 0x0290,
                effect: "onde".into(),
            },
        );
        mirror(
            "EffectParamsRecord",
            &EffectParamsRecord {
                vid: 0x1532,
                pid: 0x0290,
                effect: "onde".into(),
                values: serde_json::Map::new(),
                bindings: [("speed".to_string(), "signal:volume".to_string())].into(),
            },
        );
    }

    /// A drift of `EFFECTS_API_VERSION` was only caught in **one** direction.
    ///
    /// A manifest announcing a version newer than the Rust side is refused at
    /// install, and that is what the comment in `candeo.ts` calls "not silent".
    /// But in the other direction nothing fires: if the Rust side moved to 2
    /// without the TypeScript, the editor would keep stamping
    /// `apiVersion: 1` on effects written against the new API, and the comparison
    /// would accept them all — 1 is indeed lower than 2. The effects would be
    /// installed under a version they do not follow, and the day that version was
    /// used to refuse something, it would refuse the wrong things.
    #[test]
    fn effects_api_version_is_the_same_on_both_sides() {
        let raw_version = CANDEO_TS
            .lines()
            .find_map(|l| l.trim().strip_prefix("export const EFFECTS_API_VERSION = "))
            .expect("\"export const EFFECTS_API_VERSION\" not found in src/api/candeo.ts")
            .trim()
            .trim_end_matches(';');
        let declared: u32 = raw_version
            .parse()
            .unwrap_or_else(|e| panic!("unreadable version \"{raw_version}\" in candeo.ts: {e}"));

        assert_eq!(
            declared, EFFECTS_API_VERSION,
            "src/api/candeo.ts announces version {declared}, storage.rs {EFFECTS_API_VERSION}"
        );
    }
}
