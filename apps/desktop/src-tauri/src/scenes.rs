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
fn effect_name(key: &str) -> &str {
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
        let taken: BTreeSet<String> = self
            .listed_scenes()
            .iter()
            .map(|s| s.name.trim().to_lowercase())
            .collect();
        if let Some(name) = entry["name"].as_str().map(str::trim) {
            if taken.contains(&name.to_lowercase()) {
                entry["name"] = crate::storage::free_name(name, &taken).into();
            }
        }
        self.scenes.insert(at.min(self.scenes.len()), entry);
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

    fn left_out(&self) -> Vec<LayerRow> {
        let rows = self.rows.iter();
        rows.filter(|r| r.reason.is_some()).cloned().collect()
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
    pub left_out: Vec<LayerRow>,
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
            .map(|r| r.reason.as_ref().unwrap().code)
            .collect();
        assert_eq!(codes, ["layerBlendUnknown", "maskNotFound"]);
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
}
