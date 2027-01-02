//! The whole configuration as one file, to find it again on another computer
//! (`docs/design/configuration-file.md`).
//!
//! What is written is made of items, a scene or a rule, each judged by the very
//! functions that read the file: one they would refuse is left out and named,
//! so that it never costs the others at the import.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use tauri::AppHandle;

use crate::audio::analysis::Tuning;
use crate::failure::Failure;
use crate::language::LanguageSetting;
use crate::layers::{self, LayerSpec, MaskRecord, SavedLayerRecord, SavedMaskRecord, MAX_LAYERS};
use crate::presets::PresetRecord;
use crate::runtime::dimming::Dimming;
use crate::runtime::Bindings;
use crate::scenes::effect_name;
use crate::scenes::files::{self, checked_layer, object, plain, Format};
use crate::storage::{
    self, DeviceRecord, DeviceState, EffectKind, Settings, Store, Theme, DEFAULT_BRIGHTNESS,
};
use crate::{CmdResult, DeviceRef};

const FORMAT: Format = Format {
    kind: "configuration",
    version: 1,
    max_bytes: 16 * 1024 * 1024,
    invalid: || Failure::new("configurationFileInvalid"),
    newer: || Failure::new("configurationFileNewer"),
    too_large: || Failure::new("configurationFileTooLarge"),
};
/// The file's name, before its extension.
const FILE_NAME: &str = "Candeo configuration";

/// The fields a mask has in the file. `saved` holds the **name** of a mask of
/// the file: an id means something in one computer alone.
const MASK: [&str; 5] = ["group", "keys", "lights", "region", "saved"];

// ---------------------------------------------------------------- the format

/// What a file holds. An empty list is not written, and is the same as none.
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Configuration {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preferences: Option<Choices>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<OwnEffect>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub devices: Vec<DeviceItem>,
    /// As `settings.json` keeps them, like `rules` without their ids.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub scenes: Vec<Value>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub presets: Vec<PresetRecord>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub saved_layers: Vec<SavedLayerRecord>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub saved_masks: Vec<MaskItem>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<Value>,
}

/// The preferences that are of a person rather than of a computer. Each is
/// written, its default included: an import must be able to bring one back.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Choices {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<LanguageSetting>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme: Option<Theme>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resume_effects: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check_for_updates: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sound_gain: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sound_sensitivity: Option<f32>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub(crate) struct OwnEffect {
    pub name: String,
    pub source: String,
}

/// A model's lighting, whichever unit it was set on.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DeviceItem {
    pub vid: u16,
    pub pid: u16,
    /// Absent: the file says nothing of who controls it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub controlled: bool,
    /// Absent: full.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub brightness: Option<u8>,
    #[serde(flatten)]
    pub whole: Lighting,
    /// There when the model is split, and only then.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub regions: Option<Vec<RegionItem>>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub(crate) struct RegionItem {
    pub region: String,
    #[serde(flatten)]
    pub lighting: Lighting,
}

/// What a whole device and a region both have.
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
pub(crate) struct Lighting {
    /// The applied effect's key.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effect: Option<String>,
    /// What the brightness follows.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub follows: Option<Dimming>,
    /// The settings kept for each effect.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub settings: Vec<EffectSettings>,
    /// Bottom to top.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub layers: Vec<LayerSpec>,
}

impl Lighting {
    const FIELDS: [&str; 4] = ["effect", "follows", "settings", "layers"];
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub(crate) struct EffectSettings {
    pub effect: String,
    #[serde(default)]
    pub values: Map<String, Value>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub bindings: Bindings,
}

/// A saved mask without its id.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub(crate) struct MaskItem {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vid: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pid: Option<u16>,
    #[serde(flatten)]
    pub mask: MaskRecord,
}

// ---------------------------------------------------------------- reading

fn typed<T: DeserializeOwned>(fields: Map<String, Value>) -> Option<T> {
    serde_json::from_value(fields.into()).ok()
}

/// An optional field of `fields`: `None` when it is there with another type.
fn field<T: DeserializeOwned>(fields: &Map<String, Value>, name: &str) -> Option<Option<T>> {
    match fields.get(name) {
        None => Some(None),
        Some(value) => T::deserialize(value).ok().map(Some),
    }
}

/// Every item of the list `fields` holds under `name`, or `None` when one is
/// refused.
fn list<T>(
    fields: &Map<String, Value>,
    name: &str,
    item: impl Fn(&Value) -> Option<T>,
) -> Option<Vec<T>> {
    match fields.get(name) {
        None => Some(Vec::new()),
        Some(value) => value.as_array()?.iter().map(item).collect(),
    }
}

/// Whether no two are the same.
fn once<K: Ord>(keys: impl IntoIterator<Item = K>) -> bool {
    let mut seen = BTreeSet::new();
    keys.into_iter().all(|key| seen.insert(key))
}

/// A name as the lists compare it: two differing by case or by the spaces
/// around would be one choice.
pub(crate) fn same(name: &str) -> String {
    name.trim().to_lowercase()
}

fn is_name(name: &str) -> bool {
    layers::trimmed_name(name).is_ok()
}

fn choices_item(value: &Value) -> Option<Choices> {
    let known = [
        "language",
        "theme",
        "resumeEffects",
        "checkForUpdates",
        "soundGain",
        "soundSensitivity",
    ];
    let fields = object(value, &known)?;
    // serde reads a unit variant from an object too.
    let is_text = |name: &str| fields.get(name).is_none_or(Value::is_string);
    if !is_text("language") || !is_text("theme") {
        return None;
    }
    let choices: Choices = typed(fields)?;
    let usual = Tuning::default();
    let sound = Tuning {
        gain: choices.sound_gain.unwrap_or(usual.gain),
        sensitivity: choices.sound_sensitivity.unwrap_or(usual.sensitivity),
    };
    (sound.clamped() == sound).then_some(choices)
}

fn effect_item(value: &Value) -> Option<OwnEffect> {
    let effect: OwnEffect = typed(object(value, &["name", "source"])?)?;
    storage::validate_name(&effect.name).ok()?;
    Some(effect)
}

fn settings_item(value: &Value) -> Option<EffectSettings> {
    let fields = object(value, &["effect", "values", "bindings"])?;
    if !plain(fields.get("values")) {
        return None;
    }
    typed(fields).filter(|s: &EffectSettings| !s.effect.is_empty())
}

fn layer_item(value: &Value) -> Option<LayerSpec> {
    let layer: LayerSpec = serde_json::from_value(checked_layer(value, &MASK)?).ok()?;
    // A name beside other fields would be two masks.
    let alone = |mask: &MaskRecord| mask.saved.is_none() || mask.check_shape().is_ok();
    layer.mask.as_ref().is_none_or(alone).then_some(layer)
}

