//! Scenes: a target's whole lighting under a name — its effect with its
//! settings, and its layers — saved from one device or region and put back on
//! any (`docs/design/scenes.md`).
//!
//! What a scene holds comes from `settings.json` and what is applied from the
//! scene there: the window sends names and targets, never a lighting. One
//! function, [`plan`], says what a scene is on a target, for its preview and
//! for *Apply* alike.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;
use std::time::SystemTime;

use candeo_device::{Layout, Region};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use tauri::{AppHandle, Manager, State};

use crate::activity::{Cause, Change};
use crate::failure::Failure;
use crate::layers::{
    self, Aim, LayerRecord, LayerSpec, NameProblem, Planned, SavedMaskRecord, StackRecord,
    MAX_LAYERS, MAX_NAME_LEN,
};
use crate::runtime::composition::{self, LayerStart, Mask, StackStart};
use crate::runtime::{Bindings, Candidate, DeviceOut, EffectStart, Engine};
use crate::storage::{Applied, EffectEntry, EffectKey, EffectState, Settings, Store};
use crate::{AppState, CmdResult, DeviceRef};

pub(crate) mod files;

// ---------------------------------------------------------------- records

/// A scene as `settings.json` keeps it. Every value is written, as a preset's
/// are, and no layer names a saved mask: what changes later elsewhere changes
/// no scene.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
struct SceneRecord {
    name: String,
    /// The model it was saved on: its layers' `lights` and `region` mean
    /// something there only.
    vid: u16,
    pid: u16,
    effect: String,
    #[serde(default)]
    values: Map<String, Value>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    bindings: Bindings,
    /// Bottom to top.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    layers: Vec<LayerSpec>,
    /// What this version does not know, written back unchanged (#373).
    #[serde(flatten)]
    unknown: Map<String, Value>,
}

impl SceneRecord {
    /// An entry of the file, `None` when it cannot be offered: a field of the
    /// wrong type, no name, no effect. It stays in the file as it is.
    fn read(entry: &Value) -> Option<Self> {
        let scene = Self::deserialize(entry).ok()?;
        let named = layers::trimmed_name(&scene.name).is_ok();
        (named && !scene.effect.is_empty()).then_some(scene)
    }

    fn written(&self) -> CmdResult<Value> {
        serde_json::to_value(self)
            .map_err(|e| Failure::unexpected(format!("scene not serialisable: {e}")))
    }
}

fn checked_name(typed: &str) -> CmdResult<String> {
    layers::trimmed_name(typed).map_err(|problem| match problem {
        NameProblem::Empty => Failure::new("sceneNameEmpty"),
        NameProblem::TooLong => Failure::new("sceneNameTooLong").with("max", MAX_NAME_LEN),
    })
}

fn not_found(name: &str) -> Failure {
    Failure::new("sceneNotFound").with("name", name.trim())
}

fn name_taken(name: &str) -> Failure {
    Failure::new("sceneExists").with("name", name)
}

/// An effect's own name, for a sentence: its key without its folder.
pub(crate) fn effect_name(key: &str) -> &str {
    key.split_once(':').map_or(key, |(_, name)| name)
}

/// A scene in the window's list.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ListedScene {
    pub name: String,
    pub effect: String,
    /// How many layers it holds.
    pub layers: usize,
}

impl Settings {
    /// The scenes that can be offered, with their place in the file: of two of
    /// one name, the first.
    fn offered_scenes(&self) -> Vec<(usize, SceneRecord)> {
        let mut names = BTreeSet::new();
        self.scenes
            .iter()
            .enumerate()
            .filter_map(|(at, entry)| Some((at, SceneRecord::read(entry)?)))
            .filter(|(_, scene)| names.insert(scene.name.trim().to_lowercase()))
            .collect()
    }

    fn scene(&self, name: &str) -> CmdResult<(usize, SceneRecord)> {
        self.offered_scenes()
            .into_iter()
            .find(|(_, scene)| layers::same_name(scene.name.trim(), name.trim()))
            .ok_or_else(|| not_found(name))
    }

    pub(crate) fn listed_scenes(&self) -> Vec<ListedScene> {
        self.offered_scenes()
            .into_iter()
            .map(|(_, scene)| ListedScene {
                name: scene.name,
                effect: scene.effect,
                layers: scene.layers.len(),
            })
            .collect()
    }

    /// Every effect a scene names, one hidden by another of its name included.
    pub(crate) fn scene_effects(&self) -> BTreeSet<String> {
        self.scenes
            .iter()
            .filter_map(SceneRecord::read)
            .flat_map(|scene| {
                let layers = scene.layers.into_iter().map(|l| l.effect);
                std::iter::once(scene.effect).chain(layers)
            })
            .filter(|effect| !effect.is_empty())
            .collect()
    }

    /// Follows renamed effects in every scene that can be read; the others
    /// stay as they are written.
    pub(crate) fn rename_scene_effects(&mut self, renames: &BTreeMap<String, String>) {
        let follow = |holder: &mut Value| {
            let Some(effect) = holder.get_mut("effect") else {
                return;
            };
            if let Some(name) = effect.as_str().and_then(|e| renames.get(e)) {
                *effect = name.as_str().into();
            }
        };
        for entry in &mut self.scenes {
            if SceneRecord::read(entry).is_none() {
                continue;
            }
            follow(entry);
            let layers = entry.get_mut("layers").and_then(Value::as_array_mut);
            layers.into_iter().flatten().for_each(follow);
        }
    }

    /// Adds a scene, last of the list.
    fn save_scene(&mut self, name: &str, aim: &Aim, content: Content) -> CmdResult<()> {
        let name = checked_name(name)?;
        if self.scene(&name).is_ok() {
            return Err(name_taken(&name));
        }
        let entry = content.record(name, aim.device, Map::new()).written()?;
        self.scenes.push(entry);
        Ok(())
    }

    /// Gives a scene another content; its name, its place and what this
    /// version does not know of it stay.
    fn update_scene(&mut self, name: &str, aim: &Aim, content: Content) -> CmdResult<()> {
        let (at, was) = self.scene(name)?;
        self.scenes[at] = content
            .record(was.name, aim.device, was.unknown)
            .written()?;
        Ok(())
    }

    /// Renames a scene where it stands; a change of case alone is a rename.
    fn rename_scene(&mut self, from: &str, to: &str) -> CmdResult<()> {
        let (at, _) = self.scene(from)?;
        let to = checked_name(to)?;
        if self.scene(&to).is_ok_and(|(taken, _)| taken != at) {
            return Err(name_taken(&to));
        }
        self.scenes[at]["name"] = to.into();
        Ok(())
    }

    /// Puts a deleted scene back at its place, under the first free name if
    /// another took its own.
    fn restore_scene(&mut self, mut entry: Value, at: usize) {
        if let Some(name) = entry["name"].as_str().map(str::trim) {
            let free = self.free_scene_name(name);
            if free != name {
                entry["name"] = free.into();
            }
        }
        self.scenes.insert(at.min(self.scenes.len()), entry);
    }

    /// `name`, or the first free one made from it.
    fn free_scene_name(&self, name: &str) -> String {
        let scenes = self.listed_scenes();
        let taken = scenes.iter().map(|s| s.name.trim().to_lowercase());
        crate::storage::free_name(name, &taken.collect())
    }
}

// ---------------------------------------------------------------- effects

/// The effects a scene names, each read once: its declaration, or why it
/// cannot run now.
struct Effects(BTreeMap<String, CmdResult<EffectEntry>>);

impl Effects {
    fn read<'a>(store: &Store, keys: impl Iterator<Item = &'a str>) -> Self {
        let keys: BTreeSet<&str> = keys.collect();
        Self(
            keys.into_iter()
                .map(|key| (key.to_owned(), Self::ready(store, key)))
                .collect(),
        )
    }

    /// A file that cannot be read right now is no missing effect: its own
    /// failure says so.
    fn ready(store: &Store, key: &str) -> CmdResult<EffectEntry> {
        let missing = || Failure::new("sceneEffectMissing").with("name", effect_name(key));
        let not_ready = || Failure::new("sceneEffectNotReady").with("name", effect_name(key));
        let parsed = EffectKey::parse(key).map_err(|_| missing())?;
        match store.effect(&parsed) {
            Ok(entry) if entry.state == EffectState::Ready => Ok(entry),
            Ok(_) => Err(not_ready()),
            Err(e) if e.code == "effectNotFound" => Err(missing()),
            Err(e) if e.code == "effectNotCompiled" => Err(not_ready()),
            Err(e) => Err(e),
        }
    }

    fn get(&self, key: &str) -> CmdResult<&EffectEntry> {
        match self.0.get(key) {
            Some(found) => found.as_ref().map_err(Clone::clone),
            None => Err(Failure::unexpected(format!("effect “{key}” was not read"))),
        }
    }

    /// `key` ready to be a base on a target, or why it cannot be.
    fn base(
        &self,
        key: &str,
        device: &Layout,
        target: Option<&'static Region>,
    ) -> CmdResult<&EffectEntry> {
        let entry = self.get(key)?;
        if !entry
            .manifest
            .applies_to(target.map_or(device, |r| r.layout))
        {
            return Err(Failure::new("sceneNotHere").with("name", &entry.manifest.name));
        }
        Ok(entry)
    }
}

// ---------------------------------------------------------------- saving

/// A layer of a scene or of the lighting being saved, and why it is left out.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LayerRow {
    pub effect: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<Failure>,
}

/// A layer left out. Two layers can draw the same effect: its place says which.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LeftOut {
    /// From the bottom of the device's stack, the first being 1.
    pub place: usize,
    pub effect: String,
    pub reason: Failure,
}

/// What the lighting kept for a target gives a scene.
struct Content {
    effect: String,
    values: Map<String, Value>,
    bindings: Bindings,
    layers: Vec<LayerSpec>,
    /// Every layer of the target, those left out with why.
    rows: Vec<LayerRow>,
}

impl Content {
    fn record(self, name: String, device: DeviceRef, unknown: Map<String, Value>) -> SceneRecord {
        SceneRecord {
            name,
            vid: device.vid,
            pid: device.pid,
            effect: self.effect,
            values: self.values,
            bindings: self.bindings,
            layers: self.layers,
            unknown,
        }
    }

    fn left_out(&self) -> Vec<LeftOut> {
        let left = |(i, row): (usize, &LayerRow)| {
            Some(LeftOut {
                place: i + 1,
                effect: row.effect.clone(),
                reason: row.reason.clone()?,
            })
        };
        self.rows.iter().enumerate().filter_map(left).collect()
    }
}

/// What is kept for a target, whatever a rule or a hardware effect shows there
/// now, as a scene holds it.
///
/// Refused when an effect it names is missing or not ready: the lighting is
/// there, a file could not be used, and a scene saved without it would be
/// poorer for good. A layer that cannot run for a reason of its own is left
/// out, and said.
fn capture(settings: &Settings, store: &Store, aim: &Aim) -> CmdResult<Content> {
    let DeviceRef { vid, pid } = aim.device;
    let effect = settings
        .applied(vid, pid, aim.region())
        .ok_or_else(|| Failure::new("sceneNoBase"))?;
    let stack = settings.stack_of(aim.device, aim.region());
    let keys = stack.iter().map(|l| l.spec.effect.as_str());
    let effects = Effects::read(store, keys.chain([effect]));
    let base = effects.base(effect, aim.layout, aim.target)?;
    // Every effect first: a layer left out for its mask does not hide that its
    // effect is not ready.
    let mut library = Vec::new();
    for layer in stack {
        library.push(effects.get(&layer.spec.effect)?.clone());
    }

    let (values, bindings) = settings.kept(vid, pid, aim.region(), effect);
    let mut content = Content {
        effect: effect.to_owned(),
        values: crate::storage::starting_params(&base.manifest, values),
        bindings,
        layers: Vec::new(),
        rows: Vec::new(),
    };
    let planned = layers::planned(settings, &library, aim.layout, aim.target);
    for (layer, (_, verdict)) in stack.iter().zip(planned) {
        let reason = match verdict {
            Ok(planned) => {
                let spec = own_copy(&layer.spec, planned, &settings.saved_masks, aim.device);
                content.layers.push(spec);
                None
            }
            Err(reason) => Some(reason),
        };
        content.rows.push(LayerRow {
            effect: layer.spec.effect.clone(),
            reason,
        });
    }
    Ok(content)
}

/// A layer as a scene keeps it: every value it starts with, and the lights of
/// the saved mask it names rather than its name.
fn own_copy(
    layer: &LayerSpec,
    planned: Planned,
    saved: &[SavedMaskRecord],
    device: DeviceRef,
) -> LayerSpec {
    let mut spec = layer.clone();
    spec.values = planned.params;
    let named = spec.mask.as_ref().and_then(|m| m.saved.as_deref());
    if let Some(record) = saved.iter().find(|m| named == Some(m.id.as_str())) {
        spec.mask = Some(record.mask_for(Some((device.vid, device.pid))));
    }
    spec.saved()
}

// ---------------------------------------------------------------- on a target

/// What a scene is on a target.
struct Plan {
    effect: String,
    /// What its base starts with, or why it cannot run there: the scene is
    /// then not applied.
    base: CmdResult<(Map<String, Value>, Bindings)>,
    /// Bottom to top, those left out included.
    layers: Vec<PlannedLayer>,
}

struct PlannedLayer {
    /// As the target would keep it.
    spec: LayerSpec,
    verdict: CmdResult<Planned>,
    /// How many of its chosen keys have no light there.
    missing_keys: usize,
}

impl SceneRecord {
    /// [`plan`], with its effects as the library has them now.
    fn plan(
        &self,
        store: &Store,
        device: &'static Layout,
        target: Option<&'static Region>,
    ) -> Plan {
        let layers = self.layers.iter().map(|l| l.effect.as_str());
        let effects = Effects::read(store, layers.chain([self.effect.as_str()]));
        plan(self, &effects, device, target)
    }
}

fn plan(
    scene: &SceneRecord,
    effects: &Effects,
    device: &'static Layout,
    target: Option<&'static Region>,
) -> Plan {
    let base = effects
        .base(&scene.effect, device, target)
        .and_then(|entry| {
            let values = crate::storage::starting_params(&entry.manifest, Some(&scene.values));
            let bindings = crate::runtime::checked_bindings(scene.bindings.clone())?;
            Ok((values, bindings))
        });
    let same_model = (scene.vid, scene.pid) == (device.vid, device.pid);
    let mut runnable = 0;
    let layers = scene
        .layers
        .iter()
        .map(|layer| {
            let mut spec = layer.clone();
            let verdict = carried(&mut spec, same_model).and_then(|()| {
                let entry = std::slice::from_ref(effects.get(&spec.effect)?);
                // No saved mask is given: a scene that names one was written
                // by hand, and what it lights would change under it.
                let planned = layers::check_layer(&spec, entry, &[], device, target)?;
                runnable += 1;
                if runnable > MAX_LAYERS {
                    return Err(layers::too_many());
                }
                Ok(planned)
            });
            let missing_keys = match &verdict {
                Ok(planned) => missing_keys(&planned.mask, device, target),
                Err(_) => 0,
            };
            PlannedLayer {
                spec,
                verdict,
                missing_keys,
            }
        })
        .collect();
    Plan {
        effect: scene.effect.clone(),
        base,
        layers,
    }
}

/// Keeps of a layer's mask what means something on this model: its group and
/// its keys on another than the scene's. One left with nothing would read as
/// the whole target, and light what nobody chose.
fn carried(spec: &mut LayerSpec, same_model: bool) -> CmdResult<()> {
    let Some(mask) = spec.mask.as_mut().filter(|m| !same_model && !m.is_whole()) else {
        return Ok(());
    };
    mask.lights.clear();
    mask.region = None;
    if mask.is_whole() {
        return Err(Failure::new("maskLightsNothing"));
    }
    Ok(())
}

