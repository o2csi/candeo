//! What an assistant changes of what a person has: their lighting, their effects
//! and their presets (`docs/design/mcp-server.md` §3).
//!
//! A change is **prepared**, then **made**, each in one go on the main thread.
//! Preparing refuses what cannot be done, and says what the person has to agree
//! to. Making it reads again what would be lost: what someone agreed to is what
//! they were shown, or nothing.
//!
//! Generic over [`Candeo`], as the server is over its host: the tests make the
//! same changes, on real files, with a stand-in for the lights and the window.

use std::sync::{Arc, Mutex};

use candeo_device::Layout;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use super::authoring::{self, departures, same_value, still_fitting};
use super::domain::{entry, known, saved};
use super::server::{Domain, Refusal};
use super::views::PresetsView;
use crate::activity::{Cause, Change as Happened};
use crate::failure::Failure;
use crate::presets::PresetRecord;
use crate::runtime::workbench::{self, Drawing};
use crate::runtime::{Bindings, DeviceEngineStatus, EffectStart};
use crate::storage::{
    Applied, Belongings, EffectEntry, EffectKey, EffectState, EffectUse, Manifest, Settings, Store,
};
use crate::{DeviceRef, LayoutInfo, Scope};

/// What a change acts on, beside the files.
pub(crate) trait Candeo {
    fn store(&self) -> Result<Store, Failure>;
    /// The definition a device is open with; `None` when it is not open.
    fn opened(&self, device: DeviceRef) -> Option<&'static Layout>;
    fn engine(&self) -> Vec<DeviceEngineStatus>;
    /// Starts an effect as *Apply* does, remembering nothing.
    fn start(&self, device: DeviceRef, part: Scope, start: EffectStart) -> Result<(), Failure>;
    /// Ends the rules on a device, as any gesture on it does.
    fn end_rules(&self, device: DeviceRef);
    /// Stops what runs, as *Stop* does once nothing is remembered.
    /// `interrupted`: a rule was showing its effect.
    fn go_dark(&self, device: DeviceRef, part: Scope, interrupted: bool) -> Result<(), Failure>;
    /// Stops an effect wherever it runs, the gallery's preview included, and
    /// says on which devices it did.
    fn stop_everywhere(&self, effect: &str) -> Vec<DeviceRef>;
    /// Brings the window forward, opening it if there is none.
    fn reveal(&self) -> Result<(), Failure>;
    /// Tells the window what to read again.
    fn changed(&self, what: Changed<'_>);
    fn record(&self, device: DeviceRef, region: Option<&str>, change: Happened, cause: Cause);
}

/// What changed without the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Changed<'a> {
    Effects,
    Presets,
    /// This effect is gone, with everything kept for it.
    Deleted(&'a str),
    /// What a device runs, and the values kept for it there.
    Applied,
    /// Whether assistants ask before they apply or stop.
    Asking,
}

// ---------------------------------------------------------------- the call

/// Who asks, and what the log says of the call.
#[derive(Clone)]
pub(crate) struct Caller {
    /// The name the assistant had when it called.
    pub assistant: String,
    pub trace: Arc<Mutex<Trace>>,
}

/// What the audit line says of a call: what Candeo recognised of its arguments,
/// never the arguments themselves, which may hold anything.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Trace {
    pub device: Option<DeviceRef>,
    pub region: Option<String>,
    pub effect: Option<String>,
    pub confirmed: Confirmed,
}

/// How a change was allowed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Confirmed {
    /// It takes nobody's agreement.
    #[default]
    NotNeeded,
    /// Someone agreed in the window.
    Window,
    /// Assistants may light without asking.
    NotAsked,
    /// It takes one, and did not get it.
    No,
}

impl Confirmed {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::NotNeeded => "not needed",
            Self::Window => "window",
            Self::NotAsked => "not asked",
            Self::No => "no",
        }
    }
}

impl Caller {
    pub(crate) fn new(assistant: String) -> Self {
        Self {
            assistant,
            trace: Arc::default(),
        }
    }

    /// Notes the effect a call names, when Candeo knows it: by its file, or by
    /// presets that outlived it.
    pub(crate) fn recognise(&self, d: &impl Candeo, id: &str) {
        let Ok(store) = d.store() else { return };
        let presets = || store.read_settings().map(|s| !s.presets_of(id).is_empty());
        if entry(&store, id).is_ok() || presets().unwrap_or(false) {
            self.effect(id);
        }
    }

    pub(crate) fn confirmed(&self, how: Confirmed) {
        self.trace.lock().unwrap().confirmed = how;
    }

    pub(crate) fn effect(&self, id: &str) {
        self.trace.lock().unwrap().effect = Some(id.to_owned());
    }