fn lighting(fields: &Map<String, Value>) -> Option<Lighting> {
    let follows = match fields.get("follows") {
        None => None,
        Some(value) => Some(typed(object(value, &["source", "floor"])?)?),
    };
    let lighting = Lighting {
        effect: field(fields, "effect")?,
        follows,
        settings: list(fields, "settings", settings_item)?,
        layers: list(fields, "layers", layer_item)?,
    };
    let named = lighting.effect.as_ref().is_none_or(|e| !e.is_empty());
    let fits = lighting.layers.len() <= MAX_LAYERS;
    (named && fits && once(lighting.settings.iter().map(|s| &s.effect))).then_some(lighting)
}

fn region_item(value: &Value) -> Option<RegionItem> {
    let known = [&["region"][..], &Lighting::FIELDS].concat();
    let fields = object(value, &known)?;
    Some(RegionItem {
        region: field(&fields, "region")??,
        lighting: lighting(&fields)?,
    })
}

fn device_item(value: &Value) -> Option<DeviceItem> {
    let own = ["vid", "pid", "controlled", "brightness", "regions"];
    let fields = object(value, &[&own[..], &Lighting::FIELDS].concat())?;
    let regions = match fields.contains_key("regions") {
        true => Some(list(&fields, "regions", region_item)?),
        false => None,
    };
    if !once(regions.iter().flatten().map(|r| &r.region)) {
        return None;
    }
    Some(DeviceItem {
        vid: field(&fields, "vid")??,
        pid: field(&fields, "pid")??,
        controlled: field(&fields, "controlled")?.unwrap_or(false),
        brightness: field(&fields, "brightness")?,
        whole: lighting(&fields)?,
        regions,
    })
}

fn preset_item(value: &Value) -> Option<PresetRecord> {
    let fields = object(value, &["effect", "name", "values", "bindings"])?;
    if !plain(fields.get("values")) {
        return None;
    }
    typed(fields).filter(|p: &PresetRecord| !p.effect.is_empty() && is_name(&p.name))
}

fn saved_layer_item(value: &Value) -> Option<SavedLayerRecord> {
    let mut spec = value.as_object()?.clone();
    let name = spec.remove("name")?.as_str()?.to_owned();
    let spec = layer_item(&spec.into())?;
    is_name(&name).then_some(SavedLayerRecord { name, spec })
}

fn mask_item(value: &Value) -> Option<MaskItem> {
    // No `saved`: a mask is of its own keys.
    let known = ["name", "vid", "pid", "group", "keys", "lights", "region"];
    let item: MaskItem = typed(object(value, &known)?)?;
    let lights = item.mask.check_shape().is_ok() && !item.mask.is_whole();
    let tied = item.vid.is_some() == item.pid.is_some();
    (is_name(&item.name) && lights && tied).then_some(item)
}

/// A rule the engine runs, without its id, which the import gives.
fn rule_item(value: &Value) -> Option<Value> {
    let known = [
        "name", "enabled", "devices", "when", "show", "layer", "for", "game",
    ];
    let mut rule = object(value, &known)?;
    for device in rule.get_mut("devices")?.as_array_mut()? {
        *device = object(device, &["vid", "pid"])?.into();
    }
    let when = rule.get_mut("when")?;
    let of_kind: &[&str] = match when.get("kind")?.as_str()? {
        "cron" => &["kind", "expr"],
        "idle" => &["kind", "minutes"],
        "signal" => &["kind", "name", "equals", "hold"],
        "app" => &["kind", "name"],
        _ => return None,
    };
    *when = object(when, of_kind)?.into();
    if let Some(lasts) = rule.get_mut("for") {
        *lasts = object(lasts, &["seconds", "untilPressed"])?.into();
    }
    if let Some(show) = rule.get_mut("show") {
        *show = object(show, &["effect", "params", "bindings"])?.into();
    }
    // A layer refuses by itself what it does not know.
    let drawn = [rule.get("show"), rule.get("layer")];
    if !drawn.iter().flatten().all(|d| plain(d.get("params"))) {
        return None;
    }
    let mut named = rule.clone();
    named.insert("id".into(), "file".into());
    let run = crate::automations::resolver::parse(&[named.into()]);
    run.iter().all(Result::is_ok).then(|| rule.into())
}

/// Which game a rule is the *while playing* of.
pub(crate) fn game_of(rule: &Value) -> Option<&str> {
    rule.get("game")?.as_str()
}

/// What a preset is found by.
fn preset_key(preset: &PresetRecord) -> (String, String) {
    (preset.effect.clone(), same(&preset.name))
}

/// A scene's name, once [`files::held`] took it.
fn scene_name(scene: &Value) -> &str {
    scene
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or_default()
}

/// The configuration a file holds, or why it is refused: one part this version
/// does not know refuses the whole, as for a shared scene.
pub(crate) fn read(text: &str) -> CmdResult<Configuration> {
    let file = FORMAT.open(text)?;
    content(&file).ok_or_else(FORMAT.invalid)
}

fn content(file: &Value) -> Option<Configuration> {
    let known = [
        "candeo",
        "version",
        "preferences",
        "effects",
        "devices",
        "scenes",
        "presets",
        "savedLayers",
        "savedMasks",
        "rules",
    ];
    let fields = object(file, &known)?;
    let preferences = match fields.get("preferences") {
        None => None,
        Some(value) => Some(choices_item(value)?),
    };
    let held = Configuration {
        preferences,
        effects: list(&fields, "effects", effect_item)?,
        devices: list(&fields, "devices", device_item)?,
        scenes: list(&fields, "scenes", |v| Some(files::held(v)?.1))?,
        presets: list(&fields, "presets", preset_item)?,
        saved_layers: list(&fields, "savedLayers", saved_layer_item)?,
        saved_masks: list(&fields, "savedMasks", mask_item)?,
        rules: list(&fields, "rules", rule_item)?,
    };
    (held.holds_each_once() && held.holds_its_masks()).then_some(held)
}

impl Configuration {
    /// An effect is a file: unlike another name, no space around it is left aside.
    fn holds_each_once(&self) -> bool {
        once(self.effects.iter().map(|e| e.name.to_lowercase()))
            && once(self.devices.iter().map(|d| (d.vid, d.pid)))
            && once(self.scenes.iter().map(|s| same(scene_name(s))))
            && once(self.presets.iter().map(preset_key))
            && once(self.saved_layers.iter().map(|l| same(&l.name)))
            && once(self.saved_masks.iter().map(|m| same(&m.name)))
            && once(self.rules.iter().filter_map(game_of))
    }