/// Two writings of one key are one key.
fn missing_keys(mask: &Mask, device: &Layout, target: Option<&Region>) -> usize {
    let keys: BTreeSet<u16> = mask
        .keys
        .iter()
        .filter_map(|key| composition::scancode(key))
        .collect();
    let lit = |key: &u16| {
        let alone = Mask {
            keys: vec![format!("{key:x}")],
            ..Mask::default()
        };
        alone.resolve(device, target).is_ok()
    };
    keys.iter().filter(|key| !lit(key)).count()
}

impl Plan {
    /// Gives each layer that runs an id of its own, none of `taken`: its entry
    /// may be written with one, twice even.
    fn ids(&self, taken: impl Iterator<Item = String>) -> Vec<Option<String>> {
        let written = self
            .layers
            .iter()
            .filter_map(|l| l.spec.unknown.get("id")?.as_str().map(str::to_owned));
        let mut taken: BTreeSet<String> = taken.chain(written).collect();
        self.layers
            .iter()
            .map(|layer| {
                layer.verdict.as_ref().ok()?;
                let id = {
                    let names = taken.iter().map(String::as_str).collect();
                    layers::fresh_id("l", &names)
                };
                taken.insert(id.clone());
                Some(id)
            })
            .collect()
    }

    /// The layers that run, ready to start under `ids`. One whose code cannot
    /// be read keeps its place, with why.
    fn layer_starts(&self, store: &Store, ids: &[Option<String>]) -> CmdResult<Vec<LayerStart>> {
        let mut starts = Vec::new();
        for (layer, id) in self.layers.iter().zip(ids) {
            let (Ok(planned), Some(id)) = (&layer.verdict, id) else {
                continue;
            };
            let params = Value::Object(planned.params.clone());
            let bindings = planned.bindings.clone();
            let read =
                crate::runtime::effect_start(store, &planned.effect, &params, bindings.clone());
            let (start, unreadable) = match read {
                Ok(start) => (start, None),
                Err(e) => {
                    let nothing = EffectStart {
                        effect_id: planned.effect.clone(),
                        js: String::new(),
                        params: crate::runtime::serialised(&params)?,
                        bindings,
                    };
                    (nothing, Some(e.to_string()))
                }
            };
            starts.push(LayerStart {
                id: id.clone(),
                start,
                mask: planned.mask.clone(),
                look: planned.look.clone(),
                unreadable,
            });
        }
        Ok(starts)
    }

    /// The layers that run, as the target keeps them.
    fn records(&self, ids: &[Option<String>]) -> Vec<LayerRecord> {
        self.layers
            .iter()
            .zip(ids)
            .filter_map(|(layer, id)| {
                let mut spec = layer.spec.clone();
                spec.values = layer.verdict.as_ref().ok()?.params.clone();
                // Beside the record's own, it would be written twice, and the
                // file could not be read any more.
                spec.unknown.remove("id");
                Some(LayerRecord {
                    id: id.clone()?,
                    spec: spec.saved(),
                })
            })
            .collect()
    }
}

// ---------------------------------------------------------------- what is remembered

/// What the last scene applied replaced, and the last scene deleted: forgotten
/// when Candeo quits.
#[derive(Default)]
pub struct Scenes(Mutex<Memory>);

#[derive(Default)]
struct Memory {
    /// Numbers applications and deletions, so that a late request undoes no
    /// other.
    count: u64,
    offer: Option<Offer>,
    deleted: Option<Deleted>,
}

impl Memory {
    fn number(&mut self) -> u64 {
        self.count += 1;
        self.count
    }
}

/// A scene deleted, to put back until the scenes change or an effect is
/// renamed.
struct Deleted {
    number: u64,
    entry: Value,
    at: usize,
    /// The others, as the deletion left them.
    others: Vec<Value>,
}

/// An application that can be undone.
struct Offer {
    number: u64,
    name: String,
    effect: String,
    aim: Aim,
    before: Before,
    after: Lighting,
    materials: Materials,
}

/// What a scene replaced on its target.
#[derive(Clone)]
struct Before {
    applied: Option<String>,
    /// The scene's effect as it was set there; none are kept when both are
    /// empty.
    values: Map<String, Value>,
    bindings: Bindings,
    stack: Option<StackRecord>,
}

/// A device's lighting as an application left it. Another one, whoever made
/// it, ends *Undo*.
#[derive(PartialEq)]
struct Lighting {
    changes: u64,
    split: bool,
    /// The one chosen, and the file that defines the device with what it says:
    /// reading the same one again changes nothing.
    definition: (Option<String>, Option<(String, String)>),
    targets: Vec<TargetLighting>,
}

#[derive(PartialEq)]
struct TargetLighting {
    applied: Option<String>,
    values: Map<String, Value>,
    bindings: Bindings,
    stack: Vec<LayerRecord>,
}

impl Lighting {
    fn of(settings: &Settings, layout: &Layout, changes: u64) -> Self {
        let device = DeviceRef::of(layout);
        let DeviceRef { vid, pid } = device;
        let regions = layout.regions.iter().map(|r| Some(r.id));
        let targets = std::iter::once(None)
            .chain(regions)
            .map(|region| {
                let applied = settings.applied(vid, pid, region);
                let (values, bindings) = applied
                    .map(|effect| settings.kept(vid, pid, region, effect))
                    .unwrap_or_default();
                TargetLighting {
                    values: values.cloned().unwrap_or_default(),
                    bindings,
                    stack: settings.stack_of(device, region).to_vec(),
                    applied: applied.map(str::to_owned),
                }
            })
            .collect();
        Self {
            changes,
            split: settings.split(vid, pid).is_some(),
            definition: (
                settings.definition_choices().remove(&(vid, pid)),
                crate::catalog::content_of(device),
            ),
            targets,
        }
    }
}

/// What is drawn with on every device: the effects' files and the saved masks.
/// Something new changes nothing.
struct Materials {
    effects: BTreeMap<EffectKey, (u64, SystemTime)>,
    masks: Vec<SavedMaskRecord>,
}

impl Materials {
    fn read(settings: &Settings, store: &Store) -> CmdResult<Self> {
        Ok(Self {
            effects: store.effect_files()?,
            masks: settings.saved_masks.clone(),
        })
    }

    fn still_in(&self, now: &Self) -> bool {
        self.effects
            .iter()
            .all(|(key, file)| now.effects.get(key) == Some(file))
            && self.masks.iter().all(|mask| now.masks.contains(mask))
    }
}

// ---------------------------------------------------------------- applying

/// What applying and undoing act on.
struct Stage<'a> {
    store: &'a Store,
    engine: &'a Engine,
    memory: &'a Scenes,
    out: &'a dyn Fn(DeviceRef) -> Box<dyn DeviceOut>,
}

/// The *Undo* offered in the window.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Undoable {
    pub application: u64,
    pub name: String,
    pub device: DeviceRef,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub region: Option<&'static str>,
}

impl Offer {
    fn shown(&self) -> Undoable {
        Undoable {
            application: self.number,
            name: self.name.clone(),
            device: self.aim.device,
            region: self.aim.region(),
        }
    }
}

impl Stage<'_> {
    /// Loads what a target is to run while what runs there goes on: `stack` on
    /// the target, and on the other regions what `settings` keeps for them.
    fn prepare(
        &self,
        settings: &Settings,
        aim: &Aim,
        stack: StackStart,
    ) -> Result<Candidate, String> {
        let stacks = match aim.target {
            None => vec![(None, stack)],
            Some(target) => {
                let mut others = settings.clone();
                let DeviceRef { vid, pid } = aim.device;
                others.set_applied(vid, pid, Some(target.id), None);
                others.replace_stack(aim.device, Some(target.id), Vec::new());
                let starts = crate::runtime::saved_region_starts(
                    self.store, &others, aim.device, aim.layout,
                );
                let mut this = Some(stack);
                crate::runtime::region_stacks(self.store, &others, aim.layout, starts)
                    .into_iter()
                    .map(|(region, other)| {
                        let own = (region.id == target.id).then(|| this.take()).flatten();
                        (Some(region), own.unwrap_or(other))
                    })
                    .collect()
            }
        };
        let out = (self.out)(aim.device);
        self.engine
            .prepare_stacks(aim.device, aim.layout, out, aim.target, stacks)
    }

    /// Puts a scene on a target: everything is loaded, then written, then
    /// shown, so that a refusal changes neither the file nor the lighting.
    fn apply(&self, name: &str, aim: Aim) -> CmdResult<Undoable> {
        let DeviceRef { vid, pid } = aim.device;
        let mut settings = self.store.read_settings()?;
        let materials = Materials::read(&settings, self.store)?;
        let (_, scene) = settings.scene(name)?;
        let plan = scene.plan(self.store, aim.layout, aim.target);
        let (values, bindings) = plan.base.clone()?;
        let base = crate::runtime::effect_start(
            self.store,
            &plan.effect,
            &Value::Object(values.clone()),
            bindings.clone(),
        )?;
        let stack = settings.stack_of(aim.device, aim.region());
        let ids = plan.ids(stack.iter().map(|l| l.id.clone()));
        let layers = plan.layer_starts(self.store, &ids)?;

        let (was_kept, was_bound) = settings.kept(vid, pid, aim.region(), &plan.effect);
        let mut before = Before {
            applied: settings.applied(vid, pid, aim.region()).map(str::to_owned),
            values: was_kept.cloned().unwrap_or_default(),
            bindings: was_bound,
            stack: None,
        };
        let applied = Applied {
            effect: &plan.effect,
            values,
            bindings,
        };
        settings.set_applied(vid, pid, aim.region(), Some(applied));
        before.stack = settings.replace_stack(aim.device, aim.region(), plan.records(&ids));

        let base = Some(base);
        let candidate = self
            .prepare(&settings, &aim, StackStart { base, layers })
            .map_err(|error| crate::runtime::not_started(&plan.effect, error))?;
        self.store.write_settings(&settings)?;
        let changes = self.engine.replace(aim.device, candidate);

        let mut memory = self.memory.0.lock().unwrap();
        let offer = Offer {
            number: memory.number(),
            name: scene.name,
            effect: plan.effect,
            aim,
            before,
            after: Lighting::of(&settings, aim.layout, changes),
            materials,
        };
        let shown = offer.shown();
        memory.offer = Some(offer);
        Ok(shown)
    }

    /// The *Undo* that still holds, and forgets one that does not. A file that
    /// cannot be read ends nothing.
    fn offered(&self) -> CmdResult<Option<Undoable>> {
        let mut memory = self.memory.0.lock().unwrap();
        let Some(offer) = &memory.offer else {
            return Ok(None);
        };
        let settings = self.store.read_settings()?;
        let changes = self.engine.changes(offer.aim.device);
        let holds = Lighting::of(&settings, offer.aim.layout, changes) == offer.after
            && offer
                .materials
                .still_in(&Materials::read(&settings, self.store)?);
        if !holds {
            memory.offer = None;
        }
        Ok(memory.offer.as_ref().map(Offer::shown))
    }

    /// Gives back what an application replaced, and says what is there again.
    /// Refused for another application than the one offered; one that fails can
    /// be tried again.
    fn undo(&self, application: u64) -> CmdResult<Undone> {
        let over = || Failure::new("sceneUndoOver");
        self.offered()?
            .filter(|offered| offered.application == application)
            .ok_or_else(over)?;
        let mut memory = self.memory.0.lock().unwrap();
        let offer = memory.offer.as_ref().ok_or_else(over)?;
        let (aim, before) = (offer.aim, offer.before.clone());
        let DeviceRef { vid, pid } = aim.device;

        let mut settings = self.store.read_settings()?;
        let scene = Applied {
            effect: &offer.effect,
            values: before.values,
            bindings: before.bindings,
        };
        settings.set_applied(vid, pid, aim.region(), Some(scene));
        match aim.region() {
            None => settings.set_active_effect(vid, pid, before.applied.as_deref()),
            Some(region) => settings.set_region_effect(vid, pid, region, before.applied.as_deref()),
        };
        settings.restore_stack(aim.device, aim.region(), before.stack);

        let base = match &before.applied {
            Some(effect) => match self.kept_start(&settings, &aim, effect) {
                // Gone before the scene came: it is named again, and its
                // layers run without it, as they did.
                Err(e) if e.code == "effectNotFound" => None,
                start => Some(start?),
            },
            None => None,
        };
        let runs = base.is_some();
        let layers = layers::starts(self.store, &settings, aim.layout, aim.target);
        if aim.target.is_none() && !runs && layers.is_empty() {
            self.store.write_settings(&settings)?;
            self.engine.stop(aim.device);
        } else {
            let effect = before.applied.as_deref().unwrap_or_default();
            let candidate = self
                .prepare(&settings, &aim, StackStart { base, layers })
                .map_err(|error| crate::runtime::not_started(effect, error))?;
            self.store.write_settings(&settings)?;
            self.engine.replace(aim.device, candidate);
        }
        let undone = Undone {
            aim,
            scene: offer.effect.clone(),
            back: before.applied.filter(|_| runs),
            nothing: !runs && settings.stack_of(aim.device, aim.region()).is_empty(),
        };
        memory.offer = None;
        Ok(undone)
    }

    /// `effect` with the settings kept for it on a target.
    fn kept_start(&self, settings: &Settings, aim: &Aim, effect: &str) -> CmdResult<EffectStart> {
        let DeviceRef { vid, pid } = aim.device;
        let entry = self.store.effect(&EffectKey::parse(effect)?)?;
        let (values, bindings) = settings.kept(vid, pid, aim.region(), effect);
        let params = crate::storage::starting_params(&entry.manifest, values);
        crate::runtime::effect_start(self.store, effect, &Value::Object(params), bindings)
    }

    /// Removes a scene, and answers with the number that puts it back.
    fn delete(&self, name: &str) -> CmdResult<Deletion> {
        let mut settings = self.store.read_settings()?;
        let (at, _) = settings.scene(name)?;
        let entry = settings.scenes.remove(at);
        self.store.write_settings(&settings)?;
        let mut memory = self.memory.0.lock().unwrap();
        let number = memory.number();
        let scenes = settings.listed_scenes();
        memory.deleted = Some(Deleted {
            number,
            entry,
            at,
            others: settings.scenes,
        });
        Ok(Deletion {
            deletion: number,
            scenes,
        })
    }

    /// Puts the scene deleted last back, unless the scenes changed since.
    fn restore(&self, deletion: u64) -> CmdResult<Vec<ListedScene>> {
        let mut settings = self.store.read_settings()?;
        let mut memory = self.memory.0.lock().unwrap();
        let deleted = memory
            .deleted
            .as_ref()
            .filter(|d| d.number == deletion && d.others == settings.scenes)
            .ok_or_else(|| Failure::new("sceneRestoreOver"))?;
        settings.restore_scene(deleted.entry.clone(), deleted.at);
        self.store.write_settings(&settings)?;
        memory.deleted = None;
        Ok(settings.listed_scenes())
    }
}

/// What an *Undo* gave back.
struct Undone {
    aim: Aim,
    /// The scene's effect, which runs no more.
    scene: String,
    /// The base that runs again.
    back: Option<String>,
    /// Neither a base nor a layer: the target is dark.
    nothing: bool,
}

/// The scenes changed, or an effect was renamed, which a scene deleted before
/// names as it was called: that one is not put back any more.
pub(crate) fn forget_deletion(app: &AppHandle) {
    if let Some(scenes) = app.try_state::<Scenes>() {
        scenes.forget_deletion();
    }
}

impl Scenes {
    fn forget_deletion(&self) {
        self.0.lock().unwrap().deleted = None;
    }
}

// ---------------------------------------------------------------- commands

/// Runs `act` with what a scene is applied with. The window alone reaches it:
/// no rule, no tray entry and no assistant does.
fn on_stage<T>(app: &AppHandle, act: impl FnOnce(&Stage) -> CmdResult<T>) -> CmdResult<T> {
    let state = app.state::<AppState>();
    let store = crate::storage::store(app)?;
    act(&Stage {
        store: &store,
        engine: &state.engine,
        memory: &app.state::<Scenes>(),
        out: &|device| Box::new(state.handle(device)),
    })
}

#[tauri::command]
pub fn list_scenes(app: AppHandle) -> CmdResult<Vec<ListedScene>> {
    Ok(crate::storage::store(&app)?
        .read_settings()?
        .listed_scenes())
}