    fn on(&self, device: DeviceRef, region: Option<&str>) {
        let mut trace = self.trace.lock().unwrap();
        trace.device = Some(device);
        trace.region = region.map(str::to_owned);
    }

    fn cause(&self) -> Cause {
        Cause::Assistant {
            name: self.assistant.clone(),
        }
    }
}

// ---------------------------------------------------------------- refusals

/// What was agreed to is no longer what would happen.
fn changed_meanwhile() -> Failure {
    Failure::new("mcpChangedMeanwhile")
}

/// Something changed, and not all of it.
fn partly_done() -> Failure {
    Failure::new("mcpPartlyDone")
}

fn invalid(detail: impl std::fmt::Display) -> Failure {
    Failure::new("mcpInvalidArguments").with("detail", detail)
}

// ---------------------------------------------------------------- inputs

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct ApplyInput {
    /// The device to light: one that is open.
    pub device: DeviceRef,
    /// The region, by its id, on a device split into regions; absent, the whole
    /// device.
    #[serde(default)]
    pub region: Option<String>,
    /// The effect's id: `shipped:Rain`, `user:Rain`.
    pub effect: String,
    /// Settings' values, by name; the others take the effect's default. Without
    /// `params`, `bindings` or `preset`, the settings the person last had for this
    /// effect there.
    #[serde(default)]
    pub params: Option<Map<String, Value>>,
    /// Settings following something, by name: `signal:<name>`; `sound:` and one
    /// of `volume`, `beat`, `bass`, `mids`, `highs`, `tone`; `system:` and one of
    /// `cpu`, `memory`, `gpu`, `cpuTemp`, `gpuTemp`, `cpuPower`.
    #[serde(default)]
    pub bindings: Option<Bindings>,
    /// One of the effect's presets, by its name, instead of `params` and
    /// `bindings`.
    #[serde(default)]
    pub preset: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct StopInput {
    /// The device whose effect to stop: one that is open.
    pub device: DeviceRef,
    /// The region, by its id, on a device split into regions; absent, the whole
    /// device.
    #[serde(default)]
    pub region: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct DeleteEffectInput {
    /// The effect's id: `user:Rain`. A shipped one cannot be deleted.
    pub id: String,
}

#[derive(Serialize, JsonSchema)]
pub(crate) struct DeletedView {
    /// The id of the effect that is gone.
    pub deleted: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct DeletePresetInput {
    /// The effect's id.
    pub effect: String,
    /// The preset's name.
    pub name: String,
}

// ---------------------------------------------------------------- plans

/// What came of preparing a change.
pub(crate) enum Prepared {
    /// There is nothing to change: the answer.
    Done(Value),
    /// Nothing of that name exists: it is an addition, which asks nobody.
    Free,
    Ask(Box<Plan>),
}

/// A change ready to be made.
pub(crate) struct Plan {
    /// What it does, as the window says it.
    pub view: Value,
    pub drawn: Option<Drawn>,
    pub caller: Caller,
    change: Change,
}

/// What the window draws of a change.
pub(crate) struct Drawn {
    source: String,
    /// The device or the region to draw on; `None`, the lights a check would
    /// take.
    on: Option<Target>,
    values: Map<String, Value>,
    bindings: Bindings,
    /// The code refusing the change when the effect does not render; `None` when
    /// it is made without a drawing.
    refused: Option<(&'static str, String)>,
}

enum Change {
    Apply(Apply),
    Stop(Target),
    ReplaceEffect {
        key: EffectKey,
        source: String,
        lost: Lost,
    },
    DeleteEffect {
        key: EffectKey,
        lost: Lost,
    },
    ReplacePreset {
        was: PresetRecord,
        key: EffectKey,
        /// The effect's file the settings were checked against.
        source: String,
        values: Map<String, Value>,
        bindings: Bindings,
    },
    DeletePreset {
        was: PresetRecord,
    },
}

struct Apply {
    target: Target,
    key: EffectKey,
    source: String,
    start: EffectStart,
    /// What to keep: what departs from the effect's defaults.
    kept: Map<String, Value>,
}

/// Where an effect is applied or stopped.
#[derive(Clone, Copy)]
struct Target {
    device: DeviceRef,
    layout: &'static Layout,
    part: Scope,
}

impl Target {
    /// The device a call names, open, and the part of it. `caller` notes each as
    /// it is recognised: a refusal says them too.
    fn find(
        d: &impl Candeo,
        caller: &Caller,
        settings: &Settings,
        device: DeviceRef,
        region: Option<&str>,
    ) -> Result<Self, Failure> {
        known(device)?;
        caller.on(device, None);
        let layout = d
            .opened(device)
            .ok_or_else(|| Failure::new("deviceNotOpen").with("device", device))?;
        let ids = || {
            let ids: Vec<&str> = layout.regions.iter().map(|r| r.id).collect();
            ids.join(", ")
        };
        let part = match (region, crate::split(settings, layout)) {
            (None, false) => Scope::Whole,
            (None, true) => {
                let detail = format!("{device} is split into regions: name one of {}", ids());
                return Err(invalid(detail));
            }
            (Some(_), false) => {
                return Err(invalid(format!(
                    "{device} is not split into regions: name none"
                )))
            }
            (Some(id), true) => Scope::Region(layout.region(id).ok_or_else(|| {
                invalid(format!(
                    "{device} has no such region: name one of {}",
                    ids()
                ))
            })?),
        };
        caller.on(device, part.region());
        Ok(Self {
            device,
            layout,
            part,
        })
    }

    fn region(&self) -> Option<&'static str> {
        self.part.region()
    }

    /// Fails unless the device is still open with the same definition, and split
    /// or whole as it was: its region is then the same lights.
    fn still_there(&self, d: &impl Candeo, settings: &Settings) -> Result<(), Failure> {
        let same = d
            .opened(self.device)
            .is_some_and(|now| std::ptr::eq(now, self.layout));
        if same && crate::split(settings, self.layout) == self.region().is_some() {
            Ok(())
        } else {
            Err(changed_meanwhile())
        }
    }

    /// The device, as every view of a change names it.
    fn named(&self) -> (Value, Value) {
        let region = match self.part {
            Scope::Whole => Value::Null,
            Scope::Region(region) => json!(region.name),
        };
        (json!(self.layout.name), region)
    }

    fn applied<'a>(&self, settings: &'a Settings) -> Option<&'a str> {
        settings.applied(self.device.vid, self.device.pid, self.region())
    }
}

/// What a device runs, the rule showing its effect there apart.
#[derive(Default, PartialEq)]
struct Runs {
    /// The rule interrupting it: its id, its name and the effect it shows.
    rule: Option<(String, String, String)>,
    /// Whether anything is drawn, layers alone included.
    drawing: bool,
    whole: Option<String>,
    regions: Vec<(String, String)>,
}

impl Runs {
    fn of(d: &impl Candeo, device: DeviceRef) -> Self {
        let engine = d.engine();
        let Some(status) = engine.iter().find(|s| s.device == device) else {
            return Self::default();
        };
        Self::read(status)
    }

    fn read(status: &DeviceEngineStatus) -> Self {
        let status = &status.status;
        let rule = status.interruption.as_ref();
        let running = status.running && rule.is_none();
        let regions = status.regions.iter().flatten().filter(|r| r.running);
        Self {
            rule: rule.map(|r| (r.rule.clone(), r.name.clone(), r.effect.clone())),
            drawing: status.running,
            // Split, the engine names no effect for the whole.
            whole: status.effect_id.clone().filter(|_| running),
            regions: regions
                .filter_map(|r| Some((r.region.clone(), r.effect_id.clone()?)))
                .collect(),
        }
    }

    /// The effect running on a part, a rule's left out.
    fn on(&self, region: Option<&str>) -> Option<&str> {
        match region {
            None => self.whole.as_deref(),
            Some(id) => self
                .regions
                .iter()
                .find(|(region, _)| region == id)
                .map(|(_, effect)| effect.as_str()),
        }
    }

    fn rule_view(&self) -> Value {
        match &self.rule {
            Some((_, name, effect)) => json!({ "name": name, "effect": effect }),
            None => Value::Null,
        }
    }
}

/// What replacing or deleting an effect loses, with where it is used: compared
/// when someone agrees with what they were shown.
#[derive(PartialEq)]
struct Lost {
    source: Vec<u8>,
    uses: Vec<EffectUse>,
    /// Where it runs without being remembered there.
    runs: Vec<(DeviceRef, Option<String>)>,
    /// What a deletion takes with it; empty for a replacement, which leaves it.
    belongings: Belongings,
}

impl Lost {
    fn read(
        d: &impl Candeo,
        store: &Store,
        settings: &Settings,
        key: &EffectKey,
        deleted: bool,
    ) -> Result<Self, Failure> {
        let id = key.to_string();
        let mut runs = Vec::new();
        for status in d.engine() {
            let DeviceRef { vid, pid } = status.device;
            let now = Runs::read(&status);
            let regions = now.regions.iter().map(|(r, e)| (Some(r.as_str()), e));
            let whole = now.whole.iter().map(|e| (None, e));
            for (region, effect) in whole.chain(regions) {
                if *effect == id && settings.applied(vid, pid, region) != Some(&id) {
                    runs.push((status.device, region.map(str::to_owned)));
                }
            }
        }
        Ok(Self {
            source: store.effect_bytes(key)?,
            uses: settings.uses(|effect| effect == id),
            runs,
            belongings: if deleted {
                settings.belongings(&id)
            } else {
                Belongings::default()
            },
        })
    }

    /// Where the effect is used, once each.
    fn uses_view(&self) -> Vec<Value> {
        let place = |kind: &str, device: DeviceRef, region: Option<&str>| {
            let layout = known(device).ok();
            let name = layout.map_or_else(|| device.to_string(), |l| l.name.to_owned());
            let region = region.map(|id| match layout.and_then(|l| l.region(id)) {
                Some(region) => json!(region.name),
                None => json!(id),
            });
            json!({ "kind": kind, "device": name, "region": region })
        };
        let kept = self.uses.iter().map(|used| match used {
            EffectUse::Device { device } => place("applied", *device, None),
            EffectUse::Region { device, region } => place("applied", *device, Some(region)),
            EffectUse::Layer { device, region } => place("layer", *device, region.as_deref()),
            EffectUse::Rule { name, over } => {
                json!({ "kind": if *over { "ruleLayer" } else { "rule" }, "name": name })
            }
        });
        let runs = self
            .runs
            .iter()
            .map(|(device, region)| place("runs", *device, region.as_deref()));
        let mut views: Vec<Value> = Vec::new();
        for view in kept.chain(runs) {
            // Two rules may have one name.
            if view["device"].is_null() || !views.contains(&view) {
                views.push(view);
            }
        }
        views
    }
}

/// An effect of the library that can run, with the source its code comes from.
/// `caller` notes it once found, ready or not.
fn ready(
    store: &Store,
    caller: &Caller,
    id: &str,
) -> Result<(EffectEntry, EffectKey, String), Failure> {
    let found = entry(store, id)?;
    caller.effect(&found.id);
    let key = EffectKey::parse(id)?;
    if found.state != EffectState::Ready {
        return Err(Failure::new("mcpEffectNotReady").with("name", &key.name));
    }
    let source = store.effect_source(&key)?;
    Ok((found, key, source))
}

/// The values and bindings of a setting, as the window writes them.
fn setting(manifest: &Manifest, name: &str, value: Option<&Value>, follows: Option<&str>) -> Value {
    let spec = manifest.params.get(name);
    let value = value.or_else(|| spec.and_then(|s| s.get("default")));
    json!({ "name": name, "spec": spec, "value": value, "follows": follows })
}

pub(crate) fn prepare_apply(
    d: &impl Candeo,
    input: &ApplyInput,
    caller: Caller,
) -> Result<Prepared, Failure> {
    let given = input.params.is_some() || input.bindings.is_some();
    if input.preset.is_some() && given {
        return Err(invalid("give either preset, or params and bindings"));
    }
    let store = d.store()?;
    let settings = store.read_settings()?;
    let target = Target::find(d, &caller, &settings, input.device, input.region.as_deref())?;
    let (found, key, source) = ready(&store, &caller, &input.effect)?;
    let manifest = &found.manifest;
    let (vid, pid) = (target.device.vid, target.device.pid);
    let (values, bindings) = if let Some(name) = &input.preset {
        let preset = settings
            .preset(&found.id, name)
            .ok_or_else(|| crate::presets::not_found(name))?;
        still_fitting(manifest, Some(&preset.values), &preset.bindings)
    } else if given {
        let bindings = input.bindings.clone().unwrap_or_default();
        let bindings = crate::runtime::checked_bindings(bindings)?;
        let values = input.params.clone().unwrap_or_default();
        (
            authoring::settings_of(manifest, &values, &bindings)?,
            bindings,
        )
    } else {
        let (values, bindings) = settings.kept(vid, pid, target.region(), &found.id);
        still_fitting(manifest, values, &bindings)
    };
    let kept = departures(manifest, &values);

    let runs = Runs::of(d, target.device);
    let replaces = runs
        .on(target.region())
        .or_else(|| target.applied(&settings))
        .filter(|effect| *effect != found.id);
    let set = manifest.params.keys().filter_map(|name| {
        let follows = bindings.get(name).map(String::as_str);
        let shown = kept.contains_key(name) || follows.is_some();
        shown.then(|| setting(manifest, name, values.get(name), follows))
    });
    let (device, region) = target.named();
    let view = json!({
        "kind": "applyEffect",
        "device": device,
        "region": region,
        "effect": found.id,
        "replaces": replaces,
        "rule": runs.rule_view(),
        "othersReturn": others_return(&target, &runs),
        "preset": input.preset.as_ref().and_then(|name| settings.preset(&found.id, name))
            .map(|preset| preset.name.as_str()),
        "settings": set.collect::<Vec<_>>(),
    });

    let js = store.effect_js(&key)?;
    // The code and the source shown are one version, or a program was writing
    // the file just now.
    store.expect_source(&key, &source)?;
    Ok(Prepared::Ask(Box::new(Plan {
        view,
        drawn: Some(Drawn {
            source: source.clone(),
            on: Some(target),
            values: values.clone(),
            bindings: bindings.clone(),
            refused: Some(("mcpEffectFails", key.name.clone())),
        }),
        caller,
        change: Change::Apply(Apply {
            target,
            source,
            start: EffectStart {
                effect_id: found.id.clone(),
                js,
                params: Value::Object(values).to_string(),
                bindings,
            },
            kept,
            key,
        }),
    })))
}

/// Whether a change on one region gives the others back their own effects: a
/// rule held the whole device.
fn others_return(target: &Target, runs: &Runs) -> bool {
    target.region().is_some() && runs.rule.is_some() && target.layout.regions.len() > 1
}

pub(crate) fn prepare_stop<D: Domain>(
    d: &D,
    input: &StopInput,
    caller: Caller,
) -> Result<Prepared, Failure> {
    let settings = d.store()?.read_settings()?;
    let target = Target::find(d, &caller, &settings, input.device, input.region.as_deref())?;
    let runs = Runs::of(d, target.device);
    let running = runs.on(target.region());
    let applied = target.applied(&settings);
    let ruled = runs.rule.as_ref().map(|(_, _, effect)| effect.as_str());
    let Some(stops) = ruled.or(running).or(applied) else {
        return Ok(Prepared::Done(device_view(d, target.device)?));
    };
    caller.effect(stops);
    let (device, region) = target.named();
    let view = json!({
        "kind": "stopEffect",
        "device": device,
        "region": region,
        "effect": stops,
        "rule": runs.rule_view(),
        "forgets": applied.or(running).filter(|effect| *effect != stops),
        "othersReturn": others_return(&target, &runs),
    });
    Ok(Prepared::Ask(Box::new(Plan {
        view,
        drawn: None,
        caller,
        change: Change::Stop(target),
    })))
}

/// `sound`: a check of the source found nothing wrong.
pub(crate) fn prepare_replace_effect(
    d: &impl Candeo,
    name: &str,
    source: &str,
    sound: bool,
    caller: Caller,
) -> Result<Prepared, Failure> {
    let store = d.store()?;
    let Some(key) = store.user_effect(name)? else {
        return Ok(Prepared::Free);
    };
    let id = key.to_string();
    caller.effect(&id);
    let settings = store.read_settings()?;
    let lost = Lost::read(d, &store, &settings, &key, false)?;
    if lost.source == source.as_bytes() {
        let found = entry(&store, &id)?;
        let hash = found.hash.clone().unwrap_or_default();
        return Ok(Prepared::Done(answer(saved(found, hash))?));
    }
    if !sound {
        return Err(Failure::new("effectInvalid").with("name", &key.name));
    }
    let view = json!({
        "kind": "replaceEffect",
        "effect": id,
        "uses": lost.uses_view(),
        "source": source,
    });
    Ok(Prepared::Ask(Box::new(Plan {
        view,
        drawn: Some(Drawn {
            source: source.to_owned(),
            on: None,
            values: Map::new(),
            bindings: Bindings::new(),
            refused: Some(("effectInvalid", key.name.clone())),
        }),
        caller,
        change: Change::ReplaceEffect {
            key,
            source: source.to_owned(),
            lost,
        },
    })))
}

pub(crate) fn prepare_delete_effect(
    d: &impl Candeo,
    input: &DeleteEffectInput,
    caller: Caller,
) -> Result<Prepared, Failure> {
    let store = d.store()?;
    let key = EffectKey::parse(&input.id)?;
    store.check_deletable(&key)?;
    let id = key.to_string();
    caller.effect(&id);
    let settings = store.read_settings()?;
    let lost = Lost::read(d, &store, &settings, &key, true)?;
    let gone = &lost.belongings;
    let names = |names: Vec<&str>| json!(names);
    let view = json!({
        "kind": "deleteEffect",
        "effect": id,
        "uses": lost.uses_view(),
        "presets": names(gone.presets.iter().map(|p| p.name.as_str()).collect()),
        "savedLayers": names(gone.saved_layers.iter().map(|l| l.name.as_str()).collect()),
        "keptSettings": !(gone.kept.is_empty() && gone.kept_on_regions.is_empty()),
    });
    Ok(Prepared::Ask(Box::new(Plan {
        view,
        drawn: None,
        caller,
        change: Change::DeleteEffect { key, lost },
    })))
}

pub(crate) fn prepare_replace_preset(
    d: &impl Candeo,
    effect: &str,
    name: &str,
    values: &Map<String, Value>,
    bindings: Bindings,
    caller: Caller,
) -> Result<Prepared, Failure> {
    let store = d.store()?;
    let settings = store.read_settings()?;
    let Some(was) = settings.preset(effect, name) else {
        return Ok(Prepared::Free);
    };
    caller.effect(&was.effect);
    let (found, key, source) = ready(&store, &caller, effect)?;
    let bindings = crate::runtime::checked_bindings(bindings)?;
    let manifest = &found.manifest;
    let values = authoring::settings_of(manifest, values, &bindings)?;
    let changes = preset_changes(manifest, was, &values, &bindings);
    if changes.is_empty() {
        return Ok(Prepared::Done(answer(presets_of(&settings, effect))?));
    }
    let view = json!({
        "kind": "replacePreset",
        "effect": found.id,
        "preset": was.name,
        "changes": changes,
    });
    Ok(Prepared::Ask(Box::new(Plan {
        view,
        drawn: Some(Drawn {
            source: source.clone(),
            on: None,
            values: values.clone(),
            bindings: bindings.clone(),
            refused: None,
        }),
        caller,
        change: Change::ReplacePreset {
            was: was.clone(),
            key,
            source,
            values,
            bindings,
        },
    })))
}

/// Each setting a replacement changes, as it was and as it will be: its value,
/// the effect's default where the preset says none, and what it follows.
fn preset_changes(
    manifest: &Manifest,
    was: &PresetRecord,
    values: &Map<String, Value>,
    bindings: &Bindings,
) -> Vec<Value> {
    let mut names: Vec<&String> = manifest.params.keys().collect();
    // Settings the effect no longer declares go.
    for name in was.values.keys().chain(was.bindings.keys()) {
        if !names.contains(&name) {
            names.push(name);
        }
    }
    let at = |name: &str, values: &Map<String, Value>, bindings: &Bindings| {
        let follows = bindings.get(name).map(String::as_str);
        setting(manifest, name, values.get(name), follows)
    };
    let mut changes = Vec::new();
    for name in names {
        let before = at(name, &was.values, &was.bindings);
        let after = at(name, values, bindings);
        if !same_value(&before["value"], &after["value"]) || before["follows"] != after["follows"] {
            changes.push(json!({ "before": before, "after": after }));
        }
    }
    changes
}

pub(crate) fn prepare_delete_preset(
    d: &impl Candeo,
    input: &DeletePresetInput,
    caller: Caller,
) -> Result<Prepared, Failure> {
    let settings = d.store()?.read_settings()?;
    let was = settings
        .preset(&input.effect, &input.name)
        .ok_or_else(|| crate::presets::not_found(&input.name))?;
    caller.effect(&was.effect);
    Ok(Prepared::Ask(Box::new(Plan {
        view: json!({ "kind": "deletePreset", "effect": was.effect, "preset": was.name }),
        drawn: None,
        caller,
        change: Change::DeletePreset { was: was.clone() },
    })))
}

// ---------------------------------------------------------------- the drawing

impl Drawn {
    /// Draws what the window shows, on a thread of its own. An effect that does
    /// not render refuses the change, unless it is made without a drawing.
    pub(crate) fn draw(&self, cancelled: impl Fn() -> bool) -> Result<Option<Value>, Refusal> {
        let drawing = workbench::draw(
            &self.source,
            self.on.map(|target| match target.part {
                Scope::Whole => target.layout,
                Scope::Region(region) => region.layout,
            }),
            Some(&self.values),
            &self.bindings,
            cancelled,
        );
        match (drawing, &self.refused) {
            (Ok(Drawing { layout, mut frames }), _) => {
                // A region's frame has the whole device's length, and an effect
                // may fill it all: its own lights alone are shown lit.
                if let Some(Target {
                    part: Scope::Region(region),
                    ..
                }) = self.on
                {
                    for frame in &mut frames {
                        for (light, colour) in frame.chunks_mut(3).enumerate() {
                            if !region.positions.iter().any(|&p| usize::from(p) == light) {
                                colour.fill(0);
                            }
                        }
                    }
                }
                Ok(Some(json!({
                    "layout": LayoutInfo::from(self.on.map_or(layout, |t| t.layout)),
                    "every": workbench::DRAWN_EVERY,
                    "frames": frames,
                })))
            }
            (Err(_), None) => Ok(None),
            (Err(diagnostics), Some((code, name))) => Err(Refusal {
                failure: Failure::new(code).with("name", name),
                diagnostics,
            }),
        }
    }
}

// ---------------------------------------------------------------- the change

/// What came of a change nobody was asked about.
pub(crate) enum Unasked {
    Done(Value),
    /// Someone turned asking on since it was prepared.
    Ask,
}

fn answer(view: impl Serialize) -> Result<Value, Failure> {
    serde_json::to_value(view).map_err(Failure::unexpected)
}

fn device_view<D: Domain>(d: &D, device: DeviceRef) -> Result<Value, Failure> {
    let mut devices = d.devices()?.devices.into_iter();
    let found = devices.find(|v| v.device == device);
    answer(found.ok_or_else(|| Failure::new("deviceNotFound"))?)
}

fn presets_of(settings: &Settings, effect: &str) -> PresetsView {
    super::views::presets_view(settings, Some(effect))
}

impl Plan {
    /// Whether the person may have said not to ask for such a change.
    pub(crate) fn lights(&self) -> bool {
        matches!(self.change, Change::Apply(_) | Change::Stop(_))
    }

    /// Whether this change has to be agreed to, as the settings say now.
    pub(crate) fn asks(&self, d: &impl Candeo) -> Result<bool, Failure> {
        Ok(!self.lights() || !d.store()?.read_settings()?.mcp.lighting_without_asking)
    }

    /// Makes the change without asking, if the person still wants it so.
    pub(crate) fn make_unasked<D: Domain>(&self, d: &D) -> Result<Unasked, Failure> {
        if self.asks(d)? {
            return Ok(Unasked::Ask);
        }
        self.caller.confirmed(Confirmed::NotAsked);
        self.make(d, false).map(Unasked::Done)
    }

    /// Makes the change someone agreed to: `always`, with the box ticked.
    pub(crate) fn make<D: Domain>(&self, d: &D, always: bool) -> Result<Value, Failure> {
        let done = match &self.change {
            Change::Apply(apply) => self.apply(d, apply)?,
            Change::Stop(target) => self.stop(d, target)?,
            Change::ReplaceEffect { key, source, lost } => replace_effect(d, key, source, lost)?,
            Change::DeleteEffect { key, lost } => self.delete_effect(d, key, lost)?,
            Change::ReplacePreset {
                was,
                key,
                source,
                values,
                bindings,
            } => {
                let store = d.store()?;
                same_source(&store, key, source)?;
                change_presets(d, &store, was, |settings| {
                    let (values, bindings) = (values.clone(), bindings.clone());
                    settings.update_preset(&was.effect, &was.name, values, bindings)
                })?
            }
            Change::DeletePreset { was } => change_presets(d, &d.store()?, was, |settings| {
                Ok(settings.delete_preset(&was.effect, &was.name))
            })?,
        };
        if always && self.lights() {
            stop_asking(d);
        }
        Ok(done)
    }

    fn apply<D: Domain>(&self, d: &D, apply: &Apply) -> Result<Value, Failure> {
        let Apply {
            target,
            key,
            source,
            start,
            kept,
        } = apply;
        let device = target.device;
        let store = d.store()?;
        target.still_there(d, &store.read_settings()?)?;
        same_source(&store, key, source)?;

        let before = Runs::of(d, device);
        if d.start(device, target.part, start.clone()).is_err() {
            // Not why: an effect's own text may hold what it read.
            tracing::warn!(device = %device, "an assistant's effect did not start");
            // A rule's effect is replaced whole: it stops before this one loads,
            // while the automations still say it interrupts the device.
            let untouched = before.rule.is_none() && Runs::of(d, device) == before;
            return Err(if untouched {
                Failure::new("mcpEffectNotStarted").with("name", &key.name)
            } else {
                partly_done()
            });
        }
        d.end_rules(device);
        let remembered = remember(&store, target, || {
            Some(Applied {
                effect: &start.effect_id,
                values: kept.clone(),
                bindings: start.bindings.clone(),
            })
        });
        let change = Happened::Effect {
            effect: start.effect_id.clone(),
        };
        d.record(device, target.region(), change, self.caller.cause());
        d.changed(Changed::Applied);
        finished(remembered, d, device)
    }

    fn stop<D: Domain>(&self, d: &D, target: &Target) -> Result<Value, Failure> {
        let device = target.device;
        let store = d.store()?;
        // Read before anything stops: unreadable, they could not say afterwards
        // that nothing is applied.
        let settings = store.read_settings()?;
        target.still_there(d, &settings)?;

        let runs = Runs::of(d, device);
        let stopped = match &runs.rule {
            Some((_, _, effect)) => Some((None, effect.clone())),
            None => runs
                .on(target.region())
                .or_else(|| target.applied(&settings))
                .map(|effect| (target.region(), effect.to_owned())),
        };
        d.end_rules(device);
        let remembered = remember(&store, target, || None);
        let dark = d.go_dark(device, target.part, runs.rule.is_some());
        if let Some((region, effect)) = stopped {
            // What stopped, which may no longer be what the dialog named.
            self.caller.effect(&effect);
            let change = Happened::Stopped { effect };
            d.record(device, region, change, self.caller.cause());
        }
        d.changed(Changed::Applied);
        finished(remembered.and(dark), d, device)
    }

    fn delete_effect(
        &self,
        d: &impl Candeo,
        key: &EffectKey,
        lost: &Lost,
    ) -> Result<Value, Failure> {
        let store = d.store()?;
        let mut settings = store.read_settings()?;
        same_loss(d, &store, &settings, key, lost, true)?;
        // The file first: when it cannot go, nothing changed.
        store.delete_effect(key)?;
        let id = key.to_string();
        let stopped = d.stop_everywhere(&id);
        let forgotten = if settings.forget_effect(&id) {
            store.write_settings(&settings)
        } else {
            Ok(())
        };
        for device in stopped {
            let change = Happened::Deleted { effect: id.clone() };
            d.record(device, None, change, self.caller.cause());
        }
        d.changed(Changed::Deleted(&id));
        forgotten.map_err(|e| after(&e))?;
        answer(DeletedView { deleted: id })
    }
}

/// A failure once something changed: the log says which, the assistant reads
/// the state again.
fn after(e: &Failure) -> Failure {
    tracing::warn!(code = e.code, "an assistant's change was not finished");
    partly_done()
}

/// The device after a change on it, whose end may have failed.
fn finished<D: Domain>(
    end: Result<(), Failure>,
    d: &D,
    device: DeviceRef,
) -> Result<Value, Failure> {
    end.and_then(|()| device_view(d, device))
        .map_err(|e| after(&e))
}

/// Keeps what is applied on a target, in one write.
fn remember<'a>(
    store: &Store,
    target: &Target,
    applied: impl FnOnce() -> Option<Applied<'a>>,
) -> Result<(), Failure> {
    let mut settings = store.read_settings()?;
    let DeviceRef { vid, pid } = target.device;
    if settings.set_applied(vid, pid, target.region(), applied()) {
        store.write_settings(&settings)?;
    }
    Ok(())
}