    /// Whether every saved mask a layer names is in the file.
    fn holds_its_masks(&self) -> bool {
        let here: BTreeSet<String> = self.saved_masks.iter().map(|m| same(&m.name)).collect();
        let on_devices = self.devices.iter().flat_map(|device| {
            let regions = device.regions.iter().flatten().map(|r| &r.lighting);
            std::iter::once(&device.whole)
                .chain(regions)
                .flat_map(|l| &l.layers)
        });
        on_devices
            .chain(self.saved_layers.iter().map(|l| &l.spec))
            .filter_map(|layer| layer.mask.as_ref()?.saved.as_ref())
            .all(|name| here.contains(&same(name)))
    }
}

// ---------------------------------------------------------------- writing

/// What an item left out is, for the sentence that names it.
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Effect,
    /// A built-in effect whose file was changed: the file goes, the effect is
    /// the importing computer's.
    Builtin,
    Scene,
    Preset,
    SavedLayer,
    SavedMask,
    Rule,
    Layer,
    /// An effect's settings on a device.
    Settings,
    /// Something a newer version keeps for a device.
    Device,
    /// A choice only a newer version has.
    Language,
    Theme,
}

/// An item the file goes without: this version cannot read the whole of it.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct LeftOut {
    pub kind: Kind,
    /// Empty for one that has no name.
    pub name: String,
    /// The device it is on, for what belongs to one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
}

/// A file being made, and what it goes without.
#[derive(Default)]
struct Gathered {
    held: Configuration,
    left_out: Vec<LeftOut>,
    /// The name in the file of each saved mask, by its id here; `None` for one
    /// left out.
    masks: BTreeMap<String, Option<String>>,
}

fn json(record: &impl Serialize) -> CmdResult<Value> {
    serde_json::to_value(record)
        .map_err(|e| Failure::unexpected(format!("configuration not serialisable: {e}")))
}

fn text_of(value: &Value, name: &str) -> String {
    let text = value.get(name).and_then(Value::as_str);
    text.unwrap_or_default().trim().to_owned()
}

impl Gathered {
    fn leave(&mut self, kind: Kind, name: &str, device: Option<&str>) {
        self.left_out.push(LeftOut {
            kind,
            name: name.to_owned(),
            device: device.map(str::to_owned),
        });
    }

    fn preferences(&mut self, settings: &Settings) {
        let own = &settings.preferences;
        let sound = settings.sound.clamped();
        let (language, theme) = (own.is_newer("language"), own.is_newer("theme"));
        for (_, kind) in [(language, Kind::Language), (theme, Kind::Theme)]
            .into_iter()
            .filter(|(newer, _)| *newer)
        {
            self.leave(kind, "", None);
        }
        self.held.preferences = Some(Choices {
            language: (!language).then_some(own.language),
            theme: (!theme).then_some(own.theme),
            resume_effects: Some(own.resume_effects),
            check_for_updates: Some(own.check_for_updates),
            sound_gain: Some(sound.gain),
            sound_sensitivity: Some(sound.sensitivity),
        });
    }

    fn effects(&mut self, store: &Store) -> CmdResult<()> {
        for (name, bytes) in store.own_sources()? {
            match String::from_utf8(bytes) {
                Ok(source) => self.held.effects.push(OwnEffect { name, source }),
                Err(_) => self.leave(Kind::Effect, &name, None),
            }
        }
        let changed = store.list_effects()?.into_iter().filter(|e| e.modified);
        for effect in changed.filter(|e| e.kind == EffectKind::Builtin) {
            self.leave(Kind::Builtin, effect_name(&effect.id), None);
        }
        Ok(())
    }

    fn saved_masks(&mut self, records: &[SavedMaskRecord]) -> CmdResult<()> {
        let mut names = BTreeSet::new();
        for record in records {
            let mut value = json(record)?;
            value.as_object_mut().map(|fields| fields.remove("id"));
            let item = mask_item(&value).filter(|m| names.insert(same(&m.name)));
            // Of two of one id, layers draw through the first.
            self.masks
                .entry(record.id.clone())
                .or_insert_with(|| item.as_ref().map(|m| m.name.clone()));
            match item {
                Some(item) => self.held.saved_masks.push(item),
                None => self.leave(Kind::SavedMask, &record.name, None),
            }
        }
        Ok(())
    }

    /// A layer as the file holds it, its saved mask by name.
    fn layer(&self, spec: &LayerSpec) -> CmdResult<Option<LayerSpec>> {
        let mut spec = spec.clone();
        if let Some(saved) = spec.mask.as_mut().and_then(|m| m.saved.as_mut()) {
            let Some(Some(name)) = self.masks.get(saved.as_str()) else {
                return Ok(None);
            };
            saved.clone_from(name);
        }
        Ok(layer_item(&json(&spec)?))
    }

    fn saved_layers(&mut self, records: &[SavedLayerRecord]) -> CmdResult<()> {
        let mut names = BTreeSet::new();
        for record in records {
            let item = self
                .layer(&record.spec)?
                .filter(|_| is_name(&record.name) && names.insert(same(&record.name)));
            match item {
                Some(spec) => self.held.saved_layers.push(SavedLayerRecord {
                    name: record.name.clone(),
                    spec,
                }),
                None => self.leave(Kind::SavedLayer, &record.name, None),
            }
        }
        Ok(())
    }

    fn presets(&mut self, records: &[PresetRecord]) -> CmdResult<()> {
        let mut keys = BTreeSet::new();
        for record in records {
            match preset_item(&json(record)?).filter(|p| keys.insert(preset_key(p))) {
                Some(item) => self.held.presets.push(item),
                None => self.leave(Kind::Preset, &record.name, None),
            }
        }
        Ok(())
    }

    fn scenes(&mut self, records: &[Value]) {
        let mut names = BTreeSet::new();
        for record in records {
            match files::held(record).filter(|(name, _)| names.insert(same(name))) {
                Some((_, scene)) => self.held.scenes.push(scene),
                None => self.leave(Kind::Scene, &text_of(record, "name"), None),
            }
        }
    }

    fn rules(&mut self, records: &[Value]) {
        let mut games = BTreeSet::new();
        for record in records {
            let mut fields = record.clone();
            fields.as_object_mut().map(|fields| fields.remove("id"));
            let item = rule_item(&fields)
                .filter(|rule| game_of(rule).is_none_or(|game| games.insert(game.to_owned())));
            match item {
                Some(rule) => self.held.rules.push(rule),
                None => self.leave(Kind::Rule, &text_of(record, "name"), None),
            }
        }
    }