/// What a scene saved now from a target would hold.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SceneContent {
    pub effect: String,
    /// Bottom to top.
    pub layers: Vec<LayerRow>,
}

/// For the dialog that saves or updates a scene: nothing is written.
#[tauri::command]
pub fn scene_content(
    app: AppHandle,
    device: DeviceRef,
    region: Option<String>,
) -> CmdResult<SceneContent> {
    let aim = Aim::of(&app, device, region.as_deref())?;
    let store = crate::storage::store(&app)?;
    let content = capture(&store.read_settings()?, &store, &aim)?;
    Ok(SceneContent {
        effect: content.effect,
        layers: content.rows,
    })
}

/// The scenes once one was saved, and the layers it was saved without.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SavedScene {
    pub scenes: Vec<ListedScene>,
    pub left_out: Vec<LeftOut>,
}

fn keep(
    store: &Store,
    aim: &Aim,
    write: impl FnOnce(&mut Settings, Content) -> CmdResult<()>,
) -> CmdResult<SavedScene> {
    let mut settings = store.read_settings()?;
    let content = capture(&settings, store, aim)?;
    let left_out = content.left_out();
    write(&mut settings, content)?;
    store.write_settings(&settings)?;
    Ok(SavedScene {
        scenes: settings.listed_scenes(),
        left_out,
    })
}

/// Saves the lighting kept for a target as a scene, last of the list.
#[tauri::command]
pub fn save_scene(
    app: AppHandle,
    name: String,
    device: DeviceRef,
    region: Option<String>,
) -> CmdResult<SavedScene> {
    let aim = Aim::of(&app, device, region.as_deref())?;
    let saved = keep(&crate::storage::store(&app)?, &aim, |settings, content| {
        settings.save_scene(&name, &aim, content)
    })?;
    forget_deletion(&app);
    Ok(saved)
}

/// Replaces what a scene holds by the lighting kept for a target.
#[tauri::command]
pub fn update_scene(
    app: AppHandle,
    name: String,
    device: DeviceRef,
    region: Option<String>,
) -> CmdResult<SavedScene> {
    let aim = Aim::of(&app, device, region.as_deref())?;
    let saved = keep(&crate::storage::store(&app)?, &aim, |settings, content| {
        settings.update_scene(&name, &aim, content)
    })?;
    forget_deletion(&app);
    Ok(saved)
}

#[tauri::command]
pub fn rename_scene(app: AppHandle, from: String, to: String) -> CmdResult<Vec<ListedScene>> {
    let store = crate::storage::store(&app)?;
    let mut settings = store.read_settings()?;
    settings.rename_scene(&from, &to)?;
    store.write_settings(&settings)?;
    forget_deletion(&app);
    Ok(settings.listed_scenes())
}

/// The scenes once one was deleted, and what puts it back.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Deletion {
    pub deletion: u64,
    pub scenes: Vec<ListedScene>,
}

#[tauri::command]
pub fn delete_scene(app: AppHandle, name: String) -> CmdResult<Deletion> {
    on_stage(&app, |stage| stage.delete(&name))
}

#[tauri::command]
pub fn restore_scene(app: AppHandle, deletion: u64) -> CmdResult<Vec<ListedScene>> {
    on_stage(&app, |stage| stage.restore(deletion))
}

/// A scene as it is on a target, previewed there.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ScenePreview {
    pub name: String,
    pub effect: String,
    /// Why its base cannot run there: *Apply* would be refused.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refused: Option<Failure>,
    pub values: Map<String, Value>,
    pub bindings: Bindings,
    /// Bottom to top.
    pub layers: Vec<PreviewedLayer>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PreviewedLayer {
    /// Its id in the preview's status; none when it is left out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub effect: String,
    /// Why it is left out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<Failure>,
    /// Why it did not load: with no part that runs, the preview has no status
    /// to say it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// How many of its chosen keys have no light there.
    pub missing_keys: usize,
}

/// Previews a scene on a target. Its layers show even when its base cannot
/// run, which the answer says.
fn preview(store: &Store, engine: &Engine, name: &str, aim: &Aim) -> CmdResult<ScenePreview> {
    let (_, scene) = store.read_settings()?.scene(name)?;
    let plan = scene.plan(store, aim.layout, aim.target);
    let ids = plan.ids(std::iter::empty());
    let base = plan.base.as_ref().map_err(Clone::clone);
    let base = base.and_then(|(values, bindings)| {
        let params = Value::Object(values.clone());
        crate::runtime::effect_start(store, &plan.effect, &params, bindings.clone())
    });
    let mut refused = base.as_ref().err().cloned();
    let stack = StackStart {
        base: base.ok(),
        layers: plan.layer_starts(store, &ids)?,
    };
    let start = |stack| {
        engine
            .start_preview_stack(aim.device, aim.target, stack, aim.layout)
            .map_err(Failure::unexpected)
    };
    let mut verdict = start(stack)?;
    if let Err(error) = verdict.base {
        refused.get_or_insert_with(|| crate::runtime::not_started(&plan.effect, error));
        // A base that does not load takes its layers with it.
        let layers = plan.layer_starts(store, &ids)?;
        verdict = start(StackStart { base: None, layers })?;
    }
    let mut errors: BTreeMap<String, String> = verdict
        .layers
        .into_iter()
        .filter_map(|(id, loaded)| Some((id, loaded.err()?.to_string())))
        .collect();
    let (values, bindings) = plan.base.unwrap_or((scene.values, scene.bindings));
    Ok(ScenePreview {
        name: scene.name,
        effect: plan.effect,
        refused,
        values,
        bindings,
        layers: plan
            .layers
            .into_iter()
            .zip(ids)
            .map(|(layer, id)| PreviewedLayer {
                error: id.as_ref().and_then(|id| errors.remove(id)),
                id,
                effect: layer.spec.effect,
                reason: layer.verdict.err(),
                missing_keys: layer.missing_keys,
            })
            .collect(),
    })
}

#[tauri::command]
pub fn start_preview_scene(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
    device: DeviceRef,
    region: Option<String>,
) -> CmdResult<ScenePreview> {
    let aim = Aim::looked_at(&app, device, region.as_deref())?;
    preview(&crate::storage::store(&app)?, &state.engine, &name, &aim)
}

/// Puts a scene on a target, in place of its effect and all its layers.
#[tauri::command]
pub fn apply_scene(
    app: AppHandle,
    name: String,
    device: DeviceRef,
    region: Option<String>,
) -> CmdResult<Undoable> {
    let aim = Aim::of(&app, device, region.as_deref())?;
    let applied = on_stage(&app, |stage| stage.apply(&name, aim))?;
    let name = applied.name.clone();
    lit(&app, &aim, Change::Scene { name });
    Ok(applied)
}

/// The *Undo* to offer, if the last scene applied can still be undone.
#[tauri::command]
pub fn scene_undo(app: AppHandle) -> CmdResult<Option<Undoable>> {
    on_stage(&app, |stage| stage.offered())
}

/// Gives back what a scene replaced.
#[tauri::command]
pub fn undo_scene(app: AppHandle, application: u64) -> CmdResult<()> {
    let undone = on_stage(&app, |stage| stage.undo(application))?;
    let change = if undone.nothing {
        Change::Stopped {
            effect: undone.scene,
        }
    } else {
        Change::Back {
            effect: undone.back,
        }
    };
    lit(&app, &undone.aim, change);
    Ok(())
}