fn same_source(store: &Store, key: &EffectKey, source: &str) -> Result<(), Failure> {
    store
        .expect_source(key, source)
        .map_err(|_| changed_meanwhile())
}

/// Fails unless an effect's replacement or deletion loses what was shown.
fn same_loss(
    d: &impl Candeo,
    store: &Store,
    settings: &Settings,
    key: &EffectKey,
    lost: &Lost,
    deleted: bool,
) -> Result<(), Failure> {
    match Lost::read(d, store, settings, key, deleted) {
        Ok(now) if now == *lost => Ok(()),
        _ => Err(changed_meanwhile()),
    }
}

/// Writes the source over the file and caches it. It starts nothing: what runs
/// keeps the code it loaded, and an effect waiting for its file goes on waiting.
fn replace_effect(
    d: &impl Candeo,
    key: &EffectKey,
    source: &str,
    lost: &Lost,
) -> Result<Value, Failure> {
    let store = d.store()?;
    same_loss(d, &store, &store.read_settings()?, key, lost, false)?;
    let hash = store.save_effect_source(key, source, false)?;
    let compiled = store.compile_effect(key, &hash);
    d.changed(Changed::Effects);
    let compiled = compiled.map_err(|e| after(&e))?;
    answer(saved(compiled, hash))
}

/// Changes the presets while `was` is still there as it was shown.
fn change_presets(
    d: &impl Candeo,
    store: &Store,
    was: &PresetRecord,
    change: impl FnOnce(&mut Settings) -> Result<bool, Failure>,
) -> Result<Value, Failure> {
    let mut settings = store.read_settings()?;
    if settings.preset(&was.effect, &was.name) != Some(was) {
        return Err(changed_meanwhile());
    }
    if change(&mut settings)? {
        store.write_settings(&settings)?;
        d.changed(Changed::Presets);
    }
    answer(presets_of(&settings, &was.effect))
}

/// Lets assistants light without asking from now on. The change it came with
/// stands: unwritten, Candeo goes on asking.
fn stop_asking(d: &impl Candeo) {
    let kept = d.store().and_then(|store| {
        let mut settings = store.read_settings()?;
        settings.mcp.lighting_without_asking = true;
        store.write_settings(&settings)
    });
    match kept {
        Ok(()) => d.changed(Changed::Asking),
        Err(e) => tracing::warn!(code = e.code, "assistants still ask before they light"),
    }
}