    /// Every model the settings hold something of, in the order they first
    /// name it.
    fn devices(&mut self, settings: &Settings) -> CmdResult<()> {
        let models = (settings.devices.iter().map(|d| (d.vid, d.pid)))
            .chain(settings.active_effects.iter().map(|a| (a.vid, a.pid)))
            .chain(settings.effect_params.iter().map(|p| (p.vid, p.pid)))
            .chain(settings.split_devices.iter().map(|s| (s.vid, s.pid)))
            .chain(settings.layers.iter().map(|s| (s.vid, s.pid)));
        let mut seen = BTreeSet::new();
        for model in models {
            if seen.insert(model) {
                self.device(settings, model)?;
            }
        }
        Ok(())
    }

    fn device(&mut self, settings: &Settings, model: (u16, u16)) -> CmdResult<()> {
        let (vid, pid) = model;
        let device = DeviceRef { vid, pid };
        let name =
            crate::find_layout(device).map_or_else(|_| device.to_string(), |l| l.name.into());
        let records = || settings.devices.iter().filter(|d| (d.vid, d.pid) == model);
        // Two units of one model have one entry: the first controlled, else the
        // first.
        let record = records()
            .find(|d| d.state == DeviceState::Adopted)
            .or_else(|| records().next());
        if records().any(DeviceRecord::holds_newer) {
            self.leave(Kind::Device, "", Some(&name));
        }

        let split = settings.split(vid, pid);
        let mut item = DeviceItem {
            vid,
            pid,
            controlled: record.is_some_and(|d| d.state == DeviceState::Adopted),
            brightness: record
                .and_then(|d| d.brightness)
                .filter(|b| *b != DEFAULT_BRIGHTNESS),
            whole: Lighting {
                effect: settings
                    .active_effects
                    .iter()
                    .find(|a| (a.vid, a.pid) == model)
                    .map(|a| a.effect.clone()),
                follows: record.and_then(|d| d.dimming.clone()),
                ..Lighting::default()
            },
            regions: split.map(|_| Vec::new()),
        };
        let kept = settings
            .effect_params
            .iter()
            .filter(|p| (p.vid, p.pid) == model)
            .map(|p| (&p.effect, &p.values, &p.bindings));
        item.whole.settings = self.settings(kept, &name)?;
        item.whole.layers = self.layers(settings, model, None, &name)?;

        if let Some(split) = split {
            let named = (split.regions.iter().map(|r| &r.region))
                .chain(split.effect_params.iter().map(|p| &p.region))
                .chain(
                    (settings.layers.iter())
                        .filter(|s| (s.vid, s.pid) == model)
                        .filter_map(|s| s.region.as_ref()),
                );
            let mut seen = BTreeSet::new();
            let mut regions = Vec::new();
            for region in named.filter(|r| seen.insert(r.as_str())) {
                let own = split.regions.iter().find(|r| &r.region == region);
                let kept = (split.effect_params.iter())
                    .filter(|p| &p.region == region)
                    .map(|p| (&p.effect, &p.values, &p.bindings));
                regions.push(RegionItem {
                    region: region.clone(),
                    lighting: Lighting {
                        effect: own.and_then(|r| r.effect.clone()),
                        follows: own.and_then(|r| r.dimming.clone()),
                        settings: self.settings(kept, &name)?,
                        layers: self.layers(settings, model, Some(region), &name)?,
                    },
                });
            }
            item.regions = Some(regions);
        }

        // Said to be listed and nothing else: what no entry says too.
        let says_nothing = !item.controlled
            && item.brightness.is_none()
            && item.regions.is_none()
            && item.whole == Lighting::default();
        if !says_nothing {
            self.held.devices.push(item);
        }
        Ok(())
    }

    fn settings<'a>(
        &mut self,
        kept: impl Iterator<Item = (&'a String, &'a Map<String, Value>, &'a Bindings)>,
        device: &str,
    ) -> CmdResult<Vec<EffectSettings>> {
        let mut effects = BTreeSet::new();
        let mut items = Vec::new();
        for (effect, values, bindings) in kept {
            let value = json(&EffectSettings {
                effect: effect.clone(),
                values: values.clone(),
                bindings: bindings.clone(),
            })?;
            match settings_item(&value).filter(|s| effects.insert(s.effect.clone())) {
                Some(item) => items.push(item),
                None => self.leave(Kind::Settings, effect_name(effect), Some(device)),
            }
        }
        Ok(items)
    }

    fn layers(
        &mut self,
        settings: &Settings,
        model: (u16, u16),
        region: Option<&String>,
        device: &str,
    ) -> CmdResult<Vec<LayerSpec>> {
        let stack = settings
            .layers
            .iter()
            .find(|s| (s.vid, s.pid) == model && s.region.as_ref() == region);
        let mut items = Vec::new();
        for layer in stack.iter().flat_map(|s| &s.stack) {
            let whole = stack.is_some_and(|s| s.unknown.is_empty()) && items.len() < MAX_LAYERS;
            match self.layer(&layer.spec)?.filter(|_| whole) {
                Some(item) => items.push(item),
                None => self.leave(Kind::Layer, effect_name(&layer.spec.effect), Some(device)),
            }
        }
        Ok(items)
    }
}

/// What a file says of itself, before what it holds.
#[derive(Serialize)]
struct Written<'a> {
    candeo: &'static str,
    version: u64,
    #[serde(flatten)]
    held: &'a Configuration,
}

/// The file's text, and what it goes without.
pub(crate) fn exported(store: &Store) -> CmdResult<(String, Vec<LeftOut>)> {
    let settings = store.read_settings()?;
    let mut gathered = Gathered::default();
    gathered.preferences(&settings);
    gathered.effects(store)?;
    gathered.saved_masks(&settings.saved_masks)?;
    gathered.devices(&settings)?;
    gathered.scenes(&settings.scenes);
    gathered.presets(&settings.presets)?;
    gathered.saved_layers(&settings.saved_layers)?;
    gathered.rules(&settings.rules);
    let text = FORMAT.text(&Written {
        candeo: FORMAT.kind,
        version: FORMAT.version,
        held: &gathered.held,
    })?;
    // Found unreadable now, it costs a sentence; after a reinstallation, all.
    read(&text)
        .map_err(|_| Failure::unexpected("the configuration written cannot be read back"))?;
    Ok((text, gathered.left_out))
}

// ---------------------------------------------------------------- commands

/// The file written, and what it goes without.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ExportedConfiguration {
    pub file: String,
    pub left_out: Vec<LeftOut>,
}

fn export(store: &Store, folder: &Path) -> CmdResult<ExportedConfiguration> {
    let (text, left_out) = exported(store)?;
    let file = files::give(folder, FILE_NAME, &text)?;
    Ok(ExportedConfiguration { file, left_out })
}