/// Someone changed a target's lighting: a rule that interrupts the device
/// ends, and every view is told.
fn lit(app: &AppHandle, aim: &Aim, change: Change) {
    crate::automations::dismiss(app, aim.device);
    crate::activity::record(app, aim.device, aim.region(), change, Cause::Window);
    crate::tray::refresh(app);
    crate::tray::notify_state_changed(app);
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use candeo_device::definition;
    use candeo_protocol::Rgb;
    use serde_json::json;

    use super::*;
    use crate::runtime::EngineStatus;

    fn deathstalker() -> &'static Layout {
        definition::builtin_layout("razer-deathstalker-v2-pro.json").unwrap()
    }

    fn m18() -> &'static Layout {
        definition::builtin_layout("alienware-m18-r1.json").unwrap()
    }

    fn r5() -> &'static Layout {
        definition::builtin_layout("alienware-17-r5-zones.json").unwrap()
    }

    fn whole(layout: &'static Layout) -> Aim {
        Aim {
            device: DeviceRef::of(layout),
            layout,
            target: None,
        }
    }

    fn on(layout: &'static Layout, region: &str) -> Aim {
        Aim {
            target: Some(layout.region(region).unwrap()),
            ..whole(layout)
        }
    }

    /// Lights every key and zone in one colour, `r`, `g` and `b`.
    const PAINT: &str = "export default { kinds: 'all', params: { \
        r: { kind: 'number', label: 'r', min: 0, max: 255, default: 10 }, \
        g: { kind: 'number', label: 'g', min: 0, max: 255, default: 20 } }, \
        render({ layout, frame, params }) { \
        for (const key of layout.keys) frame.set(key, { r: Number(params.r), g: Number(params.g), b: 0 }) } }";
    const KEYS_ONLY: &str = "export default { kinds: ['keys'], render() {} }";

    /// A device that keeps what it receives.
    #[derive(Default)]
    struct Lights {
        received: AtomicU32,
        last: Mutex<Vec<Rgb>>,
    }

    impl DeviceOut for Arc<Lights> {
        fn present(
            &self,
            frame: &mut dyn FnMut() -> Vec<Rgb>,
            _abandon: Option<&dyn Fn()>,
        ) -> Option<Result<(), String>> {
            *self.last.lock().unwrap() = frame();
            self.received.fetch_add(1, Ordering::Relaxed);
            Some(Ok(()))
        }

        fn take_over(&self) {
            self.received.fetch_add(1, Ordering::Relaxed);
        }

        fn turn_off(&self) {
            self.received.fetch_add(1, Ordering::Relaxed);
        }
    }

    struct Bench {
        folder: tempfile::TempDir,
        store: Store,
        engine: Engine,
        memory: Scenes,
        lights: Arc<Lights>,
    }

    impl Bench {
        /// A library with `user:Paint`, `user:Other` painting alike, and
        /// `user:Keys`, for keys alone.
        fn new() -> Self {
            let folder = tempfile::tempdir().unwrap();
            let at = |part: &str| folder.path().join(part);
            let store = Store::new(&at("data"), &at("effects"), &at("config"), &at("cache"));
            let bench = Self {
                folder,
                store,
                engine: Engine::default(),
                memory: Scenes::default(),
                lights: Arc::default(),
            };
            bench.effect("Paint", PAINT);
            bench.effect("Other", PAINT);
            bench.effect("Keys", KEYS_ONLY);
            bench
        }

        /// Writes an effect of the user's, not compiled.
        fn source(&self, name: &str, source: &str) -> String {
            let key = EffectKey::user(name);
            let _ = std::fs::remove_file(self.file(name));
            self.store.save_effect_source(&key, source, true).unwrap()
        }

        fn effect(&self, name: &str, source: &str) {
            let hash = self.source(name, source);
            let entry = self.store.compile_effect(&EffectKey::user(name), &hash);
            assert_eq!(entry.unwrap().error, None);
        }

        /// `user:Fails`, ready in the library, whose code throws once loaded.
        fn effect_that_fails(&self) {
            self.effect("Fails", PAINT);
            let cached = files(&self.folder.path().join("cache"));
            let record = cached
                .iter()
                .find(|f| f.file_stem().is_some_and(|n| n == "Fails"))
                .unwrap();
            let mut json: Value = serde_json::from_slice(&std::fs::read(record).unwrap()).unwrap();
            json["js"] = "throw new Error('no')".into();
            std::fs::write(record, json.to_string()).unwrap();
        }

        fn file(&self, name: &str) -> std::path::PathBuf {
            self.folder
                .path()
                .join("effects")
                .join(format!("{name}.ts"))
        }

        fn settings(&self) -> Settings {
            self.store.read_settings().unwrap()
        }

        /// The whole settings, as they are written.
        fn everything(&self) -> Value {
            serde_json::to_value(self.settings()).unwrap()
        }

        fn change<T>(&self, change: impl FnOnce(&mut Settings) -> T) -> T {
            let mut settings = self.settings();
            let answer = change(&mut settings);
            self.store.write_settings(&settings).unwrap();
            answer
        }

        fn stage<T>(&self, act: impl FnOnce(&Stage) -> T) -> T {
            act(&Stage {
                store: &self.store,
                engine: &self.engine,
                memory: &self.memory,
                out: &|_| Box::new(Arc::clone(&self.lights)),
            })
        }

        /// Keeps this lighting for a target: its base, what was set there, and
        /// its layers.
        fn light(&self, aim: &Aim, effect: &str, values: Value, layers: Value) {
            self.change(|s| {
                let DeviceRef { vid, pid } = aim.device;
                let applied = Applied {
                    effect,
                    values: values.as_object().unwrap().clone(),
                    bindings: Bindings::new(),
                };
                s.set_applied(vid, pid, aim.region(), Some(applied));
                s.replace_stack(aim.device, aim.region(), of_json(layers));
            });
        }

        fn save(&self, name: &str, aim: &Aim) -> CmdResult<SavedScene> {
            keep(&self.store, aim, |s, content| {
                s.save_scene(name, aim, content)
            })
        }

        fn update(&self, name: &str, aim: &Aim) -> CmdResult<SavedScene> {
            keep(&self.store, aim, |s, content| {
                s.update_scene(name, aim, content)
            })
        }

        fn apply(&self, name: &str, aim: &Aim) -> CmdResult<Undoable> {
            self.stage(|stage| stage.apply(name, *aim))
        }

        fn undo(&self, application: u64) -> CmdResult<()> {
            self.undone(application).map(|_| ())
        }

        fn undone(&self, application: u64) -> CmdResult<Undone> {
            self.stage(|stage| stage.undo(application))
        }

        fn offered(&self) -> Option<Undoable> {
            self.stage(|stage| stage.offered()).unwrap()
        }

        fn preview(&self, name: &str, aim: &Aim) -> ScenePreview {
            preview(&self.store, &self.engine, name, aim).unwrap()
        }

        /// The file's scenes, as written by hand.
        fn write_scenes(&self, scenes: Value) {
            self.change(|s| s.scenes = scenes.as_array().unwrap().clone());
        }

        fn status(&self, aim: &Aim) -> Option<EngineStatus> {
            let all = self.engine.device_status();
            let on = all.into_iter().find(|s| s.device == aim.device);
            on.map(|s| s.status)
        }

        /// The settings file takes no write until this is dropped.
        fn read_only(&self) -> ReadOnly {
            let file = self.folder.path().join("config").join("settings.json");
            let kept = std::fs::read(&file).unwrap();
            // A write goes through a neighbour renamed over the file: a
            // folder in its place refuses it on every system.
            std::fs::create_dir_all(file.with_extension("json.tmp").join("in the way")).unwrap();
            ReadOnly { file, kept }
        }

        fn until_red(&self, light: usize, r: u8) {
            wait_for(&format!("light {light} at {r}"), || {
                let last = self.lights.last.lock().unwrap();
                last.get(light).is_some_and(|c| c.r == r)
            });
        }
    }

    /// Every file under a folder.
    fn files(folder: &std::path::Path) -> Vec<std::path::PathBuf> {
        let entries = std::fs::read_dir(folder).unwrap();
        entries
            .map(|e| e.unwrap().path())
            .flat_map(|p| if p.is_dir() { files(&p) } else { vec![p] })
            .collect()
    }

    struct ReadOnly {
        file: std::path::PathBuf,
        kept: Vec<u8>,
    }

    impl Drop for ReadOnly {
        fn drop(&mut self) {
            std::fs::remove_dir_all(self.file.with_extension("json.tmp")).unwrap();
            if !std::thread::panicking() {
                assert_eq!(std::fs::read(&self.file).unwrap(), self.kept);
            }
        }
    }

    fn wait_for(what: &str, mut ready: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !ready() {
            assert!(Instant::now() < deadline, "never: {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn of_json<T: serde::de::DeserializeOwned>(value: Value) -> T {
        serde_json::from_value(value).unwrap()
    }

    fn code<T: std::fmt::Debug>(answer: CmdResult<T>) -> &'static str {
        answer.unwrap_err().code
    }

    fn names(settings: &Settings) -> Vec<String> {
        let listed = settings.listed_scenes();
        listed.into_iter().map(|s| s.name).collect()
    }

    /// A scene of the file, of the DeathStalker.
    fn scene(name: &str, effect: &str, layers: Value) -> Value {
        let DeviceRef { vid, pid } = DeviceRef::of(deathstalker());
        json!({ "name": name, "vid": vid, "pid": pid, "effect": effect, "layers": layers })
    }

    /// A target's layers in the file, without their ids.
    fn specs(settings: &Settings, aim: &Aim) -> Vec<Value> {
        let stack = settings.stack_of(aim.device, aim.region());
        stack
            .iter()
            .map(|l| serde_json::to_value(&l.spec).unwrap())
            .collect()
    }

    fn reasons(preview: &ScenePreview) -> Vec<Option<&'static str>> {
        let reason = |l: &PreviewedLayer| l.reason.as_ref().map(|r| r.code);
        preview.layers.iter().map(reason).collect()
    }

    // ------------------------------------------------------------ saving

    #[test]
    fn a_scene_holds_every_value_and_every_layer_s_look() {
        let bench = Bench::new();
        let aim = whole(deathstalker());
        let DeviceRef { vid, pid } = aim.device;
        bench.light(
            &aim,
            "user:Paint",
            json!({ "r": 200 }),
            json!([
                { "id": "l1", "effect": "user:Other", "values": { "g": 7 },
                  "bindings": { "r": "signal:x" }, "mask": { "keys": ["1e"] },
                  "blend": "cover", "opacity": 40,
                  "follows": { "source": "signal:y", "floor": 5 } },
                { "id": "l2", "effect": "user:Paint" }
            ]),
        );
        bench.change(|s| {
            let applied = Applied {
                effect: "user:Paint",
                values: of_json(json!({ "r": 200 })),
                bindings: of_json(json!({ "g": "signal:z" })),
            };
            s.set_applied(vid, pid, None, Some(applied))
        });

        let saved = bench.save("  Calm ", &aim).unwrap();
        assert_eq!(saved.left_out, vec![]);
        assert_eq!(
            bench.settings().scenes,
            vec![json!({
                "name": "Calm", "vid": vid, "pid": pid, "effect": "user:Paint",
                "values": { "r": 200, "g": 20 }, "bindings": { "g": "signal:z" },
                "layers": [
                    { "effect": "user:Other", "values": { "r": 10, "g": 7 },
                      "bindings": { "r": "signal:x" }, "mask": { "keys": ["1e"] },
                      "blend": "cover", "opacity": 40,
                      "follows": { "source": "signal:y", "floor": 5 } },
                    { "effect": "user:Paint", "values": { "r": 10, "g": 20 } }
                ]
            })]
        );
    }

    #[test]
    fn a_scene_puts_back_the_lighting_it_was_saved_from() {
        let bench = Bench::new();
        let aim = whole(deathstalker());
        let DeviceRef { vid, pid } = aim.device;
        let layers = json!([
            { "id": "l1", "effect": "user:Other", "values": { "r": 1, "g": 2 }, "mask": { "keys": ["1e"] } },
            { "id": "l2", "effect": "user:Other", "values": { "r": 3, "g": 4 }, "mask": { "keys": ["1f"] },
              "blend": "multiply", "opacity": 40, "bindings": { "r": "signal:c" } }
        ]);
        let without = PAINT.replace(", default: 20", "");
        bench.effect("Paint", &without);
        bench.light(&aim, "user:Paint", json!({ "r": 200 }), layers);
        bench.change(|s| {
            s.set_effect_bindings(vid, pid, "user:Paint", of_json(json!({ "g": "signal:a" })));
        });
        bench.save("Calm", &aim).unwrap();
        let before = bench.settings();

        let other = json!([{ "id": "l3", "effect": "user:Paint", "values": { "r": 9, "g": 9 } }]);
        bench.light(&aim, "user:Other", json!({ "r": 5 }), other);
        bench.change(|s| {
            s.set_effect_params(vid, pid, "user:Paint", of_json(json!({ "r": 6 })));
            s.set_effect_bindings(vid, pid, "user:Paint", of_json(json!({ "r": "signal:b" })));
        });
        // Another default for one, a first one for another, and a new
        // parameter: the scene keeps the value it was saved with, and takes
        // the two others.
        bench.effect(
            "Paint",
            &PAINT.replace("default: 10", "default: 99").replace(
                "params: {",
                "params: { b: { kind: 'number', label: 'b', min: 0, max: 255, default: 33 },",
            ),
        );
        bench.apply("Calm", &aim).unwrap();

        let after = bench.settings();
        assert_eq!(after.applied(vid, pid, None), Some("user:Paint"));
        let (values, bindings) = after.kept(vid, pid, None, "user:Paint");
        assert_eq!(
            Value::Object(values.unwrap().clone()),
            json!({ "r": 200, "g": 20, "b": 33 })
        );
        assert_eq!(bindings, of_json(json!({ "g": "signal:a" })));
        assert_eq!(specs(&after, &aim), specs(&before, &aim));
        bench.engine.stop_all();
    }

    #[test]
    fn a_scene_keeps_the_lights_of_a_saved_mask_not_its_name() {
        for deleted in [false, true] {
            let bench = Bench::new();
            let aim = whole(deathstalker());
            bench.change(|s| {
                s.saved_masks = of_json(json!([{ "id": "k1", "name": "Mine", "keys": ["1e"] }]))
            });
            let layers = json!([{ "id": "l1", "effect": "user:Other", "blend": "cover",
                "values": { "r": 99 }, "mask": { "saved": "k1" } }]);
            bench.light(&aim, "user:Paint", json!({}), layers);
            bench.save("Calm", &aim).unwrap();
            bench.change(|s| {
                if deleted {
                    s.saved_masks.clear();
                } else {
                    s.saved_masks[0].mask.keys = vec!["1f".into()];
                }
            });
            bench.apply("Calm", &aim).unwrap();
            let specs = specs(&bench.settings(), &aim);
            assert_eq!(specs[0]["mask"], json!({ "keys": ["1e"] }));
            // Drawn there, and there alone.
            let at = |code: u16| {
                let key = aim.layout.keys.iter().find(|k| k.scancode == code);
                usize::from(key.unwrap().index)
            };
            bench.until_red(at(0x1e), 99);
            bench.until_red(at(0x1f), 10);
            bench.engine.stop_all();
        }
    }

    #[test]
    fn a_layer_that_cannot_run_is_left_out_of_the_scene_and_said() {
        let bench = Bench::new();
        let aim = whole(deathstalker());
        let layers = json!([
            { "id": "l1", "effect": "user:Other", "blend": "later" },
            { "id": "l2", "effect": "user:Other", "mask": { "saved": "gone" } },
            { "id": "l3", "effect": "user:Other", "mask": { "keys": ["1e"] } }
        ]);
        bench.light(&aim, "user:Paint", json!({}), layers);
        let saved = bench.save("Calm", &aim).unwrap();
        let codes: Vec<_> = saved
            .left_out
            .iter()
            .map(|r| (r.place, r.reason.code))
            .collect();
        assert_eq!(codes, [(1, "layerBlendUnknown"), (2, "maskNotFound")]);
        assert_eq!(saved.scenes[0].layers, 1);
        let kept = &bench.settings().scenes[0]["layers"][0]["mask"];
        assert_eq!(kept, &json!({ "keys": ["1e"] }));
    }

    /// An effect that is there and could not be used is no reason to save less.
    #[test]
    fn nothing_is_saved_without_an_effect_it_names() {
        let bench = Bench::new();
        let aim = whole(deathstalker());
        bench.light(&aim, "user:Paint", json!({}), json!([]));
        bench.save("Calm", &aim).unwrap();
        let before = bench.settings().scenes;

        bench.source("Late", PAINT);
        // With its mask gone too, its effect is what is said.
        let masks = [json!({ "keys": ["1e"] }), json!({ "saved": "gone" })];
        for (effect, name, expected, mask) in [
            ("user:Late", "Late", "sceneEffectNotReady", &masks[0]),
            ("user:Late", "Late", "sceneEffectNotReady", &masks[1]),
            ("user:Gone", "Gone", "sceneEffectMissing", &masks[0]),
            ("user:Gone", "Gone", "sceneEffectMissing", &masks[1]),
        ] {
            let layers = json!([{ "id": "l1", "effect": effect, "mask": mask }]);
            bench.light(&aim, "user:Paint", json!({}), layers);
            let refused = bench.save("Other", &aim).unwrap_err();
            assert_eq!(refused.code, expected);
            assert_eq!(refused.params["name"], name);
            assert_eq!(code(bench.update("Calm", &aim)), expected);
            bench.light(&aim, effect, json!({}), json!([]));
            assert_eq!(code(bench.save("Other", &aim)), expected);
        }
        assert_eq!(bench.settings().scenes, before);
    }

    #[test]
    fn a_scene_needs_a_base_that_runs_there() {
        let bench = Bench::new();
        let aim = whole(m18());
        assert_eq!(code(bench.save("Calm", &aim)), "sceneNoBase");
        let layers = json!([{ "id": "l1", "effect": "user:Paint" }]);
        bench.change(|s| s.replace_stack(aim.device, None, of_json(layers)));
        assert_eq!(code(bench.save("Calm", &aim)), "sceneNoBase");
        let zones = whole(r5());
        bench.light(&zones, "user:Keys", json!({}), json!([]));
        assert_eq!(code(bench.save("Calm", &zones)), "sceneNotHere");
    }

    // ------------------------------------------------------------ names

    #[test]
    fn a_scene_s_name_is_short_and_its_own() {
        let bench = Bench::new();
        let aim = whole(deathstalker());
        bench.light(&aim, "user:Paint", json!({}), json!([]));
        assert_eq!(code(bench.save("  ", &aim)), "sceneNameEmpty");
        assert_eq!(code(bench.save(&"é".repeat(65), &aim)), "sceneNameTooLong");
        bench.save(&"é".repeat(64), &aim).unwrap();
        bench.save("Calm", &aim).unwrap();
        assert_eq!(code(bench.save("cALM", &aim)), "sceneExists");
        bench.change(|s| {
            assert_eq!(code(s.rename_scene("Calm", &"É".repeat(64))), "sceneExists");
            s.rename_scene("calm", "CALM").unwrap();
        });
        assert_eq!(names(&bench.settings())[1], "CALM");
    }

    #[test]
    fn an_absent_scene_is_refused() {
        let bench = Bench::new();
        let aim = whole(deathstalker());
        bench.light(&aim, "user:Paint", json!({}), json!([]));
        let before = bench.settings();
        assert_eq!(code(bench.apply("Calm", &aim)), "sceneNotFound");
        assert_eq!(code(bench.update("Calm", &aim)), "sceneNotFound");
        assert_eq!(
            code(bench.change(|s| s.rename_scene("Calm", "Other"))),
            "sceneNotFound"
        );
        assert_eq!(code(bench.stage(|s| s.delete("Calm"))), "sceneNotFound");
        assert_eq!(bench.settings(), before);
    }

    #[test]
    fn an_update_keeps_the_name_the_place_and_what_is_unknown() {
        let bench = Bench::new();
        let mut first = scene("Calm", "user:Other", json!([{ "effect": "user:Paint" }]));
        first["later"] = json!({ "a": 1 });
        first["bindings"] = json!({ "r": "signal:x" });
        bench.write_scenes(json!([first, scene("Last", "user:Other", json!([]))]));
        let aim = whole(m18());
        bench.light(&aim, "user:Paint", json!({}), json!([]));
        bench.update("calm", &aim).unwrap();
        let DeviceRef { vid, pid } = aim.device;
        assert_eq!(
            bench.settings().scenes[0],
            json!({ "name": "Calm", "vid": vid, "pid": pid, "effect": "user:Paint",
                "values": { "r": 10, "g": 20 }, "later": { "a": 1 } })
        );
        assert_eq!(names(&bench.settings()), ["Calm", "Last"]);
    }

    #[test]
    fn a_deleted_scene_comes_back_at_its_place() {
        let bench = Bench::new();
        let of = |name: &str| scene(name, "user:Paint", json!([]));
        bench.write_scenes(json!([of("A"), of("Calm"), of("B")]));
        let gone = bench.stage(|s| s.delete("calm")).unwrap();
        assert_eq!(names(&bench.settings()), ["A", "B"]);
        bench.stage(|s| s.restore(gone.deletion)).unwrap();
        assert_eq!(names(&bench.settings()), ["A", "Calm", "B"]);
        assert_eq!(
            code(bench.stage(|s| s.restore(gone.deletion))),
            "sceneRestoreOver"
        );

        // The scenes changed since.
        let gone = bench.stage(|s| s.delete("Calm")).unwrap();
        bench.change(|s| s.rename_scene("A", "C").unwrap());
        assert_eq!(
            code(bench.stage(|s| s.restore(gone.deletion))),
            "sceneRestoreOver"
        );
    }

    #[test]
    fn a_scene_deleted_before_an_effect_was_renamed_stays_deleted() {
        let bench = Bench::new();
        bench.write_scenes(json!([scene("Calm", "user:Paint", json!([]))]));
        let gone = bench.stage(|s| s.delete("Calm")).unwrap();
        bench.memory.forget_deletion();
        let late = bench.stage(|s| s.restore(gone.deletion));
        assert_eq!(code(late), "sceneRestoreOver");
        assert!(bench.settings().scenes.is_empty());
    }

    #[test]
    fn a_scene_put_back_under_a_taken_name_is_numbered() {
        let bench = Bench::new();
        let of = |name: &str| scene(name, "user:Paint", json!([]));
        bench.change(|s| {
            s.scenes = vec![of("calm"), of("Calm (2)")];
            s.restore_scene(of("Calm"), 1);
        });
        assert_eq!(names(&bench.settings()), ["calm", "Calm (3)", "Calm (2)"]);
    }

    // ------------------------------------------------------------ the file

    #[test]
    fn what_cannot_be_read_costs_itself_alone() {
        let bench = Bench::new();
        let mut unknown = scene(
            "Sound",
            "user:Paint",
            json!([{ "effect": "user:Other", "later": 1 }]),
        );
        unknown["later"] = json!([2]);
        let written = json!([
            { "name": "Sound", "vid": "no", "effect": "user:Paint" },
            { "name": " ", "vid": 1, "pid": 2, "effect": "user:Paint" },
            scene(&"x".repeat(65), "user:Paint", json!([])),
            scene("Baseless", "", json!([])),
            scene("Deep", "user:Paint", json!([{ "effect": "user:Paint", "opacity": "half" }])),
            7,
            unknown,
            scene("sound", "user:Other", json!([])),
            scene("Hole", "user:Paint", json!([{ "blend": "cover" }]))
        ]);
        bench.write_scenes(written.clone());
        let settings = bench.settings();
        assert_eq!(names(&settings), ["Sound", "Hole"]);
        assert_eq!(settings.listed_scenes()[0].effect, "user:Paint");

        bench.change(|s| s.rename_scene("sound", "Loud").unwrap());
        let mut expected = written.as_array().unwrap().clone();
        expected[6]["name"] = "Loud".into();
        assert_eq!(bench.settings().scenes, expected);

        let aim = whole(deathstalker());
        let hole = bench.preview("Hole", &aim);
        assert_eq!(reasons(&hole), [Some("sceneEffectMissing")]);
        bench.apply("Hole", &aim).unwrap();
        bench.stage(|s| s.delete("Loud")).unwrap();
        // The one it hid is offered then.
        assert_eq!(names(&bench.settings()), ["sound", "Hole"]);
        bench.engine.stop_all();
    }

    #[test]
    fn no_scene_leaves_no_key_and_a_layer_s_unknown_field_survives() {
        let bench = Bench::new();
        bench.change(|_| ());
        let json = serde_json::to_value(bench.settings()).unwrap();
        assert!(json.get("scenes").is_none());

        let aim = whole(deathstalker());
        let layers = json!([{ "id": "l1", "effect": "user:Other", "later": { "a": 1 } }]);
        bench.light(&aim, "user:Paint", json!({}), layers);
        bench.save("Calm", &aim).unwrap();
        assert_eq!(
            bench.settings().scenes[0]["layers"][0]["later"],
            json!({ "a": 1 })
        );
        bench.apply("Calm", &aim).unwrap();
        assert_eq!(
            specs(&bench.settings(), &aim)[0]["later"],
            json!({ "a": 1 })
        );
        bench.engine.stop_all();
    }

    // ------------------------------------------------------------ elsewhere

    /// The DeathStalker cut in two regions, `a` with the first lights: no
    /// built-in definition has both keys and regions.
    fn two_regions() -> &'static Layout {
        static SPLIT: std::sync::OnceLock<&'static Layout> = std::sync::OnceLock::new();
        SPLIT.get_or_init(|| {
            let (_, text) = definition::BUILTIN
                .iter()
                .find(|(file, _)| *file == "razer-deathstalker-v2-pro.json")
                .unwrap();
            let mut json: Value = serde_json::from_str(text).unwrap();
            let mut lights: Vec<u16> = deathstalker().keys.iter().map(|k| k.index).collect();
            lights.sort_unstable();
            let rest = lights.split_off(20);
            json["regions"] = json!([
                { "id": "a", "name": { "en": "A" }, "lights": lights },
                { "id": "b", "name": { "en": "B" }, "lights": rest }
            ]);
            definition::load(&json.to_string()).unwrap()
        })
    }

    fn key_in(region: &str, inside: bool) -> String {
        let layout = two_regions();
        let lights = |key: &&candeo_device::Key| {
            let alone = Mask {
                keys: vec![format!("{:x}", key.scancode)],
                ..Mask::default()
            };
            alone.resolve(layout, layout.region(region)).is_ok() == inside
        };
        format!("{:x}", layout.keys.iter().find(lights).unwrap().scancode)
    }

    #[test]
    fn keys_that_are_not_there_are_counted_once() {
        let bench = Bench::new();
        // The yen key: on neither keyboard.
        let masked = |keys: Value| {
            let mask = json!({ "keys": keys });
            scene(
                "Calm",
                "user:Paint",
                json!([{ "effect": "user:Other", "mask": mask }]),
            )
        };
        for aim in [whole(deathstalker()), whole(m18())] {
            bench.write_scenes(json!([masked(json!(["1e", "7d", "007D"]))]));
            let shown = bench.preview("Calm", &aim);
            assert_eq!(reasons(&shown), [None]);
            assert_eq!(shown.layers[0].missing_keys, 1);

            bench.write_scenes(json!([masked(json!(["7d"]))]));
            let shown = bench.preview("Calm", &aim);
            assert_eq!(reasons(&shown), [Some("maskLightsNothing")]);
        }
        let keys = json!([key_in("a", true), key_in("a", false)]);
        bench.write_scenes(json!([masked(keys)]));
        let shown = bench.preview("Calm", &on(two_regions(), "a"));
        assert_eq!(reasons(&shown), [None]);
        assert_eq!(shown.layers[0].missing_keys, 1);
        bench.engine.stop_all();
    }

    #[test]
    fn a_mask_keeps_what_another_model_understands() {
        let bench = Bench::new();
        let light = deathstalker().keys[0].index;
        let mixed = scene(
            "Mixed",
            "user:Paint",
            json!([
                { "effect": "user:Other", "mask": { "keys": ["1e"], "lights": [light] } },
                { "effect": "user:Other", "mask": { "keys": ["7d"], "lights": [light] } },
                { "effect": "user:Other", "mask": { "lights": [light] } },
                { "effect": "user:Other", "mask": { "region": "lid" } }
            ]),
        );
        bench.write_scenes(json!([mixed]));
        let here = bench.preview("Mixed", &whole(deathstalker()));
        assert_eq!(
            reasons(&here),
            [None, None, None, Some("maskRegionUnknown")]
        );
        assert_eq!(here.layers[1].missing_keys, 1);

        let aim = whole(m18());
        let nothing = Some("maskLightsNothing");
        let there = bench.preview("Mixed", &aim);
        assert_eq!(reasons(&there), [None, nothing, nothing, nothing]);
        bench.apply("Mixed", &aim).unwrap();
        let specs = specs(&bench.settings(), &aim);
        assert_eq!(specs.len(), 1);
        assert_eq!(specs[0]["mask"], json!({ "keys": ["1e"] }));
        bench.engine.stop_all();
    }

    #[test]
    fn a_layer_whose_effect_cannot_be_used_is_named_and_left_out() {
        let bench = Bench::new();
        bench.source("Late", PAINT);
        let hash = bench.source("Broken", "export default {");
        let broken = bench
            .store
            .compile_effect(&EffectKey::user("Broken"), &hash)
            .unwrap();
        assert_eq!(broken.state, EffectState::Broken);
        let layers = json!([
            { "effect": "user:Gone" }, { "effect": "user:Late" }, { "effect": "user:Broken" },
            { "effect": "user:Other" }
        ]);
        bench.write_scenes(json!([scene("Calm", "user:Paint", layers)]));
        let aim = whole(deathstalker());
        let shown = bench.preview("Calm", &aim);
        assert_eq!(shown.refused, None);
        assert_eq!(
            reasons(&shown),
            [
                Some("sceneEffectMissing"),
                Some("sceneEffectNotReady"),
                Some("sceneEffectNotReady"),
                None
            ]
        );
        assert_eq!(
            shown.layers[0].reason.as_ref().unwrap().params["name"],
            "Gone"
        );
        assert_eq!(shown.layers[3].missing_keys, 0);
        bench.apply("Calm", &aim).unwrap();
        let specs = specs(&bench.settings(), &aim);
        assert_eq!(specs.len(), 1);
        assert_eq!(specs[0]["effect"], "user:Other");
        bench.engine.stop_all();
    }

    #[test]
    fn a_base_that_cannot_run_refuses_the_scene() {
        let bench = Bench::new();
        bench.source("Late", PAINT);
        bench.effect_that_fails();
        let layers = json!([{ "effect": "user:Other" }]);
        let of = |name: &str, effect: &str| scene(name, effect, layers.clone());
        bench.write_scenes(json!([
            of("1", "user:Gone"),
            of("2", "user:Late"),
            of("3", "user:Keys"),
            of("4", "user:Fails")
        ]));
        let aim = whole(r5());
        bench.light(&aim, "user:Paint", json!({ "r": 5 }), json!([]));
        let before = bench.settings();
        for (name, expected) in [
            ("1", "sceneEffectMissing"),
            ("2", "sceneEffectNotReady"),
            ("3", "sceneNotHere"),
        ] {
            assert_eq!(code(bench.apply(name, &aim)), expected);
            let shown = bench.preview(name, &aim);
            assert_eq!(shown.refused.unwrap().code, expected);
            assert_eq!(shown.layers[0].reason, None);
        }
        bench.apply("4", &aim).unwrap_err();
        assert!(bench.preview("4", &aim).refused.is_some());
        let previewed = bench
            .engine
            .preview_status()
            .expect("its layer still shows");
        assert_eq!(previewed.layers.len(), 1);
        assert_eq!(previewed.layers[0].error, None);
        assert_eq!(bench.settings(), before);
        assert!(bench.offered().is_none());
        let failing = scene("5", "user:Fails", json!([{ "effect": "user:Fails" }]));
        bench.write_scenes(json!([failing]));
        let shown = bench.preview("5", &aim);
        assert!(shown.refused.is_some());
        let error = shown.layers[0].error.as_deref().unwrap();
        assert!(error.contains("Error: no"), "{error}");
        bench.engine.stop_all();
    }

    /// Its code goes between the plan and the start, or fails when it loads:
    /// its row stays, with why, and the rest runs.
    #[test]
    fn a_layer_that_does_not_load_keeps_its_row() {
        let bench = Bench::new();
        bench.effect_that_fails();
        let layers = json!([{ "effect": "user:Fails" }, { "effect": "user:Other" }]);
        bench.write_scenes(json!([scene("Calm", "user:Paint", layers)]));
        let aim = whole(deathstalker());
        let failed = |layers: &[crate::runtime::LayerEngineStatus]| {
            let errors = layers.iter().map(|l| l.error.is_some());
            errors.collect::<Vec<_>>()
        };

        let shown = bench.preview("Calm", &aim);
        assert_eq!(reasons(&shown), [None, None]);
        let status = bench.engine.preview_status().unwrap();
        assert_eq!(failed(&status.layers), [true, false]);
        bench.apply("Calm", &aim).unwrap();
        let applied = bench.status(&aim).unwrap().layers;
        assert_eq!(failed(&applied), [true, false]);
        assert!(applied[1].running);
        assert_eq!(specs(&bench.settings(), &aim).len(), 2);

        let (_, scene) = bench.settings().scene("Calm").unwrap();
        let plan = scene.plan(&bench.store, aim.layout, aim.target);
        std::fs::remove_file(bench.file("Fails")).unwrap();
        let ids = plan.ids(std::iter::empty());
        let starts = plan.layer_starts(&bench.store, &ids).unwrap();
        assert!(starts[0].unreadable.is_some());
        assert!(starts[1].unreadable.is_none());
        let stack = StackStart {
            base: None,
            layers: starts,
        };
        let engine = &bench.engine;
        engine
            .start_preview_stack(aim.device, None, stack, aim.layout)
            .unwrap();
        let status = engine.preview_status().unwrap();
        assert_eq!(failed(&status.layers), [true, false]);
        engine.stop_all();
    }

    #[test]
    fn a_scene_written_by_hand_is_held_to_the_same_rules() {
        let bench = Bench::new();
        bench.change(|s| {
            s.saved_masks = of_json(json!([{ "id": "k1", "name": "Mine", "keys": ["1e"] }]))
        });
        let mut layers = vec![json!({ "effect": "user:Other", "mask": { "saved": "k1" } })];
        for _ in 0..8 {
            let r = layers.len();
            layers.push(json!({ "id": "l1", "effect": "user:Other", "values": { "r": r } }));
        }
        bench.write_scenes(json!([scene("Calm", "user:Paint", json!(layers))]));
        let aim = whole(deathstalker());
        let shown = bench.preview("Calm", &aim);
        let mut expected = vec![None; 9];
        expected[0] = Some("maskNotFound");
        expected[8] = Some("layerTooMany");
        assert_eq!(reasons(&shown), expected);
        let drawn = bench.engine.preview_status().unwrap().layers;
        assert_eq!(drawn.len(), 7);
        assert!(drawn.iter().all(|l| l.running));

        bench.apply("Calm", &aim).unwrap();
        let settings = bench.settings();
        let ids: BTreeSet<&str> = settings
            .stack_of(aim.device, None)
            .iter()
            .map(|l| l.id.as_str())
            .collect();
        assert_eq!(ids.len(), 7);
        let written = specs(&settings, &aim);
        let first_seven: Vec<_> = written.iter().map(|l| l["values"]["r"].clone()).collect();
        assert_eq!(first_seven, [1, 2, 3, 4, 5, 6, 7]);
        assert!(!ids.contains("l1"));
        // The scene keeps it as it was written.
        assert_eq!(settings.scenes[0]["layers"][1]["id"], "l1");
        bench.engine.stop_all();
    }

    // ------------------------------------------------------------ undo

    /// What a target keeps, as *Undo* must give it back.
    fn kept_there(settings: &Settings, aim: &Aim) -> Value {
        let DeviceRef { vid, pid } = aim.device;
        let (values, bindings) = settings.kept(vid, pid, aim.region(), "user:Paint");
        json!({
            "applied": settings.applied(vid, pid, aim.region()),
            "values": values,
            "bindings": bindings,
            "stack": settings.stack_of(aim.device, aim.region()),
        })
    }

    fn look(record: Value) -> crate::runtime::composition::Look {
        of_json::<layers::LookRecord>(record).checked().unwrap()
    }

    /// The id of region `a`'s one layer.
    fn only_layer(bench: &Bench, device: DeviceRef) -> String {
        let settings = bench.settings();
        let stack = settings.stack_of(device, Some("a"));
        assert_eq!(stack.len(), 1);
        stack[0].id.clone()
    }

    fn calm(bench: &Bench) {
        let layers = json!([{ "effect": "user:Other", "values": { "r": 60, "g": 0 }, "mask": { "keys": ["3b"] } }]);
        let mut calm = scene("Calm", "user:Paint", layers);
        calm["values"] = json!({ "r": 200, "g": 0 });
        bench.write_scenes(json!([calm]));
    }

    #[test]
    fn undo_gives_back_the_lighting_before() {
        let aim = whole(deathstalker());
        let layers = json!([{ "id": "l5", "effect": "user:Other", "mask": { "saved": "k1" } }]);
        let bench = || {
            let bench = Bench::new();
            calm(&bench);
            bench.change(|s| {
                s.saved_masks = of_json(json!([{ "id": "k1", "name": "Mine", "keys": ["1e"] }]))
            });
            bench
        };
        let round_trip = |bench: &Bench, runs: bool| {
            // Another device's layers, first in the file: they are not taken
            // for this one's.
            let others = of_json(json!([{ "id": "l9", "effect": "user:Keys" }]));
            bench.change(|s| {
                let own = s.replace_stack(aim.device, None, Vec::new());
                s.replace_stack(whole(m18()).device, None, others);
                s.restore_stack(aim.device, None, own);
            });
            let before = bench.settings();
            let undoable = bench.apply("Calm", &aim).unwrap();
            assert_ne!(
                kept_there(&bench.settings(), &aim),
                kept_there(&before, &aim)
            );
            assert_eq!(bench.offered(), Some(undoable.clone()));
            let undone = bench.undone(undoable.application).unwrap();
            assert_eq!(undone.nothing, !runs);
            assert_eq!(
                kept_there(&bench.settings(), &aim),
                kept_there(&before, &aim)
            );
            assert_eq!(bench.status(&aim).unwrap().running, runs);
            assert_eq!(bench.offered(), None);
            assert_eq!(code(bench.undo(undoable.application)), "sceneUndoOver");
        };

        let another = bench();
        another.light(&aim, "user:Other", json!({ "r": 3 }), layers.clone());
        round_trip(&another, true);
        another.until_red(0, 3);

        let same = bench();
        same.light(&aim, "user:Paint", json!({ "r": 4 }), layers.clone());
        same.change(|s| {
            let DeviceRef { vid, pid } = aim.device;
            s.set_effect_bindings(vid, pid, "user:Paint", of_json(json!({ "g": "signal:a" })));
        });
        round_trip(&same, true);

        let baseless = bench();
        baseless.change(|s| s.replace_stack(aim.device, None, of_json(layers.clone())));
        round_trip(&baseless, true);
        assert_eq!(baseless.status(&aim).unwrap().effect_id, None);

        round_trip(&bench(), false);

        let missing = bench();
        missing.light(&aim, "user:Gone", json!({}), layers.clone());
        round_trip(&missing, true);
        let status = missing.status(&aim).unwrap();
        assert_eq!(status.effect_id, None);
        assert_eq!(status.layers.len(), 1);
        assert!(status.layers[0].running);
    }

    #[test]
    fn an_undo_refused_by_the_disk_can_be_tried_again() {
        let bench = Bench::new();
        let aim = whole(deathstalker());
        calm(&bench);
        bench.light(&aim, "user:Other", json!({ "r": 3 }), json!([]));
        let undoable = bench.apply("Calm", &aim).unwrap();
        bench.until_red(0, 200);
        {
            let _full = bench.read_only();
            bench.undo(undoable.application).unwrap_err();
            assert_eq!(bench.status(&aim).unwrap().effect_id.unwrap(), "user:Paint");
        }
        bench.undo(undoable.application).unwrap();
        bench.until_red(0, 3);
        bench.engine.stop_all();
    }

    /// The base before is there, not compiled: nothing says it is gone.
    #[test]
    fn undo_does_not_drop_a_base_it_cannot_start() {
        let bench = Bench::new();
        let aim = whole(deathstalker());
        calm(&bench);
        bench.source("Late", PAINT);
        bench.light(&aim, "user:Late", json!({}), json!([]));
        let undoable = bench.apply("Calm", &aim).unwrap();
        let applied = bench.settings();
        assert_eq!(code(bench.undo(undoable.application)), "effectNotCompiled");
        assert_eq!(bench.settings(), applied);
        assert_eq!(bench.offered(), Some(undoable));
        bench.engine.stop_all();
    }

    /// Everything that ends *Undo*, and what does not.
    #[test]
    fn undo_ends_at_the_next_change_of_the_device_s_lighting() {
        let layout = two_regions();
        let aim = on(layout, "a");
        let DeviceRef { vid, pid } = aim.device;
        type Event = (&'static str, bool, fn(&Bench, DeviceRef));
        let events: &[Event] = &[
            ("another base", true, |b, d| {
                b.change(|s| s.set_region_effect(d.vid, d.pid, "a", Some("user:Other")));
            }),
            ("a value set live", true, |b, d| {
                b.engine.set_params(d, Some("a"), None, r#"{"r":1}"#.into());
            }),
            ("a value kept on another region", true, |b, d| {
                b.change(|s| {
                    let values = of_json(json!({ "r": 77 }));
                    s.set_region_effect_params(d.vid, d.pid, "b", "user:Other", values)
                });
            }),
            ("a value set live on another region", true, |b, d| {
                b.engine.set_params(d, Some("b"), None, r#"{"r":1}"#.into());
            }),
            ("a layer", true, |b, d| {
                b.change(|s| s.replace_stack(d, Some("a"), Vec::new()));
            }),
            ("a layer of another region", true, |b, d| {
                let layers = json!([{ "id": "l1", "effect": "user:Other" }]);
                b.change(|s| s.replace_stack(d, Some("b"), of_json(layers)));
            }),
            ("stopped, as for a hardware effect", true, |b, d| {
                b.engine.stop(d);
            }),
            ("a region stopped", true, |b, d| {
                b.engine.stop_region(d, "b")
            }),
            ("made whole", true, |b, d| {
                b.change(|s| s.set_split(d.vid, d.pid, None));
            }),
            ("another definition", true, |b, d| {
                b.change(|s| s.choose_definition(d.vid, d.pid, Some("mine.json")));
            }),
            ("a reset", true, |b, _| b.store.reset_settings().unwrap()),
            ("a rule takes the device", true, |b, d| {
                let start = EffectStart {
                    effect_id: "rule".into(),
                    js: crate::runtime::compile(PAINT).unwrap().js,
                    params: "{}".into(),
                    bindings: Bindings::new(),
                };
                let out = Box::new(Arc::clone(&b.lights));
                let rule = b.engine.prepare(d, start, two_regions(), out, true);
                b.engine.commit(d, rule.unwrap());
            }),
            ("an effect changed", true, |b, _| {
                b.source("Keys", "export default { render() { } }");
            }),
            ("an effect renamed", true, |b, _| {
                let renamed = b.store.rename_effect(&EffectKey::user("Keys"), "Notes");
                renamed.unwrap();
            }),
            ("an effect deleted", true, |b, _| {
                std::fs::remove_file(b.file("Keys")).unwrap();
            }),
            ("a saved mask changed", true, |b, _| {
                b.change(|s| s.saved_masks[0].mask.keys.push("1f".into()));
            }),
            ("a saved mask renamed", true, |b, _| {
                b.change(|s| s.saved_masks[0].name = "Yours".into());
            }),
            ("a saved mask deleted", true, |b, _| {
                b.change(|s| s.saved_masks.clear());
            }),
            ("a parameter bound live", true, |b, d| {
                let bound = of_json(json!({ "r": "signal:x" }));
                b.engine.set_bindings(d, Some("a"), None, bound);
            }),
            ("a layer's opacity set live", true, |b, d| {
                b.engine.set_look(
                    d,
                    Some("a"),
                    &only_layer(b, d),
                    look(json!({ "opacity": 50 })),
                );
            }),
            ("the same bindings again", false, |b, d| {
                b.engine.set_bindings(d, Some("a"), None, Bindings::new());
            }),
            ("a layer's look again", false, |b, d| {
                b.engine
                    .set_look(d, Some("a"), &only_layer(b, d), look(json!({})));
            }),
            ("a new effect", false, |b, _| b.effect("New", PAINT)),
            ("the same value again", false, |b, d| {
                b.engine
                    .set_params(d, Some("a"), None, r#"{"r":200,"g":0}"#.into());
            }),
            ("a brightness", false, |b, d| {
                b.change(|s| s.set_brightness(d.vid, d.pid, None, 40));
                let follow = crate::runtime::dimming::Dimming {
                    source: "signal:x".into(),
                    floor: 20,
                };
                b.engine.set_dimming(d, Some("a"), Some(follow));
            }),
            ("a rule drawn over", false, |b, d| {
                let start = LayerStart {
                    id: "rule".into(),
                    start: EffectStart {
                        effect_id: "user:Paint".into(),
                        js: crate::runtime::compile(PAINT).unwrap().js,
                        params: "{}".into(),
                        bindings: Bindings::new(),
                    },
                    mask: Mask::default(),
                    look: of_json::<layers::LookRecord>(json!({})).checked().unwrap(),
                    unreadable: None,
                };
                let overlays = b.engine.overlays();
                let drawn = crate::runtime::overlays::Overlay::new(two_regions(), start).unwrap();
                assert!(overlays.set(overlays.epoch(), d, vec![drawn]));
                assert!(b.offered().is_some(), "while it is drawn");
                assert!(overlays.set(overlays.epoch(), d, Vec::new()));
            }),
            ("a rule drawn over, still there", false, |b, d| {
                let start = LayerStart {
                    id: "rule".into(),
                    start: EffectStart {
                        effect_id: "user:Paint".into(),
                        js: crate::runtime::compile(PAINT).unwrap().js,
                        params: r#"{"r":250}"#.into(),
                        bindings: Bindings::new(),
                    },
                    mask: Mask::default(),
                    look: look(json!({})),
                    unreadable: None,
                };
                let overlays = b.engine.overlays();
                let drawn = crate::runtime::overlays::Overlay::new(two_regions(), start).unwrap();
                assert!(overlays.set(overlays.epoch(), d, vec![drawn]));
            }),
            ("a scene refused", false, |b, d| {
                let layout = two_regions();
                let aim = Aim {
                    device: d,
                    layout,
                    target: layout.region("b"),
                };
                b.apply("Absent", &aim).unwrap_err();
            }),
        ];
        for (event, ends, happens) in events {
            let bench = Bench::new();
            calm(&bench);
            bench.change(|s| {
                s.saved_masks = of_json(json!([{ "id": "k1", "name": "Mine", "keys": ["1e"] }]));
                s.set_split(vid, pid, Some(&["a", "b"]));
            });
            bench.light(
                &on(layout, "b"),
                "user:Other",
                json!({ "r": 30 }),
                json!([]),
            );
            let undoable = bench.apply("Calm", &aim).unwrap();
            happens(&bench, aim.device);
            let before = bench.settings();
            if *ends {
                let answer = bench.undo(undoable.application);
                let refused = answer.expect_err(event).code;
                assert_eq!(refused, "sceneUndoOver", "{event}");
                assert_eq!(bench.settings(), before, "{event}");
                assert_eq!(bench.offered(), None, "{event}");
            } else {
                assert!(bench.offered().is_some(), "{event}");
                bench.undo(undoable.application).expect(event);
                if event.ends_with("still there") {
                    // A frame of the lighting given back, not the last before it.
                    let sent = bench.lights.received.load(Ordering::Relaxed);
                    wait_for("new frames", || {
                        bench.lights.received.load(Ordering::Relaxed) >= sent + 3
                    });
                    bench.until_red(0, 250);
                }
            }
            bench.engine.stop_all();
        }
    }

    #[test]
    fn a_scene_changed_since_its_preview_is_applied_as_it_is() {
        let bench = Bench::new();
        let aim = whole(deathstalker());
        calm(&bench);
        bench.preview("Calm", &aim);
        let mut changed = scene("Calm", "user:Other", json!([]));
        changed["values"] = json!({ "r": 77 });
        bench.write_scenes(json!([changed]));
        bench.apply("Calm", &aim).unwrap();
        bench.until_red(0, 77);
        assert!(specs(&bench.settings(), &aim).is_empty());
        bench.engine.stop_all();
    }

    #[test]
    fn only_the_last_application_can_be_undone() {
        let bench = Bench::new();
        calm(&bench);
        assert_eq!(code(bench.undo(0)), "sceneUndoOver");
        let (one, two) = (whole(deathstalker()), whole(m18()));
        for next in [&one, &two] {
            let first = bench.apply("Calm", &one).unwrap();
            let second = bench.apply("Calm", next).unwrap();
            let before = bench.settings();
            assert_eq!(code(bench.undo(first.application)), "sceneUndoOver");
            assert_eq!(bench.settings(), before);
            bench.undo(second.application).unwrap();
        }
        bench.engine.stop_all();
    }

    // ------------------------------------------------------------ refusals and regions

    #[test]
    fn a_scene_the_disk_refuses_changes_nothing() {
        let bench = Bench::new();
        calm(&bench);
        let aim = whole(deathstalker());
        bench.light(&aim, "user:Other", json!({ "r": 3 }), json!([]));
        let first = bench.apply("Calm", &aim).unwrap();
        let changes = bench.engine.changes(aim.device);
        {
            let _full = bench.read_only();
            bench.apply("Calm", &aim).unwrap_err();
        }
        assert_eq!(bench.engine.changes(aim.device), changes);
        assert_eq!(bench.offered(), Some(first.clone()));
        bench.undo(first.application).unwrap();
        bench.until_red(0, 3);
        bench.engine.stop_all();
    }

    #[test]
    fn a_region_s_scene_leaves_the_others_theirs() {
        let bench = Bench::new();
        let layout = r5();
        let DeviceRef { vid, pid } = DeviceRef::of(layout);
        let mut calm = scene("Calm", "user:Paint", json!([]));
        calm["values"] = json!({ "r": 200, "g": 0 });
        bench.write_scenes(json!([calm]));
        bench.change(|s| {
            s.set_active_effect(vid, pid, Some("user:Other"));
            s.set_split(vid, pid, Some(&["keyboard", "lid", "base", "power"]))
        });
        bench.light(
            &on(layout, "keyboard"),
            "user:Other",
            json!({ "r": 40 }),
            json!([]),
        );
        bench.effect_that_fails();
        bench.light(&on(layout, "base"), "user:Fails", json!({}), json!([]));
        let before = bench.settings();

        let lid = on(layout, "lid");
        let undoable = bench.apply("Calm", &lid).unwrap();
        // Light 0 is the lid's, 4 the keyboard's, 8 the base's.
        bench.until_red(0, 200);
        bench.until_red(4, 40);
        bench.until_red(8, 0);
        let after = bench.settings();
        for other in ["keyboard", "base", "power"] {
            let other = on(layout, other);
            assert_eq!(kept_there(&after, &other), kept_there(&before, &other));
        }
        assert_eq!(
            after.active_effect(vid, pid),
            before.active_effect(vid, pid)
        );
        let regions = bench.status(&lid).unwrap().regions.unwrap();
        let running: Vec<_> = regions
            .iter()
            .map(|r| (r.region.as_str(), r.running))
            .collect();
        assert_eq!(
            running,
            [
                ("keyboard", true),
                ("lid", true),
                ("base", false),
                ("power", true)
            ]
        );
        bench.undo(undoable.application).unwrap();
        bench.until_red(0, 10);
        bench.until_red(4, 40);
        bench.engine.stop_all();
    }

    #[test]
    fn a_switched_off_output_stays_off() {
        let bench = Bench::new();
        calm(&bench);
        let layout = two_regions();
        let DeviceRef { vid, pid } = DeviceRef::of(layout);
        bench.change(|s| s.set_split(vid, pid, Some(&["a", "b"])));
        let aim = on(layout, "a");
        bench.apply("Calm", &aim).unwrap();
        bench.until_red(usize::from(layout.keys[0].index), 200);
        bench.engine.set_to_keyboard(aim.device, false);
        let undoable = {
            // The loop that ran sends nothing more.
            std::thread::sleep(Duration::from_millis(100));
            let sent = bench.lights.received.load(Ordering::Relaxed);
            let undoable = bench.apply("Calm", &aim).unwrap();
            // Long enough for several frames.
            std::thread::sleep(Duration::from_millis(200));
            assert_eq!(bench.lights.received.load(Ordering::Relaxed), sent);
            undoable
        };
        let sent = bench.lights.received.load(Ordering::Relaxed);
        bench.undo(undoable.application).unwrap();
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(bench.lights.received.load(Ordering::Relaxed), sent);
        assert!(!bench.status(&aim).unwrap().to_keyboard);
        bench.engine.stop_all();
    }

    #[test]
    fn a_base_that_does_not_load_interrupts_nothing() {
        for region in [None, Some("a")] {
            let bench = Bench::new();
            bench.effect_that_fails();
            let layout = two_regions();
            let aim = Aim {
                target: region.and_then(|r| layout.region(r)),
                ..whole(layout)
            };
            if region.is_some() {
                let DeviceRef { vid, pid } = aim.device;
                bench.change(|s| s.set_split(vid, pid, Some(&["a", "b"])));
            }
            calm(&bench);
            bench.apply("Calm", &aim).unwrap();
            let changes = bench.engine.changes(aim.device);
            bench.write_scenes(json!([scene("Bad", "user:Fails", json!([]))]));
            bench.apply("Bad", &aim).unwrap_err();
            // The loop that ran runs on: it was neither ended nor replaced.
            assert_eq!(bench.engine.changes(aim.device), changes);
            bench.engine.stop_all();
        }
    }

    // ------------------------------------------------------------ renamed effects

    #[test]
    fn a_scene_can_be_applied_again_once_its_effect_is_back() {
        let bench = Bench::new();
        calm(&bench);
        let aim = whole(deathstalker());
        std::fs::remove_file(bench.file("Paint")).unwrap();
        let before = bench.settings().scenes;
        bench.change(|s| s.forget_effect("user:Paint"));
        assert_eq!(bench.settings().scenes, before);
        assert_eq!(code(bench.apply("Calm", &aim)), "sceneEffectMissing");
        bench.effect("Paint", PAINT);
        bench.apply("Calm", &aim).unwrap();
        bench.engine.stop_all();
    }

    // ------------------------------------------------------------ files

    /// The file of a scene, as [`files`] writes it.
    fn in_file(scene: &Value) -> String {
        json!({ "candeo": "scene", "version": 1, "scene": scene }).to_string()
    }

    impl Bench {
        fn import(&self, text: &str) -> CmdResult<files::ImportedScene> {
            files::import(&self.store, &self.memory, text, &[])
        }

        /// What *Export…* does, in a folder of the bench.
        fn export(&self, name: &str) -> CmdResult<String> {
            let (name, text) = files::exported(&self.settings(), name)?;
            files::write_new(&self.downloads(), &name, &text, |file, bytes| {
                file.write_all(bytes)
            })
        }

        fn downloads(&self) -> std::path::PathBuf {
            let folder = self.folder.path().join("downloads");
            std::fs::create_dir_all(&folder).unwrap();
            folder
        }

        /// The names in the folder scenes are exported to.
        fn exported(&self) -> Vec<String> {
            let mut names: Vec<_> = files(&self.downloads())
                .iter()
                .map(|f| f.file_name().unwrap().to_str().unwrap().to_owned())
                .collect();
            names.sort();
            names
        }
    }

    /// What the share button does: the lighting of its target in a new file,
    /// the layers left out said, the gallery and the files there untouched.
    #[test]
    fn a_lighting_is_exported_without_saving_it() {
        let bench = Bench::new();
        let aim = whole(deathstalker());
        let DeviceRef { vid, pid } = aim.device;
        bench.write_scenes(json!([scene("Paint", "user:Other", json!([]))]));
        bench.change(|s| {
            s.saved_masks = of_json(json!([{ "id": "k1", "name": "Mine", "keys": ["1e"] }]))
        });
        let layers = json!([
            { "id": "l1", "effect": "user:Other", "values": { "r": 9 }, "mask": { "saved": "k1" } },
            { "id": "l2", "effect": "user:Other", "blend": "later" }
        ]);
        bench.light(&aim, "user:Paint", json!({ "r": 200 }), layers);
        let before = bench.settings();
        let share = |aim: &Aim| files::export_kept(&bench.store, aim, &bench.downloads());
        let held = |file: &str| {
            let text = std::fs::read_to_string(bench.downloads().join(file)).unwrap();
            serde_json::from_str::<Value>(&text).unwrap()
        };

        let first = share(&aim).unwrap();
        assert_eq!(
            (first.name.as_str(), first.file.as_str()),
            ("Paint", "Paint.candeo.json")
        );
        let expected = json!({ "candeo": "scene", "version": 1, "scene": {
            "name": "Paint", "vid": vid, "pid": pid, "effect": "user:Paint",
            "values": { "r": 200, "g": 20 },
            "layers": [{ "effect": "user:Other", "values": { "r": 9, "g": 20 },
                "mask": { "keys": ["1e"] } }]
        } });
        assert_eq!(held("Paint.candeo.json"), expected);
        let codes: Vec<_> = first
            .left_out
            .iter()
            .map(|r| (r.place, r.reason.code))
            .collect();
        assert_eq!(codes, [(2, "layerBlendUnknown")]);

        // The same again: another file, and the first as it was.
        bench.light(&aim, "user:Paint", json!({ "r": 1 }), json!([]));
        assert_eq!(share(&aim).unwrap().file, "Paint (2).candeo.json");
        assert_eq!(held("Paint.candeo.json"), expected);
        assert_eq!(held("Paint (2).candeo.json")["scene"]["values"]["r"], 1);
        assert_eq!(bench.settings().scenes, before.scenes);

        // An effect missing refuses the whole, as saving does.
        let gone = json!([{ "id": "l1", "effect": "user:Gone" }]);
        bench.light(&aim, "user:Paint", json!({}), gone);
        assert_eq!(code(share(&aim)), "sceneEffectMissing");
        let bare = Bench::new();
        let refused = files::export_kept(&bare.store, &aim, &bare.downloads());
        assert_eq!(code(refused), "sceneNoBase");
        assert_eq!(bench.exported().len(), 2);
    }

    #[test]
    fn an_exported_region_is_its_own_lighting() {
        let bench = Bench::new();
        let (a, b) = (on(two_regions(), "a"), on(two_regions(), "b"));
        let DeviceRef { vid, pid } = a.device;
        bench.change(|s| s.set_split(vid, pid, Some(&["a", "b"])));
        bench.light(&a, "user:Paint", json!({ "r": 1 }), json!([]));
        bench.light(&b, "user:Other", json!({ "r": 2 }), json!([]));
        for (aim, name, r) in [(&a, "Paint", 1), (&b, "Other", 2)] {
            let shared = files::export_kept(&bench.store, aim, &bench.downloads()).unwrap();
            assert_eq!(shared.name, name);
            let text = std::fs::read_to_string(bench.downloads().join(shared.file)).unwrap();
            let file: Value = serde_json::from_str(&text).unwrap();
            assert_eq!(file["scene"]["values"]["r"], r);
        }
    }

    /// A name that counts more than 64 UTF-16 units is no longer than the limit.
    #[test]
    fn an_exported_lighting_bears_the_whole_name_of_its_effect() {
        let bench = Bench::new();
        let aim = whole(deathstalker());
        let name = format!("{}Wave", "🌈".repeat(34));
        bench.effect(&name, PAINT);
        bench.light(&aim, &format!("user:{name}"), json!({}), json!([]));
        let shared = files::export_kept(&bench.store, &aim, &bench.downloads()).unwrap();
        assert_eq!(shared.name, name);
        assert_eq!(shared.file, format!("{name}.candeo.json"));
    }

    /// Every field a scene's file can hold.
    fn full(name: &str) -> Value {
        json!({ "name": name, "vid": 5426, "pid": 658, "effect": "user:Paint",
            "values": { "r": 1.5, "on": true, "text": "Été 🌊", "tint": { "r": 1, "g": 2, "b": 3 } },
            "bindings": { "g": "signal:status" },
            "layers": [
                { "effect": "user:Other", "values": { "r": 9 }, "bindings": { "g": "signal:cpu" },
                    "mask": { "group": "wasd", "keys": ["01", "e01d"], "lights": [3, 4], "region": "lid" },
                    "blend": "multiply", "opacity": 40,
                    "follows": { "source": "signal:load", "floor": 35 } },
                { "effect": "user:Other", "values": { "r": 8 } } ] })
    }

    #[test]
    fn a_scene_given_as_a_file_comes_back_the_same() {
        let bench = Bench::new();
        bench.write_scenes(json!([full("Calm")]));
        assert_eq!(bench.export("calm").unwrap(), "Calm.candeo.json");
        let text = std::fs::read_to_string(bench.downloads().join("Calm.candeo.json")).unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&text).unwrap(),
            json!({ "candeo": "scene", "version": 1, "scene": full("Calm") })
        );

        let other = Bench::new();
        assert_eq!(other.import(&text).unwrap().name, "Calm");
        assert_eq!(other.settings().scenes, [full("Calm")]);

        // What is empty is not written.
        bench.write_scenes(json!([
            { "name": "Bare", "vid": 1, "pid": 2, "effect": "user:Paint", "values": {} }
        ]));
        bench.export("Bare").unwrap();
        let text = std::fs::read_to_string(bench.downloads().join("Bare.candeo.json")).unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&text).unwrap()["scene"],
            json!({ "name": "Bare", "vid": 1, "pid": 2, "effect": "user:Paint" })
        );
    }

    #[test]
    fn a_scene_with_what_this_version_does_not_know_is_not_exported() {
        let bench = Bench::new();
        for (at, field) in [
            ("", "later"),
            ("/layers/0", "later"),
            ("/layers/0/mask", "later"),
            ("/layers/0/mask", "saved"),
            ("/layers/0/follows", "later"),
        ] {
            for value in ["x".into(), Value::Null] {
                let mut scene = full("Calm");
                scene.pointer_mut(at).unwrap()[field] = value;
                bench.write_scenes(json!([scene]));
                assert_eq!(
                    code(bench.export("Calm")),
                    "sceneFileUnknown",
                    "{at} {field}"
                );
            }
        }
        assert!(bench.exported().is_empty());
    }

    #[test]
    fn an_imported_scene_takes_the_first_free_name_when_it_is_added() {
        let bench = Bench::new();
        let of = |name: &str| scene(name, "user:Paint", json!([]));
        bench.write_scenes(json!([of("Calm"), of("Last")]));
        let file = in_file(&of("calm"));
        let review = files::review(&bench.store, &file).unwrap();
        assert_eq!(review.name, "calm");
        assert_eq!(review.renamed.as_deref(), Some("calm (2)"));
        bench.write_scenes(json!([of("Calm"), of("Last"), of("Calm (2)")]));
        let added = bench.import(&file).unwrap();
        assert_eq!(added.name, "calm (3)");
        let listed: Vec<_> = added.scenes.into_iter().map(|s| s.name).collect();
        assert_eq!(listed, ["Calm", "Last", "Calm (2)", "calm (3)"]);
        assert_eq!(
            bench.settings().scenes,
            [
                of("Calm"),
                of("Last"),
                of("Calm (2)"),
                json!({ "name": "calm (3)", "vid": 5426, "pid": 658, "effect": "user:Paint", "values": {} }),
            ]
        );
        let free = files::review(&bench.store, &in_file(&of("New"))).unwrap();
        assert_eq!(free.renamed, None);

        let blanks = in_file(&of("  New\t"));
        let review = files::review(&bench.store, &blanks).unwrap();
        assert_eq!((review.name.as_str(), review.renamed), ("New", None));
        assert_eq!(bench.import(&blanks).unwrap().name, "New");
        assert_eq!(names(&bench.settings())[4], "New");

        // The cut falls on the dot.
        let long = format!("{}.{}", "a".repeat(59), "b".repeat(4));
        bench.write_scenes(json!([of(&long)]));
        let added = bench.import(&in_file(&of(&long))).unwrap();
        assert_eq!(added.name, format!("{} (2)", "a".repeat(59)));
        assert_eq!(names(&bench.settings()), [long, added.name]);
    }

    #[test]
    fn a_file_says_which_effects_are_not_there_and_keeps_them() {
        let bench = Bench::new();
        let same = EffectKey::shipped("Same");
        let shipped = crate::shipped::Shipped {
            name: "Same",
            former_id: None,
            source: PAINT,
        };
        bench.store.seed_shipped(&[shipped]).unwrap();
        let listed = bench.store.list_effects().unwrap();
        let hash = listed.into_iter().find(|e| e.id == "shipped:Same");
        let hash = hash.unwrap().hash.unwrap();
        bench.store.compile_effect(&same, &hash).unwrap();
        bench.source("Fresh", PAINT);
        let kept = json!([{ "effect": "user:Same" }, { "effect": "user:Fresh" },
            { "effect": "user:Other" }, { "effect": "shipped:Same" }]);
        let mut brought = scene("Calm", "user:Gone", kept);
        brought["values"] = json!({});
        // A file another program holds: no other system refuses a read so.
        #[cfg(windows)]
        let _held = {
            use std::os::windows::fs::OpenOptionsExt;
            let mut alone = std::fs::OpenOptions::new();
            let alone = alone.read(true).share_mode(0);
            alone.open(bench.file("Other")).unwrap()
        };
        let review = files::review(&bench.store, &in_file(&brought)).unwrap();
        let said = |row: &LayerRow| (row.effect.clone(), row.reason.as_ref().map(|r| r.code));
        let row = |effect: &str, reason| (effect.to_owned(), reason);
        assert_eq!(
            said(&review.base),
            row("user:Gone", Some("sceneEffectMissing"))
        );
        let held = cfg!(windows).then_some("sceneEffectUnreadable");
        assert_eq!(
            review
                .layers
                .iter()
                .map(|l| said(&l.row))
                .collect::<Vec<_>>(),
            [
                row("user:Same", Some("sceneEffectMissing")),
                row("user:Fresh", Some("sceneEffectNotReady")),
                row("user:Other", held),
                row("shipped:Same", None),
            ]
        );
        bench.import(&in_file(&brought)).unwrap();
        assert_eq!(bench.settings().scenes, [brought]);
    }

    #[test]
    fn settings_that_cannot_be_read_call_no_effect_missing() {
        let bench = Bench::new();
        let file = bench.folder.path().join("config").join("settings.json");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, "{").unwrap();
        let brought = in_file(&scene("Calm", "shipped:Rain", json!([])));
        let review = files::review(&bench.store, &brought);
        assert_eq!(code(review), "settingsUnreadable");
    }

    #[test]
    fn a_file_name_is_valid_everywhere_and_replaces_nothing() {
        let bench = Bench::new();
        let waves = "🌊".repeat(64);
        // 242 bytes hold 60 of the 64.
        let cut = format!("{}.candeo.json", "🌊".repeat(60));
        for (name, file) in [
            ("CON", "Candeo CON.candeo.json"),
            ("CON.notes", "Candeo CON.notes.candeo.json"),
            ("COM¹", "Candeo COM¹.candeo.json"),
            ("COM²", "Candeo COM².candeo.json"),
            ("COM³", "Candeo COM³.candeo.json"),
            ("LPT¹", "Candeo LPT¹.candeo.json"),
            ("LPT²", "Candeo LPT².candeo.json"),
            ("LPT³", "Candeo LPT³.candeo.json"),
            ("a/b: c?", "a_b_ c_.candeo.json"),
            ("Calm.", "Calm.candeo.json"),
            ("..", "Candeo.candeo.json"),
            (&waves, &cut),
        ] {
            let kept = scene(name, "user:Paint", json!([]));
            bench.write_scenes(json!([kept]));
            assert_eq!(bench.export(name).unwrap(), file);
            let text = std::fs::read_to_string(bench.downloads().join(file)).unwrap();
            let written: Value = serde_json::from_str(&text).unwrap();
            assert_eq!(written["scene"]["name"], name);
            assert_eq!(bench.settings().scenes, [kept]);
        }

        // The long one again, twice: its number needs room too.
        bench.write_scenes(json!([scene(&waves, "user:Paint", json!([]))]));
        let numbered = |n: u32| format!("{} ({n}).candeo.json", "🌊".repeat(59));
        for there in [&cut, &numbered(2)] {
            std::fs::write(bench.downloads().join(there), there).unwrap();
        }
        assert_eq!(bench.export(&waves).unwrap(), numbered(3));
        let third = std::fs::read_to_string(bench.downloads().join(numbered(3))).unwrap();
        let third: Value = serde_json::from_str(&third).unwrap();
        assert_eq!(third["scene"]["name"], waves);
        assert_eq!(
            bench.settings().scenes,
            [scene(&waves, "user:Paint", json!([]))]
        );
        for there in [&cut, &numbered(2)] {
            let kept = std::fs::read_to_string(bench.downloads().join(there)).unwrap();
            assert_eq!(&kept, there);
        }
    }

    #[test]
    fn a_file_half_written_is_removed_alone() {
        let bench = Bench::new();
        std::fs::write(bench.downloads().join("Calm.candeo.json"), "there").unwrap();
        let written = files::write_new(&bench.downloads(), "Calm", "text", |file, bytes| {
            file.write_all(&bytes[..2])?;
            Err(std::io::Error::other("full"))
        });
        assert_eq!(code(written), "sceneFileNotWritten");
        assert_eq!(bench.exported(), ["Calm.candeo.json"]);
        let kept = std::fs::read_to_string(bench.downloads().join("Calm.candeo.json")).unwrap();
        assert_eq!(kept, "there");
        let nowhere = bench.folder.path().join("nowhere");
        let refused = files::write_new(&nowhere, "Calm", "text", |_, _| Ok(()));
        assert_eq!(code(refused), "sceneFileNotWritten");
        assert!(!nowhere.exists());
    }

    #[test]
    fn an_import_ends_the_undo_of_a_deletion_and_a_refusal_does_not() {
        let bench = Bench::new();
        let of = |name: &str| scene(name, "user:Paint", json!([]));
        bench.write_scenes(json!([of("A"), of("B")]));
        let gone = bench.stage(|s| s.delete("A")).unwrap();
        bench.import("{}").unwrap_err();
        bench.stage(|s| s.restore(gone.deletion)).unwrap();

        let gone = bench.stage(|s| s.delete("A")).unwrap();
        bench.import(&in_file(&of("C"))).unwrap();
        // The list as the deletion left it: only what the import did can refuse.
        bench.write_scenes(json!([of("B")]));
        let late = bench.stage(|s| s.restore(gone.deletion));
        assert_eq!(code(late), "sceneRestoreOver");
    }

    /// What the reader of `settings.json` takes for something else than a key.
    const RAW: &str = "$serde_json::private::RawValue";

    #[test]
    fn a_file_that_is_not_a_scene_is_refused() {
        let bench = Bench::new();
        bench.write_scenes(json!([scene("Kept", "user:Paint", json!([]))]));
        bench.change(|s| s.preferences.automations_paused = true);
        let before = bench.everything();
        let whole_file = json!({ "candeo": "scene", "version": 1, "scene": full("Calm") });
        let with = |at: &str, field: &str, value: Value| {
            let mut file = whole_file.clone();
            file.pointer_mut(at).unwrap()[field] = value;
            file.to_string()
        };
        let without = |at: &str, field: &str| {
            let mut file = whole_file.clone();
            let object = file.pointer_mut(at).unwrap().as_object_mut().unwrap();
            object.remove(field).unwrap();
            file.to_string()
        };
        let twice = |once: &str, again: &str| {
            let text = whole_file.to_string();
            assert_eq!(text.matches(once).count(), 1, "{once}");
            text.replace(once, &format!("{again},{once}"))
        };
        let layer = "/scene/layers/0";
        let mask = "/scene/layers/0/mask";
        let many = vec![json!({ "effect": "user:Paint" }); MAX_LAYERS + 1];
        let refused = [
            "Calm".to_owned(),
            "[]".to_owned(),
            json!(["scene", 2]).to_string(),
            without("", "candeo"),
            with("", "candeo", "preset".into()),
            json!({ "candeo": "preset", "version": 2 }).to_string(),
            without("", "version"),
            with("", "version", 0.into()),
            with("", "version", 1.0.into()),
            with("", "version", "1".into()),
            without("", "scene"),
            with("", "later", 1.into()),
            with("", "later", Value::Null),
            with("/scene", "vid", "5426".into()),
            without("/scene", "name"),
            with("/scene", "name", "  ".into()),
            without("/scene", "effect"),
            with("/scene", "effect", "".into()),
            with("/scene", "later", 1.into()),
            with("/scene", "later", Value::Null),
            with("/scene", "bindings", json!({ "g": 1 })),
            with("/scene", "layers", many.into()),
            without(layer, "effect"),
            with(layer, "effect", "".into()),
            with(layer, "later", 1.into()),
            with(layer, "later", Value::Null),
            with(layer, "bindings", json!({ "g": 1 })),
            with(mask, "later", 1.into()),
            with(mask, "later", Value::Null),
            with(mask, "saved", "m1".into()),
            with(mask, "saved", Value::Null),
            with("/scene/layers/0/follows", "later", 1.into()),
            with("/scene/layers/0/follows", "later", Value::Null),
            with("/scene/values", "list", json!([1])),
            with("/scene/values", "deep", json!({ "r": { "r": 1 } })),
            with("/scene/values", "tint", json!({ "r": 1, "g": 2 })),
            with(
                "/scene/values",
                "tint",
                json!({ "r": 1, "g": 2, "b": 3, "a": 4 }),
            ),
            with("/scene/values", "tint", json!({ "r": 1, "g": 2, "b": "3" })),
            with(layer, "values", json!({ "deep": { "a": {} } })),
            with("/scene/values", "tint", Value::Null),
            with(layer, "values", json!({ "tint": null })),
            with(layer, "values", json!({ "list": [1] })),
            // Read back from `settings.json`, it would not be a key.
            with("/scene", "values", json!({ RAW: true })),
            with("/scene", "bindings", json!({ RAW: "signal:a" })),
            with(layer, "values", json!({ RAW: true })),
            // Of a newer version, if they could be read.
            twice("\"version\":1", "\"version\":2").replace("\"version\":1", "\"version\":2"),
            with("", "version", 2.into()).replace(
                "\"candeo\":\"scene\"",
                "\"candeo\":\"scene\",\"candeo\":\"scene\"",
            ),
            with("", "version", 2.into())
                .trim_end_matches('}')
                .to_owned(),
            format!(
                r#"{{"candeo":"scene","version":2,"scene":{}{}}}"#,
                "[".repeat(200),
                "]".repeat(200)
            ),
            twice("\"version\":1", "\"version\":1"),
            twice("\"candeo\":\"scene\"", "\"candeo\":\"scene\""),
            twice("\"vid\":5426", "\"vid\":5426"),
            twice("\"effect\":\"user:Paint\"", "\"effect\":\"user:Other\""),
            twice("\"on\":true", "\"on\":false"),
            twice("\"group\":\"wasd\"", "\"group\":\"arrows\""),
            twice("\"g\":\"signal:status\"", "\"g\":\"signal:a\""),
            twice("\"g\":\"signal:cpu\"", "\"g\":\"signal:a\""),
            twice("\"r\":9", "\"r\":1"),
            whole_file.to_string().replacen(
                "\"effect\":\"user:Other\"",
                "\"effect\":\"user:A\",\"effect\":\"user:Other\"",
                1,
            ),
            twice("\"b\":3", "\"b\":1"),
            twice("\"floor\":35", "\"floor\":1"),
            twice("\"scene\":{", "\"scene\":null").replace("\"scene\":{,", ""),
        ];
        for text in refused {
            assert_eq!(code(bench.import(&text)), "sceneFileInvalid", "{text}");
            let review = files::review(&bench.store, &text);
            assert_eq!(code(review), "sceneFileInvalid", "{text}");
        }
        // Before anything else is looked at.
        for newer in [
            json!({ "candeo": "scene", "version": 2, "scene": [1] }).to_string(),
            with("", "version", 2.into()),
            with("", "version", u64::MAX.into()),
            json!({ "candeo": "scene", "version": 2, "made": "later", "scene": {} }).to_string(),
            r#"{"candeo":"scene","version":2,"a":1,"a":2}"#.to_owned(),
        ] {
            assert_eq!(code(bench.import(&newer)), "sceneFileNewer");
        }
        assert_eq!(bench.everything(), before);

        // Absent, in other words.
        let empty = json!({ "name": "Empty", "vid": 1, "pid": 2, "effect": "user:Paint",
            "values": null, "bindings": {}, "layers": [{ "effect": "user:Paint",
                "values": {}, "bindings": null, "mask": null, "blend": null,
                "opacity": null, "follows": { "source": "signal:a", "floor": null } }] });
        bench.import(&in_file(&empty)).unwrap();
        assert_eq!(
            bench.settings().scenes[1],
            json!({ "name": "Empty", "vid": 1, "pid": 2, "effect": "user:Paint", "values": {},
                "layers": [{ "effect": "user:Paint",
                    "follows": { "source": "signal:a", "floor": 20 } }] })
        );

        let none = json!({ "name": "None", "vid": 1, "pid": 2, "effect": "user:Paint",
            "values": {}, "layers": [] });
        let nulls = json!({ "name": "None", "vid": 1, "pid": 2, "effect": "user:Paint",
            "bindings": null, "layers": null });
        assert_eq!(
            files::review(&bench.store, &in_file(&nulls)).unwrap().name,
            "None"
        );
        bench.import(&in_file(&none)).unwrap();
        let mut plain = none.clone();
        plain.as_object_mut().unwrap().remove("layers");
        assert_eq!(bench.settings().scenes[2], plain);
        let masked = json!({ "name": "Masked", "vid": 1, "pid": 2, "effect": "user:Paint",
            "values": {}, "layers": [{ "effect": "user:Paint",
                "values": null, "bindings": {}, "follows": null,
                "mask": { "group": "wasd", "keys": [], "lights": [] } }] });
        bench.import(&in_file(&masked)).unwrap();
        assert_eq!(
            bench.settings().scenes[3]["layers"][0]["mask"],
            json!({ "group": "wasd" })
        );
        for mask in [
            json!({ "group": null, "keys": ["11"], "lights": null, "region": null }),
            json!({ "group": "wasd", "keys": null }),
        ] {
            files::review(&bench.store, &with(layer, "mask", mask)).unwrap();
        }

        // As many layers as a target can have.
        let most = vec![json!({ "effect": "user:Paint" }); MAX_LAYERS];
        bench
            .import(&with("/scene", "layers", most.into()))
            .unwrap();
        let kept = &bench.settings().scenes[4]["layers"];
        assert_eq!(kept.as_array().unwrap().len(), 7);
    }

    #[test]
    fn a_value_no_layer_can_run_with_is_said_then_corrected_or_left_out() {
        let bench = Bench::new();
        bench.effect("Paint", PAINT);
        let wrong = |fields: Value| {
            let mut layer = json!({ "effect": "user:Paint", "values": {} });
            layer
                .as_object_mut()
                .unwrap()
                .extend(fields.as_object().unwrap().clone());
            layer
        };
        let of = |layers: Value| {
            let mut scene = scene("Calm", "user:Paint", layers);
            scene["values"] = json!({});
            scene
        };
        let brought = of(json!([
            wrong(json!({ "opacity": 300, "blend": "later" })),
            wrong(json!({ "opacity": -1, "follows": { "source": "moon", "floor": 300 } })),
            wrong(json!({ "opacity": 100, "blend": "add",
                "follows": { "source": "signal:a", "floor": 101 } })),
            wrong(json!({ "opacity": 0, "blend": "multiply",
                "follows": { "source": "signal:a", "floor": 100 } })),
        ]));
        let file = in_file(&brought);

        let review = files::review(&bench.store, &file).unwrap();
        assert_eq!(
            serde_json::to_value(&review.layers).unwrap(),
            json!([
                { "effect": "user:Paint", "repairs": [
                    { "field": "opacity", "found": "300", "set": 100 },
                    { "field": "blend", "found": "later" },
                ] },
                { "effect": "user:Paint", "repairs": [
                    { "field": "opacity", "found": "-1", "set": 0 },
                    { "field": "follows", "found": "moon" },
                ] },
                { "effect": "user:Paint", "repairs": [
                    { "field": "floor", "found": "101", "set": 100 },
                ] },
                { "effect": "user:Paint" },
            ])
        );
        assert!(bench.settings().scenes.is_empty());

        let corrected = [
            json!({ "effect": "user:Paint", "opacity": 100 }),
            json!({ "effect": "user:Paint", "opacity": 0 }),
            json!({ "effect": "user:Paint", "opacity": 100, "blend": "add",
                "follows": { "source": "signal:a", "floor": 100 } }),
            json!({ "effect": "user:Paint", "opacity": 0, "blend": "multiply",
                "follows": { "source": "signal:a", "floor": 100 } }),
        ];
        bench.import(&file).unwrap();
        assert_eq!(bench.settings().scenes[0]["layers"], json!(corrected));
        // Every layer runs: none is left inactive after the import.
        let aim = whole(deathstalker());
        let shown = bench.preview("Calm", &aim);
        assert_eq!(reasons(&shown), [None; 4]);
        for layer in &shown.layers {
            assert!(layer.id.is_some() && layer.error.is_none());
        }
        bench.engine.stop_all();

        files::import(&bench.store, &bench.memory, &file, &[1, 3]).unwrap();
        assert_eq!(
            bench.settings().scenes[1]["layers"],
            json!([corrected[1], corrected[3]])
        );

        // Of another type, it is not a value to correct.
        for fields in [
            json!({ "opacity": "300" }),
            json!({ "opacity": 300.5 }),
            json!({ "blend": 1 }),
            json!({ "follows": { "source": 1 } }),
            json!({ "follows": { "source": "signal:a", "floor": "300" } }),
            json!({ "follows": { "source": "signal:a", "floor": 101.5 } }),
            json!({ "opacity": 300, "later": 1 }),
            json!({ "follows": { "source": "moon", "later": 1 } }),
            json!({ "follows": { "source": "moon", "floor": "300" } }),
        ] {
            let text = in_file(&of(json!([wrong(fields)])));
            let review = files::review(&bench.store, &text);
            assert_eq!(code(review), "sceneFileInvalid", "{text}");
            assert_eq!(code(bench.import(&text)), "sceneFileInvalid", "{text}");
        }
        assert_eq!(bench.settings().scenes.len(), 2);

        // Without any of its layers, the effect is still a lighting.
        files::import(&bench.store, &bench.memory, &file, &[1, 2, 3, 4]).unwrap();
        let bare = &bench.settings().scenes[2];
        assert_eq!(bare["effect"], "user:Paint");
        assert_eq!(bare.get("layers"), None);
    }

    #[test]
    fn only_what_no_layer_can_run_with_is_corrected() {
        let bench = Bench::new();
        bench.effect("Paint", PAINT);
        let follow = |source: &str| json!({ "follows": { "source": source, "floor": 0 } });
        // What a layer holds, what is said of it, and what is kept.
        let cases = [
            (
                json!({ "opacity": 101, "values": { "r": 9 }, "mask": { "group": "wasd" } }),
                json!({ "field": "opacity", "found": "101", "set": 100 }),
                json!({ "opacity": 100, "values": { "r": 9 }, "mask": { "group": "wasd" } }),
            ),
            (
                json!({ "opacity": 9_223_372_036_854_775_808_u64 }),
                json!({ "field": "opacity", "found": "9223372036854775808", "set": 100 }),
                json!({ "opacity": 100 }),
            ),
            (
                json!({ "follows": { "source": "signal:a", "floor": -1 } }),
                json!({ "field": "floor", "found": "-1", "set": 0 }),
                follow("signal:a"),
            ),
            (
                json!({ "follows": { "source": "moon" } }),
                json!({ "field": "follows", "found": "moon" }),
                json!({}),
            ),
            (
                json!({ "blend": "cover" }),
                Value::Null,
                json!({ "blend": "cover" }),
            ),
            (
                json!({ "blend": "screen" }),
                Value::Null,
                json!({ "blend": "screen" }),
            ),
            (follow("sound:bass"), Value::Null, follow("sound:bass")),
            (follow("system:cpu"), Value::Null, follow("system:cpu")),
        ];
        for (n, (held, said, kept)) in cases.into_iter().enumerate() {
            let named = |mut fields: Value, effect: &str| {
                fields["effect"] = effect.into();
                fields
            };
            let file = in_file(&scene(
                "Calm",
                "user:Paint",
                json!([named(held, "user:Gone")]),
            ));
            let review = files::review(&bench.store, &file).unwrap();
            let layer = serde_json::to_value(&review.layers[0]).unwrap();
            // What is wrong with its effect is said as well.
            assert_eq!(layer["reason"]["code"], "sceneEffectMissing");
            let said = (!said.is_null()).then(|| json!([said]));
            assert_eq!(layer.get("repairs"), said.as_ref());
            bench.import(&file).unwrap();
            assert_eq!(
                bench.settings().scenes[n]["layers"][0],
                named(kept, "user:Gone")
            );
        }
    }

    #[test]
    fn a_file_is_one_mebibyte_at_most() {
        let bench = Bench::new();
        let text_of = |bytes: usize| {
            let mut scene = scene("Calm", "user:Paint", json!([]));
            scene["values"] = json!({ "text": "" });
            let empty = in_file(&scene).len();
            // Two bytes each, and one of one byte when the count is odd.
            let left = bytes - empty;
            scene["values"]["text"] = ("é".repeat(left / 2) + &"e".repeat(left % 2)).into();
            let text = in_file(&scene);
            assert_eq!(text.len(), bytes);
            text
        };
        bench.import(&text_of(1_048_576)).unwrap();
        assert_eq!(bench.settings().scenes.len(), 1);
        assert_eq!(code(bench.import(&text_of(1_048_577))), "sceneFileTooLarge");
        assert_eq!(bench.settings().scenes.len(), 1);

        // What is written counts its line breaks too: measured, then filled.
        let sized = |characters: usize| {
            let mut scene = scene("Calm", "user:Paint", json!([]));
            // One character of two bytes.
            scene["values"] = json!({ "text": format!("é{}", "e".repeat(characters)) });
            bench.write_scenes(json!([scene]));
            let file = bench.downloads().join(bench.export("Calm")?);
            let written = std::fs::metadata(&file).unwrap().len();
            std::fs::remove_file(file).unwrap();
            Ok::<_, Failure>(written)
        };
        let around = usize::try_from(sized(0).unwrap()).unwrap();
        assert_eq!(sized(1_048_576 - around), Ok(1_048_576));
        assert_eq!(code(sized(1_048_577 - around)), "sceneFileTooLarge");
        assert!(bench.exported().is_empty());
    }

    #[test]
    fn an_import_the_disk_refuses_adds_nothing() {
        let bench = Bench::new();
        bench.write_scenes(json!([scene("Kept", "user:Paint", json!([]))]));
        let gone = bench.stage(|s| s.delete("Kept")).unwrap();
        let held = bench.read_only();
        let brought = in_file(&scene("Calm", "user:Paint", json!([])));
        assert_ne!(code(bench.import(&brought)), "sceneFileInvalid");
        assert!(bench.settings().scenes.is_empty());
        drop(held);
        bench.stage(|s| s.restore(gone.deletion)).unwrap();
    }
}
