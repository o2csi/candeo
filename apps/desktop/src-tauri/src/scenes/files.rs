//! A scene as a file, given to someone or taken in (`docs/design/scenes.md`
//! §7): data only, in a format of its own, with the same fields both ways.
//!
//! A file comes from a stranger. Whatever this version does not know refuses it
//! instead of being dropped: a mask read without a field it does not know can
//! light everything.

use std::fmt;
use std::fs::{File, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};

use serde::de::{Deserializer, Error as _, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Number, Value};
use tauri::{AppHandle, Manager};

use super::{
    capture, effect_name, Aim, Effects, LayerRow, LeftOut, ListedScene, SceneRecord, Scenes,
};
use crate::failure::Failure;
use crate::layers::{blend_of, opacity_of, MAX_LAYERS};
use crate::runtime::dimming::Dimming;
use crate::runtime::is_source;
use crate::storage::{Settings, Store, MAX_NAME_LEN};
use crate::{CmdResult, DeviceRef};

/// The largest file written or read, in bytes.
pub(super) const MAX_BYTES: usize = 1024 * 1024;
const VERSION: u64 = 1;
const EXTENSION: &str = ".candeo.json";
/// What a file name can hold on ext4, in bytes; Windows counts fewer.
const MAX_FILE_NAME: usize = 255;

// ---------------------------------------------------------------- the format

/// JSON whose objects write no key twice: `serde_json` alone keeps the last,
/// and nobody could say which one was meant.
struct Once(Value);

impl<'de> Deserialize<'de> for Once {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        struct AnyValue;
        impl<'de> Visitor<'de> for AnyValue {
            type Value = Once;

            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("JSON")
            }

            fn visit_unit<E>(self) -> Result<Once, E> {
                Ok(Once(Value::Null))
            }

            fn visit_bool<E>(self, v: bool) -> Result<Once, E> {
                Ok(Once(v.into()))
            }

            fn visit_u64<E>(self, v: u64) -> Result<Once, E> {
                Ok(Once(v.into()))
            }

            fn visit_i64<E>(self, v: i64) -> Result<Once, E> {
                Ok(Once(v.into()))
            }

            fn visit_f64<E>(self, v: f64) -> Result<Once, E> {
                Ok(Once(Number::from_f64(v).map_or(Value::Null, Value::Number)))
            }

            fn visit_str<E>(self, v: &str) -> Result<Once, E> {
                Ok(Once(v.into()))
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Once, A::Error> {
                let mut list = Vec::new();
                while let Some(Once(item)) = seq.next_element()? {
                    list.push(item);
                }
                Ok(Once(list.into()))
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Once, A::Error> {
                let mut object = Map::new();
                while let Some((key, Once(value))) = map.next_entry::<String, Once>()? {
                    // Read back from `settings.json`, it would not be a key, and
                    // nothing there could be read any more.
                    if key.starts_with("$serde_json::private::") {
                        return Err(A::Error::custom("a key this version keeps for itself"));
                    }
                    if object.insert(key, value).is_some() {
                        return Err(A::Error::custom("a key written twice"));
                    }
                }
                Ok(Once(object.into()))
            }
        }
        from.deserialize_any(AnyValue)
    }
}

/// What says that a file is a scene, and in which format.
#[derive(Deserialize)]
struct Header {
    candeo: String,
    version: Number,
}

/// `value` as an object holding none but `known` fields; one that is `null` is
/// absent.
pub(crate) fn object(value: &Value, known: &[&str]) -> Option<Map<String, Value>> {
    let mut object = value.as_object()?.clone();
    if !object.keys().all(|key| known.contains(&key.as_str())) {
        return None;
    }
    object.retain(|_, field| !field.is_null());
    Some(object)
}