/// Writes the configuration in a new file of the Downloads folder.
///
/// On the main thread, as what renames or deletes an effect is: neither comes
/// between the reading of the settings and that of the effects.
#[tauri::command]
pub fn export_configuration(app: AppHandle) -> CmdResult<ExportedConfiguration> {
    export(&storage::store(&app)?, &files::downloads(&app)?)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    struct Bench {
        folder: tempfile::TempDir,
        store: Store,
    }

    impl Bench {
        fn new(settings: &Value) -> Self {
            let folder = tempfile::tempdir().unwrap();
            let at = |part: &str| folder.path().join(part);
            for part in ["config", "effects", "data/effects", "downloads"] {
                std::fs::create_dir_all(at(part)).unwrap();
            }
            std::fs::write(at("config/settings.json"), settings.to_string()).unwrap();
            let store = Store::new(&at("data"), &at("effects"), &at("config"), &at("cache"));
            Self { folder, store }
        }

        fn write(&self, file: &str, bytes: impl AsRef<[u8]>) {
            std::fs::write(self.folder.path().join(file), bytes).unwrap();
        }

        fn export(&self) -> CmdResult<ExportedConfiguration> {
            export(&self.store, &self.folder.path().join("downloads"))
        }

        /// The files written, by name.
        fn downloads(&self) -> Vec<String> {
            let folder = std::fs::read_dir(self.folder.path().join("downloads")).unwrap();
            let mut names: Vec<String> = folder
                .map(|f| f.unwrap().file_name().into_string().unwrap())
                .collect();
            names.sort();
            names
        }

        fn text(&self, name: &str) -> String {
            std::fs::read_to_string(self.folder.path().join("downloads").join(name)).unwrap()
        }
    }

    /// What is written, and what it goes without as `kind`, `name`, `device`.
    fn written(settings: &Value) -> (Value, Vec<(Kind, String, Option<String>)>) {
        let (text, left) = exported(&Bench::new(settings).store).unwrap();
        // What E3 promises, whatever was left out.
        read(&text).unwrap();
        let left = left.into_iter().map(|l| (l.kind, l.name, l.device));
        (serde_json::from_str(&text).unwrap(), left.collect())
    }

    /// A rule as `settings.json` keeps it.
    fn rule(name: &str, when: &Value) -> Value {
        json!({
            "id": format!("id of {name}"), "name": name, "enabled": true,
            "devices": [{ "vid": 5426, "pid": 658 }], "when": when,
            "show": { "effect": "shipped:Clock", "params": { "size": 2 } },
            "for": { "seconds": 4 },
        })
    }

    /// A configuration that holds something everywhere.
    fn whole() -> Value {
        json!({
            "version": 3,
            "preferences": {
                "language": "fr", "resumeEffects": false, "logLevel": "debug",
                "logFilesKept": 3, "automationsPaused": true,
            },
            "sound": { "gain": 1.2, "sensitivity": 0.25 },
            "signals": {
                "enabled": true, "port": 47999, "token": "made-up-signals-token",
                "interfaces": ["Made-up network"], "gameToken": "made-up-game-token",
                "valveGames": true,
            },
            "mcp": { "enabled": true, "lightingWithoutAsking": true },
            "definitions": [{ "vid": 5426, "pid": 658, "file": "mine.json" }],
            "devices": [
                { "vid": 5426, "pid": 658, "fingerprint": "made-up-first", "state": "ignored", "brightness": 9 },
                { "vid": 5426, "pid": 658, "fingerprint": "made-up-second", "state": "adopted",
                  "brightness": 200, "dimming": { "source": "sound:volume", "floor": 30 } },
                { "vid": 1, "pid": 2, "state": "detected", "brightness": 255 },
            ],
            "activeEffects": [{ "vid": 5426, "pid": 658, "effect": "user:Lighthouse" }],
            "effectParams": [
                { "vid": 5426, "pid": 658, "effect": "user:Lighthouse", "values": { "speed": 2 },
                  "bindings": { "colour": "signal:status" } },
                { "vid": 5426, "pid": 658, "effect": "shipped:Aurora", "values": { "on": true } },
            ],
            "splitDevices": [{
                "vid": 7, "pid": 8,
                "regions": [{ "region": "logo", "effect": "shipped:Plain",
                    "dimming": { "source": "system:cpuTemp", "floor": 0 } }],
                "effectParams": [
                    { "region": "logo", "effect": "shipped:Plain", "values": { "a": 1 } },
                    { "region": "keys", "effect": "shipped:Plain", "values": { "a": 2 } },
                ],
            }],
            "layers": [
                { "vid": 5426, "pid": 658, "stack": [
                    { "id": "l1", "effect": "shipped:Fill", "mask": { "saved": "m1" }, "opacity": 40 },
                    { "id": "l2", "effect": "user:Lighthouse" },
                ] },
                { "vid": 7, "pid": 8, "region": "logo", "stack": [{ "id": "l1", "effect": "shipped:Gauge" }] },
            ],
            "savedLayers": [{ "name": "Red keys", "effect": "shipped:Fill", "mask": { "saved": "m1" } }],
            "savedMasks": [
                { "id": "m1", "name": "WASD", "keys": ["11", "1e"] },
                { "id": "m2", "name": "Logo", "vid": 7, "pid": 8, "lights": [3] },
            ],
            "presets": [{ "effect": "shipped:Aurora", "name": "Slow", "values": { "speed": 1 } }],
            "scenes": [{ "name": "Calm", "vid": 5426, "pid": 658, "effect": "shipped:Aurora",
                "values": {}, "layers": [{ "effect": "shipped:Fill" }] }],
            "shippedEffects": {},
            "rules": [
                rule("Hourly", &json!({ "kind": "cron", "expr": "0 * * * *" })),
                rule("Away", &json!({ "kind": "idle", "minutes": 5 })),
            ],
        })
    }

    #[test]
    fn the_file_holds_the_whole_configuration_and_nothing_of_this_computer() {
        let bench = Bench::new(&whole());
        bench.write("effects/Lighthouse.ts", "// é\r\nexport {}\n");

        let given = bench.export().unwrap();

        assert_eq!(given.file, "Candeo configuration.candeo.json");
        assert_eq!(given.left_out, []);
        let text = bench.text(&given.file);
        for own in [
            "made-up",
            "Made-up",
            "47999",
            "mcp",
            "signals",
            "mine.json",
            "debug",
            "logFilesKept",
            "automationsPaused",
            "\"id\"",
            "shippedEffects",
            "fingerprint",
        ] {
            assert!(!text.contains(own), "{own} is in the file");
        }
        let held: Value = serde_json::from_str(&text).unwrap();
        let without_id = |name: &str, when: Value| {
            let mut rule = rule(name, &when);
            rule.as_object_mut().unwrap().remove("id");
            rule
        };
        assert_eq!(
            held,
            json!({
                "candeo": "configuration",
                "version": 1,
                "preferences": {
                    "language": "fr", "theme": "system", "resumeEffects": false,
                    "checkForUpdates": true, "soundGain": 1.2, "soundSensitivity": 0.25,
                },
                "effects": [{ "name": "Lighthouse", "source": "// é\r\nexport {}\n" }],
                "devices": [
                    {
                        "vid": 5426, "pid": 658, "controlled": true, "brightness": 200,
                        "effect": "user:Lighthouse",
                        "follows": { "source": "sound:volume", "floor": 30 },
                        "settings": [
                            { "effect": "user:Lighthouse", "values": { "speed": 2 },
                              "bindings": { "colour": "signal:status" } },
                            { "effect": "shipped:Aurora", "values": { "on": true } },
                        ],
                        "layers": [
                            { "effect": "shipped:Fill", "mask": { "saved": "WASD" }, "opacity": 40 },
                            { "effect": "user:Lighthouse" },
                        ],
                    },
                    {
                        "vid": 7, "pid": 8,
                        "regions": [
                            {
                                "region": "logo", "effect": "shipped:Plain",
                                "follows": { "source": "system:cpuTemp", "floor": 0 },
                                "settings": [{ "effect": "shipped:Plain", "values": { "a": 1 } }],
                                "layers": [{ "effect": "shipped:Gauge" }],
                            },
                            {
                                "region": "keys",
                                "settings": [{ "effect": "shipped:Plain", "values": { "a": 2 } }],
                            },
                        ],
                    },
                ],
                "scenes": [{ "name": "Calm", "vid": 5426, "pid": 658, "effect": "shipped:Aurora",
                    "values": {}, "layers": [{ "effect": "shipped:Fill" }] }],
                "presets": [{ "effect": "shipped:Aurora", "name": "Slow", "values": { "speed": 1 } }],
                "savedLayers": [{ "name": "Red keys", "effect": "shipped:Fill", "mask": { "saved": "WASD" } }],
                "savedMasks": [
                    { "name": "WASD", "keys": ["11", "1e"] },
                    { "name": "Logo", "vid": 7, "pid": 8, "lights": [3] },
                ],
                "rules": [
                    without_id("Hourly", json!({ "kind": "cron", "expr": "0 * * * *" })),
                    without_id("Away", json!({ "kind": "idle", "minutes": 5 })),
                ],
            })
        );
    }

    #[test]
    fn a_second_export_replaces_no_file() {
        let bench = Bench::new(&json!({}));
        bench.write("downloads/Candeo configuration.candeo.json", "theirs");
        assert_eq!(
            bench.export().unwrap().file,
            "Candeo configuration (2).candeo.json"
        );
        assert_eq!(bench.text("Candeo configuration.candeo.json"), "theirs");
    }

    /// Each next to another that is written: one unreadable item costs itself.
    #[test]
    fn what_the_reader_would_refuse_is_left_out_and_named() {
        let item = |kind, name: &str| vec![(kind, name.to_owned(), None)];
        let cron = json!({ "kind": "cron", "expr": "0 * * * *" });
        let good = rule("Good", &cron);
        let with = |mut value: Value, field: &str, set: Value| {
            value[field] = set;
            value
        };
        let game = |name| with(rule(name, &cron), "game", "cs2".into());
        for bad in [
            rule("Bad", &json!({ "kind": "sunset" })),
            rule(
                "Bad",
                &json!({ "kind": "cron", "expr": "0 * * * *", "until": 3 }),
            ),
            rule("Bad", &json!({ "kind": "cron", "expr": "every hour" })),
            with(rule("Bad", &cron), "weather", "rain".into()),
            with(
                rule("Bad", &cron),
                "for",
                json!({ "seconds": 4, "minutes": 1 }),
            ),
            with(
                rule("Bad", &cron),
                "show",
                json!({ "effect": "shipped:Clock", "params": { "size": [1] } }),
            ),
        ] {
            let (file, left) = written(&json!({ "rules": [bad, good] }));
            assert_eq!(left, item(Kind::Rule, "Bad"), "{bad}");
            assert_eq!(file["rules"][0]["name"], "Good");
            assert_eq!(file["rules"].as_array().unwrap().len(), 1);
        }
        let (file, left) = written(&json!({ "rules": [game("One"), game("Two"), good] }));
        assert_eq!(left, item(Kind::Rule, "Two"));
        assert_eq!(file["rules"][0]["name"], "One");
        assert_eq!(file["rules"][1]["name"], "Good");

        let scene =
            |name: &str| json!({ "name": name, "vid": 1, "pid": 2, "effect": "shipped:Aurora" });
        let preset = |name: &str| json!({ "name": name, "effect": "shipped:Aurora", "values": {} });
        let layer = |name: &str| json!({ "name": name, "effect": "shipped:Fill" });
        let mask = |name: &str| json!({ "name": name, "id": name, "keys": ["11"] });
        for (list, kind, make) in [
            ("scenes", Kind::Scene, &scene as &dyn Fn(&str) -> Value),
            ("presets", Kind::Preset, &preset),
            ("savedLayers", Kind::SavedLayer, &layer),
            ("savedMasks", Kind::SavedMask, &mask),
        ] {
            let later = with(make("Bad"), "weather", "rain".into());
            let (file, left) = written(&json!({ list: [later, make("Good")] }));
            assert_eq!(left, item(kind, "Bad"));
            assert_eq!(file[list][0]["name"], "Good");

            // Two of one name, as a file edited by hand can hold.
            let (file, left) = written(&json!({ list: [make("Good"), make("GOOD ")] }));
            assert_eq!(left.len(), 1, "{list}");
            assert_eq!(left[0].0, kind);
            assert_eq!(file[list].as_array().unwrap().len(), 1);
        }
    }

    #[test]
    fn what_looks_like_another_item_and_is_not_is_kept() {
        let preset = |effect: &str| json!({ "name": "Slow", "effect": effect, "values": {} });
        let when = [
            json!({ "kind": "signal", "name": "build", "equals": "red", "hold": false }),
            json!({ "kind": "app", "name": "Code.exe" }),
        ];
        let (file, left) = written(&json!({
            "presets": [preset("shipped:Aurora"), preset("shipped:Wave")],
            "rules": [rule("Same", &when[0]), rule("Same", &when[0]), rule("Same", &when[1])],
        }));
        assert_eq!(left, []);
        assert_eq!(file["presets"].as_array().unwrap().len(), 2);
        assert_eq!(file["rules"].as_array().unwrap().len(), 3);
        assert_eq!(file["rules"][1]["when"], when[0]);
        assert_eq!(file["rules"][2]["when"], when[1]);

        let bench = Bench::new(&json!({}));
        bench.write("effects/Tide.ts", "1");
        bench.write("effects/Tide\u{a0}.ts", "2");
        let (text, _) = exported(&bench.store).unwrap();
        assert_eq!(read(&text).unwrap().effects.len(), 2);
    }

    #[test]
    fn a_model_nobody_controls_has_what_its_first_unit_has() {
        let unit = |brightness: u8| json!({ "vid": 1, "pid": 2, "state": "ignored", "brightness": brightness });
        let layer = |n: usize| json!({ "id": format!("l{n}"), "effect": format!("shipped:{n}") });
        let (file, left) = written(&json!({
            "devices": [unit(10), unit(20)],
            "layers": [{ "vid": 1, "pid": 2, "stack": (1..=8).map(layer).collect::<Vec<_>>() }],
        }));
        assert_eq!(file["devices"][0]["brightness"], 10);
        assert_eq!(file["devices"][0].get("controlled"), None);
        // A target has seven at most.
        assert_eq!(file["devices"][0]["layers"].as_array().unwrap().len(), 7);
        assert_eq!(left.len(), 1);
        assert_eq!((left[0].0, left[0].1.as_str()), (Kind::Layer, "8"));
    }

    #[test]
    fn on_a_device_only_what_cannot_be_read_is_left_out() {
        let (file, left) = written(&json!({
            "devices": [{ "vid": 1, "pid": 2, "state": "adopted", "orbit": 3 }],
            "effectParams": [
                { "vid": 1, "pid": 2, "effect": "shipped:Wave", "values": { "a": [1] } },
                { "vid": 1, "pid": 2, "effect": "shipped:Aurora", "values": { "a": 1 } },
            ],
            "layers": [{ "vid": 1, "pid": 2, "stack": [
                { "id": "l1", "effect": "shipped:Fill", "mask": { "saved": "gone" } },
                { "id": "l2", "effect": "shipped:Gauge", "mask": { "saved": "m1" } },
                { "id": "l3", "effect": "shipped:Spiral", "weather": "rain" },
                { "id": "l4", "effect": "shipped:Beat", "mask": { "saved": "odd" } },
                { "id": "l5", "effect": "shipped:Plain" },
            ] }],
            "savedMasks": [
                { "id": "m1", "name": "WASD", "keys": ["11"] },
                { "id": "odd", "name": "Odd", "shape": "star" },
            ],
        }));
        let on = |kind, name: &str| (kind, name.to_owned(), Some("0x0001:0x0002".to_owned()));
        assert_eq!(
            left,
            [
                (Kind::SavedMask, "Odd".to_owned(), None),
                on(Kind::Device, ""),
                on(Kind::Settings, "Wave"),
                on(Kind::Layer, "Fill"),
                on(Kind::Layer, "Spiral"),
                on(Kind::Layer, "Beat"),
            ]
        );
        assert_eq!(
            file["devices"],
            json!([{
                "vid": 1, "pid": 2, "controlled": true,
                "settings": [{ "effect": "shipped:Aurora", "values": { "a": 1 } }],
                "layers": [
                    { "effect": "shipped:Gauge", "mask": { "saved": "WASD" } },
                    { "effect": "shipped:Plain" },
                ],
            }])
        );
    }

    #[test]
    fn a_choice_of_a_newer_version_is_left_out_rather_than_given_as_the_default() {
        let (file, left) = written(&json!({
            "preferences": { "language": "eo", "theme": "sepia" },
            "devices": [{ "vid": 1, "pid": 2, "state": "shared", "brightness": 50 }],
        }));
        assert_eq!(
            left,
            [
                (Kind::Language, String::new(), None),
                (Kind::Theme, String::new(), None),
                (Kind::Device, String::new(), Some("0x0001:0x0002".into())),
            ]
        );
        assert_eq!(
            file["preferences"],
            json!({
                "resumeEffects": true, "checkForUpdates": true,
                "soundGain": 1.0, "soundSensitivity": 0.5,
            })
        );
        assert_eq!(
            file["devices"],
            json!([{ "vid": 1, "pid": 2, "brightness": 50 }])
        );
    }

    #[test]
    fn a_split_device_whose_regions_run_nothing_stays_split() {
        let (file, _) = written(&json!({ "splitDevices": [{ "vid": 7, "pid": 8 }] }));
        assert_eq!(
            file["devices"],
            json!([{ "vid": 7, "pid": 8, "regions": [] }])
        );
    }

    #[test]
    fn an_effect_that_is_not_text_and_a_changed_built_in_are_named() {
        let same = "export const same = 1";
        let recorded = |source: &str| storage::sha256_hex(source.as_bytes());
        let bench = Bench::new(&json!({
            "shippedEffects": { "Aurora": recorded(same), "Wave": recorded(same) },
        }));
        bench.write("data/effects/Aurora.ts", same);
        bench.write("data/effects/Wave.ts", "export const changed = 2");
        bench.write("effects/Latin.ts", b"// \xe9");
        bench.write("effects/Tide.ts", "export {}");

        let (text, left) = exported(&bench.store).unwrap();

        let left: Vec<_> = left.iter().map(|l| (l.kind, l.name.as_str())).collect();
        assert_eq!(left, [(Kind::Effect, "Latin"), (Kind::Builtin, "Wave")]);
        assert_eq!(
            read(&text).unwrap().effects,
            [OwnEffect {
                name: "Tide".into(),
                source: "export {}".into()
            }]
        );
    }

    #[test]
    fn nothing_is_written_when_a_part_cannot_be_read() {
        let bench = Bench::new(&json!({}));
        bench.write("config/settings.json", "{ not json");
        assert_eq!(bench.export().unwrap_err().code, "settingsUnreadable");
        assert_eq!(bench.downloads(), [""; 0]);

        // A file where the folder should be.
        let bench = Bench::new(&json!({}));
        std::fs::remove_dir(bench.folder.path().join("effects")).unwrap();
        bench.write("effects", "");
        let refused = bench.export().unwrap_err();
        assert_eq!(refused.code, "configurationEffectsUnreadable");
        assert_eq!(bench.downloads(), [""; 0]);
    }

    #[cfg(windows)]
    #[test]
    fn nothing_is_written_when_an_effect_is_held_by_another_program() {
        use std::os::windows::fs::OpenOptionsExt;
        let bench = Bench::new(&json!({}));
        bench.write("effects/Free.ts", "export {}");
        bench.write("effects/Held.ts", "export {}");
        let mut alone = std::fs::OpenOptions::new();
        let _held = alone
            .read(true)
            .share_mode(0)
            .open(bench.folder.path().join("effects/Held.ts"))
            .unwrap();
        let refused = bench.export().unwrap_err();
        assert_eq!(
            refused,
            Failure::new("configurationEffectUnreadable").with("name", "Held")
        );
        assert_eq!(bench.downloads(), [""; 0]);
    }

    #[test]
    fn a_file_has_16_mib_at_most() {
        let bench = Bench::new(&json!({}));
        bench.write("effects/Big.ts", "x");
        let (text, _) = exported(&bench.store).unwrap();
        let room = 16_777_216 - text.len();

        bench.write("effects/Big.ts", "x".repeat(room + 1));
        let file = bench.export().unwrap().file;
        assert_eq!(bench.text(&file).len(), 16_777_216);
        assert!(read(&bench.text(&file)).is_ok());

        bench.write("effects/Big.ts", "x".repeat(room + 2));
        let refused = bench.export().unwrap_err();
        assert_eq!(refused.code, "configurationFileTooLarge");
        assert_eq!(bench.downloads(), ["Candeo configuration.candeo.json"]);
        let above = format!("{} ", bench.text(&file));
        assert_eq!(read(&above).unwrap_err().code, "configurationFileTooLarge");
    }

    fn file(content: Value) -> String {
        let mut file = json!({ "candeo": "configuration", "version": 1 });
        let fields = file.as_object_mut().unwrap();
        fields.extend(content.as_object().unwrap().clone());
        file.to_string()
    }

    #[test]
    fn a_file_with_one_part_unknown_is_refused() {
        let refused = |text: &str| read(text).err().map(|f| f.code);
        assert_eq!(refused(&file(json!({}))), None);
        let device = |more: Value| {
            let mut device = json!({ "vid": 1, "pid": 2 });
            let fields = device.as_object_mut().unwrap();
            fields.extend(more.as_object().unwrap().clone());
            json!({ "devices": [device] })
        };
        let cron = json!({ "kind": "cron", "expr": "0 * * * *" });
        let game = json!({ "name": "G", "devices": [{ "vid": 1, "pid": 2 }], "when": cron, "game": "cs2",
            "show": { "effect": "shipped:Clock" } });
        let kept = json!({ "effect": "shipped:Aurora", "values": {} });
        let region = json!({ "region": "logo" });
        let mask = |name: &str| json!({ "name": name, "keys": ["11"] });
        let named = |name: &str| json!({ "name": name, "effect": "shipped:Fill", "values": {} });
        let scene =
            |name: &str| json!({ "name": name, "vid": 1, "pid": 2, "effect": "shipped:Fill" });
        let masked = json!({ "effect": "shipped:Fill", "mask": { "saved": "WASD" } });
        for good in [
            device(json!({ "settings": [kept], "regions": [region] })),
            json!({ "rules": [game] }),
            json!({ "savedMasks": [mask("M")], "savedLayers": [named("L")],
                "presets": [named("P")], "scenes": [scene("S")] }),
            json!({ "savedLayers": [{ "name": "L", "effect": "shipped:Fill", "mask": { "saved": "wasd" } }],
                "savedMasks": [{ "name": "WASD", "keys": ["11"] }] }),
        ] {
            assert_eq!(refused(&file(good.clone())), None, "{good}");
        }
        for bad in [
            json!({ "weather": [] }),
            json!({ "scenes": {} }),
            json!({ "preferences": { "logLevel": "debug" } }),
            json!({ "preferences": { "language": "eo" } }),
            json!({ "preferences": { "theme": { "dark": null } } }),
            json!({ "preferences": { "resumeEffects": "yes" } }),
            json!({ "preferences": { "soundGain": 3.5 } }),
            json!({ "preferences": { "soundSensitivity": -0.1 } }),
            json!({ "effects": [{ "name": "a/b", "source": "" }] }),
            json!({ "effects": [{ "name": "CON", "source": "" }] }),
            json!({ "effects": [{ "name": "A", "source": "" }, { "name": "a", "source": "" }] }),
            json!({ "devices": [{ "vid": 1, "pid": 2 }, { "vid": 1, "pid": 2 }] }),
            json!({ "devices": [{ "vid": 1 }] }),
            device(json!({ "fingerprint": "f" })),
            device(json!({ "brightness": 256 })),
            device(json!({ "effect": "" })),
            device(json!({ "settings": [kept, kept] })),
            device(json!({ "regions": [region, region] })),
            device(json!({ "regions": [{ "region": "logo", "vid": 1 }] })),
            device(json!({ "layers": [{ "id": "l1", "effect": "shipped:Fill" }] })),
            device(json!({ "layers": vec![json!({ "effect": "shipped:Fill" }); 8] })),
            device(json!({ "layers": [masked] })),
            device(json!({ "regions": [{ "region": "logo", "layers": [masked] }] })),
            json!({ "savedLayers": [{ "name": "L", "effect": "shipped:Fill", "mask": { "saved": "WASD" } }] }),
            json!({ "savedMasks": [{ "name": "M", "keys": ["11"], "id": "m1" }] }),
            json!({ "savedMasks": [{ "name": "M" }] }),
            json!({ "savedMasks": [mask("M"), mask(" m")] }),
            json!({ "savedMasks": [mask(" ")] }),
            json!({ "savedLayers": [named("L"), named("l ")] }),
            json!({ "savedLayers": [named("")] }),
            json!({ "presets": [named("P"), named("p")] }),
            json!({ "presets": [named("")] }),
            json!({ "presets": [{ "name": "P", "effect": "", "values": {} }] }),
            json!({ "scenes": [scene("S"), scene("s ")] }),
            json!({ "scenes": [scene("")] }),
            json!({ "savedMasks": [{ "name": "M", "lights": [1], "vid": 1 }] }),
            json!({ "rules": [game, game] }),
            json!({ "rules": [{ "devices": [{ "vid": 1, "pid": 2 }], "when": { "kind": "cron", "expr": "no" },
                "show": { "effect": "shipped:Clock" } }] }),
        ] {
            assert_eq!(
                refused(&file(bad.clone())),
                Some("configurationFileInvalid"),
                "{bad}"
            );
        }
        let twice = r#"{"candeo":"configuration","version":1,"rules":[],"rules":[]}"#;
        assert_eq!(refused(twice), Some("configurationFileInvalid"));
        let scene = r#"{"candeo":"scene","version":1}"#;
        assert_eq!(refused(scene), Some("configurationFileInvalid"));
        let newer = r#"{"candeo":"configuration","version":2,"weather":[]}"#;
        assert_eq!(refused(newer), Some("configurationFileNewer"));
    }
}