/// Whether every value is one an effect can declare: a number, a text, a
/// boolean or a colour. Nothing nests, so that a value cannot be too deep for
/// `settings.json` to be read again.
pub(crate) fn plain(values: Option<&Value>) -> bool {
    let is_colour = |value: &Value| {
        value.as_object().is_some_and(|colour| {
            colour.len() == 3
                && ["r", "g", "b"]
                    .iter()
                    .all(|c| colour.get(*c).is_some_and(Value::is_number))
        })
    };
    let Some(values) = values else { return true };
    values.as_object().is_some_and(|values| {
        values
            .values()
            .all(|v| v.is_number() || v.is_string() || v.is_boolean() || is_colour(v))
    })
}

/// The fields a layer's mask has in a shared scene: not `saved`, which names a
/// mask of one computer.
const MASK: [&str; 4] = ["group", "keys", "lights", "region"];

/// A layer with no field but the format's, its mask holding none but `mask`.
pub(crate) fn checked_layer(value: &Value, mask_fields: &[&str]) -> Option<Value> {
    let known = [
        "effect", "values", "bindings", "mask", "blend", "opacity", "follows",
    ];
    let mut layer = object(value, &known)?;
    let named = layer.get("effect")?.as_str().is_some_and(|e| !e.is_empty());
    if !named || !plain(layer.get("values")) {
        return None;
    }
    if let Some(mask) = layer.get_mut("mask") {
        *mask = object(mask, mask_fields)?.into();
    }
    if let Some(follows) = layer.get_mut("follows") {
        *follows = object(follows, &["source", "floor"])?.into();
    }
    Some(layer.into())
}

/// A value of a layer's look that is out of range or unknown, and what is put
/// in its place.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", tag = "field")]
pub enum Repair {
    /// `found` as the file writes it: a number of the window's cannot hold
    /// every one.
    Opacity {
        found: String,
        set: i64,
    },
    Floor {
        found: String,
        set: i64,
    },
    /// An unknown blend: the layer takes the default one, *screen*.
    Blend {
        found: String,
    },
    /// A source nothing gives: the opacity follows nothing.
    Follows {
        found: String,
    },
}

/// A whole number no opacity can be, and the nearest that can.
fn outside(value: Option<&Value>) -> Option<(String, i64)> {
    let Value::Number(number) = value? else {
        return None;
    };
    let past = || number.as_u64().map(|_| i64::MAX);
    let near = number.as_i64().or_else(past)?;
    let is_outside = opacity_of(Some(near)).is_err();
    is_outside.then(|| (number.to_string(), near.clamp(0, 100)))
}

/// Corrects what a layer's look cannot have, by the checks the layers
/// themselves go through, and says what was. A value of another type is not
/// one to correct: the file is refused.
fn repaired(layer: &mut Map<String, Value>) -> Vec<Repair> {
    let mut repairs = Vec::new();
    if let Some((found, set)) = outside(layer.get("opacity")) {
        layer.insert("opacity".into(), set.into());
        repairs.push(Repair::Opacity { found, set });
    }
    let blend = layer.get("blend").and_then(Value::as_str);
    if let Some(found) = blend.filter(|b| blend_of(Some(b)).is_err()) {
        let found = found.to_owned();
        layer.remove("blend");
        repairs.push(Repair::Blend { found });
    }
    let follows = layer.get_mut("follows").and_then(Value::as_object_mut);
    let Some(follows) = follows else {
        return repairs;
    };
    let floor = outside(follows.get("floor"));
    if let Some((_, set)) = &floor {
        follows.insert("floor".into(), (*set).into());
    }
    // Only one that can be read: another is refused with the file.
    match Dimming::deserialize(&Value::from(follows.clone())) {
        Ok(read) if !is_source(&read.source) => {
            layer.remove("follows");
            repairs.push(Repair::Follows { found: read.source });
        }
        _ => repairs.extend(floor.map(|(found, set)| Repair::Floor { found, set })),
    }
    repairs
}

/// A file's scene, corrected, and what was in each of its layers.
struct Brought {
    scene: SceneRecord,
    /// As many as the scene has layers.
    repairs: Vec<Vec<Repair>>,
}

/// A scene as a file brings it. Its fields are judged first: nothing unknown
/// goes away with what is corrected.
fn brought(value: &Value) -> Option<Brought> {
    let mut value = formed(value)?;
    let layers = value.get_mut("layers").and_then(Value::as_array_mut);
    let repairs = layers
        .into_iter()
        .flatten()
        .map(|layer| layer.as_object_mut().map(repaired).unwrap_or_default())
        .collect();
    Some(Brought {
        scene: SceneRecord::read(&value)?,
        repairs,
    })
}

/// The name and the fields of a scene the format can hold, or `None`.
pub(crate) fn held(value: &Value) -> Option<(String, Value)> {
    Some((checked(value)?.name, formed(value)?))
}

/// A scene the format can hold, or `None`, as it goes out. What comes in has the
/// same fields, and is corrected besides ([`brought`]).
fn checked(value: &Value) -> Option<SceneRecord> {
    SceneRecord::read(&formed(value)?)
}

/// A scene with no field but the format's, and none that is `null`.
fn formed(value: &Value) -> Option<Value> {
    let known = [
        "name", "vid", "pid", "effect", "values", "bindings", "layers",
    ];
    let mut scene = object(value, &known)?;
    if !plain(scene.get("values")) {
        return None;
    }
    if let Some(layers) = scene.get_mut("layers") {
        let list = layers.as_array()?;
        // No scene Candeo saves has more: they are the ones that can run.
        if list.len() > MAX_LAYERS {
            return None;
        }
        *layers = list
            .iter()
            .map(|layer| checked_layer(layer, &MASK))
            .collect::<Option<Vec<_>>>()?
            .into();
    }
    Some(scene.into())
}

/// A kind of file Candeo writes and reads.
pub(crate) struct Format {
    /// What its `candeo` field says.
    pub kind: &'static str,
    pub version: u64,
    /// The largest file written or read, in bytes.
    pub max_bytes: usize,
    pub invalid: fn() -> Failure,
    pub newer: fn() -> Failure,
    pub too_large: fn() -> Failure,
}

impl Format {
    /// The object a file of this kind holds, or why the file is refused.
    pub(crate) fn open(&self, text: &str) -> CmdResult<Value> {
        let not_one = || (self.invalid)();
        if text.len() > self.max_bytes {
            return Err((self.too_large)());
        }
        // An array would be read as the header's fields, in their order.
        if !text.trim_start().starts_with('{') {
            return Err(not_one());
        }
        let header: Header = serde_json::from_str(text).map_err(|_| not_one())?;
        if header.candeo != self.kind {
            return Err(not_one());
        }
        match header.version.as_u64() {
            Some(version) if version == self.version => {}
            // Before the rest is looked at: it may be written in a way this
            // version has no word for.
            Some(newer) if newer > self.version => {
                // Nested deeper than this version reads, it is not known to be one.
                serde_json::from_str::<Value>(text).map_err(|_| not_one())?;
                return Err((self.newer)());
            }
            _ => return Err(not_one()),
        }
        let Once(file) = serde_json::from_str(text).map_err(|_| not_one())?;
        Ok(file)
    }

    /// What a file of this kind is written as.
    pub(crate) fn text(&self, file: &impl Serialize) -> CmdResult<String> {
        let text = serde_json::to_string_pretty(file)
            .map_err(|e| Failure::unexpected(format!("{} not serialisable: {e}", self.kind)))?;
        if text.len() > self.max_bytes {
            return Err((self.too_large)());
        }
        Ok(text)
    }
}

const SCENE: Format = Format {
    kind: "scene",
    version: VERSION,
    max_bytes: MAX_BYTES,
    invalid: || Failure::new("sceneFileInvalid"),
    newer: || Failure::new("sceneFileNewer"),
    too_large: || Failure::new("sceneFileTooLarge"),
};

/// The scene a file holds, or why it is refused.
fn read(text: &str) -> CmdResult<Brought> {
    object(&SCENE.open(text)?, &["candeo", "version", "scene"])
        .and_then(|file| brought(file.get("scene")?))
        .ok_or_else(SCENE.invalid)
}

fn written(scene: &SceneRecord) -> CmdResult<String> {
    let mut held = scene.written()?;
    // `settings.json` writes them empty; a file says nothing of what is absent.
    if let Some(held) = held.as_object_mut().filter(|_| scene.values.is_empty()) {
        held.remove("values");
    }
    SCENE.text(&json!({ "candeo": SCENE.kind, "version": SCENE.version, "scene": held }))
}

// ---------------------------------------------------------------- the file

/// The name of the `n`th file tried for `name`, valid on every system.
fn file_name(name: &str, n: u32) -> String {
    let replaced: String = name
        .chars()
        .map(|c| {
            if c.is_control() || crate::storage::FORBIDDEN_CHARS.contains(&c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    let edges = [' ', '.'];
    let mut stem = replaced.trim_matches(edges).to_owned();
    if stem.is_empty() {
        stem = "Candeo".into();
    } else if crate::storage::is_reserved(&stem) {
        stem.insert_str(0, "Candeo ");
    }
    let end = match n {
        1 => EXTENSION.to_owned(),
        n => format!(" ({n}){EXTENSION}"),
    };
    while stem.len() + end.len() > MAX_FILE_NAME {
        stem.pop();
    }
    format!("{}{end}", stem.trim_end_matches(edges))
}

/// Writes `text` in a new file of `folder` and answers its name. The creation
/// itself refuses a name that exists, so that no file is ever replaced. After a
/// failure, what is at the name created here is removed.
pub(super) fn write_new(
    folder: &Path,
    name: &str,
    text: &str,
    write: impl Fn(&mut File, &[u8]) -> io::Result<()>,
) -> CmdResult<String> {
    let refused = |e: io::Error| {
        // The kind alone: an error's text can hold a path.
        tracing::warn!(kind = ?e.kind(), "a file could not be written in Downloads");
        Failure::new("sceneFileNotWritten")
    };
    let mut n = 1;
    let (name, mut file) = loop {
        let name = file_name(name, n);
        let new = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(folder.join(&name));
        match new {
            Ok(file) => break (name, file),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => n += 1,
            Err(e) => return Err(refused(e)),
        }
    };
    if let Err(e) = write(&mut file, text.as_bytes()) {
        drop(file);
        let _ = std::fs::remove_file(folder.join(&name));
        return Err(refused(e));
    }
    Ok(name)
}

/// A scene's own name and its file's content.
pub(super) fn exported(settings: &Settings, name: &str) -> CmdResult<(String, String)> {
    let (at, scene) = settings.scene(name)?;
    let known = checked(&settings.scenes[at])
        .ok_or_else(|| Failure::new("sceneFileUnknown").with("name", &scene.name))?;
    Ok((scene.name, written(&known)?))
}

// ---------------------------------------------------------------- commands

/// A layer a file brings.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct BroughtLayer {
    #[serde(flatten)]
    pub row: LayerRow,
    /// What *Import* corrects in it, unless it is left out.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub repairs: Vec<Repair>,
}

/// What a file brings, and what its effects are here.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SceneReview {
    pub name: String,
    /// The name it would take now, when its own is taken.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub renamed: Option<String>,
    pub base: LayerRow,
    /// Bottom to top.
    pub layers: Vec<BroughtLayer>,
}

pub(super) fn review(store: &Store, text: &str) -> CmdResult<SceneReview> {
    let Brought { scene, repairs } = read(text)?;
    // First: without the settings, a built-in effect would be called missing.
    let settings = store.read_settings()?;
    let layers = scene.layers.iter().map(|l| l.effect.as_str());
    let effects = Effects::read(store, layers.chain([scene.effect.as_str()]));
    let row = |effect: &str| LayerRow {
        effect: effect.to_owned(),
        reason: effects.get(effect).err().map(|e| match e.code {
            "sceneEffectMissing" | "sceneEffectNotReady" => e,
            _ => Failure::new("sceneEffectUnreadable").with("name", effect_name(effect)),
        }),
    };
    let name = scene.name.trim().to_owned();
    let free = settings.free_scene_name(&name);
    Ok(SceneReview {
        renamed: (free != name).then_some(free),
        name,
        base: row(&scene.effect),
        layers: scene
            .layers
            .iter()
            .zip(repairs)
            .map(|(layer, repairs)| BroughtLayer {
                row: row(&layer.effect),
                repairs,
            })
            .collect(),
    })
}

/// The scenes once one was taken in, and the name it took.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ImportedScene {
    pub name: String,
    pub scenes: Vec<ListedScene>,
}

/// Adds the scene of a file, last of the list, under the first free name:
/// corrected, and without the layers at the places `without`, from the bottom,
/// the first being 1.
pub(super) fn import(
    store: &Store,
    memory: &Scenes,
    text: &str,
    without: &[usize],
) -> CmdResult<ImportedScene> {
    let Brought { mut scene, .. } = read(text)?;
    let mut place = 0;
    scene.layers.retain(|_| {
        place += 1;
        !without.contains(&place)
    });
    let mut settings = store.read_settings()?;
    scene.name = settings.free_scene_name(scene.name.trim());
    settings.scenes.push(scene.written()?);
    store.write_settings(&settings)?;
    memory.forget_deletion();
    Ok(ImportedScene {
        name: scene.name,
        scenes: settings.listed_scenes(),
    })
}

/// Where files go.
pub(crate) fn downloads(app: &AppHandle) -> CmdResult<PathBuf> {
    app.path()
        .download_dir()
        .map_err(|_| Failure::new("sceneFileNoFolder"))
}

/// Writes a new file of `folder`, and answers its name.
pub(crate) fn give(folder: &Path, name: &str, text: &str) -> CmdResult<String> {
    write_new(folder, name, text, |file, bytes| {
        file.write_all(bytes)?;
        file.sync_all()
    })
}

/// Writes a scene in a file of the Downloads folder, and answers its name.
#[tauri::command]
pub fn export_scene(app: AppHandle, name: String) -> CmdResult<String> {
    let settings = crate::storage::store(&app)?.read_settings()?;
    let (name, text) = exported(&settings, &name)?;
    give(&downloads(&app)?, &name, &text)
}

/// A file written, and the layers it goes without.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ExportedLighting {
    pub name: String,
    pub file: String,
    pub left_out: Vec<LeftOut>,
}

/// Writes the lighting kept for a target in a new file of `folder`, in the
/// format and by the rules of a saved scene (§2). It is named after the effect
/// read with the rest, whatever the gallery holds under that name.
pub(super) fn export_kept(store: &Store, aim: &Aim, folder: &Path) -> CmdResult<ExportedLighting> {
    let content = capture(&store.read_settings()?, store, aim)?;
    let left_out = content.left_out();
    let name: String = effect_name(&content.effect)
        .chars()
        .take(MAX_NAME_LEN)
        .collect();
    let held = content.record(name, aim.device, Map::new());
    let known = checked(&held.written()?)
        .ok_or_else(|| Failure::new("sceneFileUnknown").with("name", &held.name))?;
    Ok(ExportedLighting {
        file: give(folder, &held.name, &written(&known)?)?,
        name: held.name,
        left_out,
    })
}

/// Writes the lighting kept for a target in a file of the Downloads folder;
/// the gallery keeps nothing of it.
#[tauri::command]
pub fn export_lighting(
    app: AppHandle,
    device: DeviceRef,
    region: Option<String>,
) -> CmdResult<ExportedLighting> {
    let aim = Aim::of(&app, device, region.as_deref())?;
    export_kept(&crate::storage::store(&app)?, &aim, &downloads(&app)?)
}

/// Reads a file's text and says what it brings; nothing is written.
#[tauri::command]
pub fn review_scene_file(app: AppHandle, text: String) -> CmdResult<SceneReview> {
    review(&crate::storage::store(&app)?, &text)
}

/// Reads the text again, whole, and adds its scene, without the layers the
/// user preferred to leave out.
#[tauri::command]
pub fn import_scene(app: AppHandle, text: String, without: Vec<usize>) -> CmdResult<ImportedScene> {
    let store = crate::storage::store(&app)?;
    import(&store, &app.state::<Scenes>(), &text, &without)
}
