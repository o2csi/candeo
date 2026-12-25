//! What an assistant writes an effect with: checking a source, previewing it,
//! and what the two answer (`docs/design/mcp-server.md` §4.3, §5).
//!
//! The engine's side is [`workbench`]; here, a call's arguments become what it
//! takes, and its frames what a model reads. No device, no file, nothing of
//! this computer is read.

use candeo_device::{Layout, NO_SCANCODE};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use tokio_util::sync::CancellationToken;

use super::sheet;
use super::views::inputs_of;
use crate::audio::analysis::BANDS;
use crate::failure::Failure;
use crate::runtime::workbench::{self, Diagnostic, Loaded, Simulated, Sound};
use crate::runtime::Bindings;
use crate::storage::Manifest;
use crate::DeviceRef;

/// The most instants a preview renders, and how far they go (§5).
pub(crate) const MAX_TIMES: usize = 120;
pub(crate) const MAX_TIME_MS: u32 = 60_000;
const DEFAULT_TIMES: [u32; 5] = [0, 250, 500, 1000, 2000];

/// The date and time a preview starts at unless told: fixed, so that a call
/// gives an effect the same inputs each time. An effect calling `Date.now()` or
/// `Math.random()` itself still gets the computer's.
const DEFAULT_CLOCK: &str = "2026-01-01T12:00:00";

/// The most presses and beats a preview is given.
const MAX_PRESSES: usize = 200;
const MAX_BEATS: usize = 1000;

fn invalid(detail: impl std::fmt::Display) -> Failure {
    Failure::new("mcpInvalidArguments").with("detail", detail)
}

// ---------------------------------------------------------------- inputs

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct ValidateInput {
    /// The effect's whole TypeScript module.
    pub source: String,
    /// The device to try it on; absent, the default layout, or a known device
    /// it is for.
    #[serde(default)]
    pub device: Option<DeviceRef>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct PreviewInput {
    /// The effect's whole TypeScript module. Either this or `effect`.
    #[serde(default)]
    pub source: Option<String>,
    /// An effect of the library, by its id.
    #[serde(default)]
    pub effect: Option<String>,
    /// The device to draw; absent, the default layout, or a known device the
    /// effect is for.
    #[serde(default)]
    pub device: Option<DeviceRef>,
    /// One region of `device`, by its id: its lights alone.
    #[serde(default)]
    pub region: Option<String>,
    /// Settings' values, by name; the others take their default.
    #[serde(default)]
    pub params: Map<String, Value>,
    /// Settings following something, by name: `signal:<name>`; `sound:` and one
    /// of `volume`, `beat`, `bass`, `mids`, `highs`, `tone`; `system:` and one of
    /// `cpu`, `memory`, `gpu`, `cpuTemp`, `gpuTemp`, `cpuPower`. The value comes from
    /// `inputs`.
    #[serde(default)]
    pub bindings: Bindings,
    /// The instants to render, in ms: by default 0, 250, 500, 1000 and 2000.
    #[serde(default)]
    #[schemars(length(min = 1, max = 120), inner(range(max = 60_000)))]
    pub times: Option<Vec<u32>>,
    /// What the effect reads, made up: nothing of the computer is read.
    #[serde(default)]
    pub inputs: InputsInput,
    /// Whether to draw the frames.
    #[serde(default)]
    pub image: ImageInput,
}

#[derive(Deserialize, JsonSchema, Clone, Copy, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) enum ImageInput {
    /// One picture, the frames side by side.
    #[default]
    Sheet,
    None,
}

/// Made-up inputs. Without them, an effect sees no key pressed, no signal,
/// silence, and a computer that says nothing.
#[derive(Deserialize, JsonSchema, Default)]
#[serde(deny_unknown_fields)]
pub(crate) struct InputsInput {
    /// Keys going down.
    #[serde(default)]
    #[schemars(length(max = MAX_PRESSES))]
    pub presses: Vec<PressInput>,
    /// The local date and time at 0 ms: `2026-01-01T12:00:00`, the default.
    #[serde(default)]
    pub clock: Option<String>,
    /// Signals held throughout, by name: text, numbers or booleans.
    #[serde(default)]
    pub signals: Map<String, Value>,
    /// The sound playing.
    #[serde(default)]
    pub sound: Option<SoundInput>,
    /// What the computer is doing.
    #[serde(default)]
    pub system: SystemInput,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct PressInput {
    /// The key's `index`, as `get_layout` gives it.
    pub light: u16,
    /// When, in ms.
    pub time: u32,
}

/// A steady sound, with beats.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct SoundInput {
    #[schemars(range(min = 0.0, max = 1.0))]
    pub level: f32,
    /// By default, `level`.
    #[serde(default)]
    #[schemars(range(min = 0.0, max = 1.0))]
    pub peak: Option<f32>,
    /// The 16 bands, bass first, 0 to 1; by default, each `level`.
    #[serde(default)]
    pub bands: Option<[f32; BANDS]>,
    /// When beats land, in ms.
    #[serde(default)]
    #[schemars(length(max = MAX_BEATS))]
    pub beats: Vec<u32>,
}

/// Loads from 0 to 1, temperatures and power; what is absent, the computer does
/// not say.
#[derive(Deserialize, JsonSchema, Default)]
#[serde(deny_unknown_fields, rename_all = "camelCase", default)]
pub(crate) struct SystemInput {
    #[schemars(range(min = 0.0, max = 1.0))]
    pub cpu: Option<f32>,
    #[schemars(range(min = 0.0, max = 1.0))]
    pub memory: Option<f32>,
    #[schemars(range(min = 0.0, max = 1.0))]
    pub gpu: Option<f32>,
    pub cpu_celsius: Option<f32>,
    pub gpu_celsius: Option<f32>,
    /// Against 100 W for `cpuPower`.
    pub cpu_watts: Option<f32>,
}

/// A share the caller gives, refused out of 0 to 1.
fn share(name: &str, value: f32) -> Result<f32, Failure> {
    if (0.0..=1.0).contains(&value) {
        Ok(value)
    } else {
        Err(invalid(format!("{name} goes from 0 to 1: {value}")))
    }
}

/// `2026-01-01T12:00:00` in the computer's time zone, in ms since the epoch.
fn clock_ms(text: &str) -> Result<f64, Failure> {
    let local = text
        .parse::<chrono::NaiveDateTime>()
        .ok()
        .and_then(|naive| naive.and_local_timezone(chrono::Local).earliest())
        .ok_or_else(|| {
            invalid(format!(
                "clock is a local date and time such as {DEFAULT_CLOCK}: {text}"
            ))
        })?;
    Ok(local.timestamp_millis() as f64)
}

impl InputsInput {
    fn simulated(self, layout: &Layout) -> Result<Simulated, Failure> {
        let beats = self.sound.as_ref().map_or(0, |s| s.beats.len());
        for (name, count, most) in [
            ("presses", self.presses.len(), MAX_PRESSES),
            ("beats", beats, MAX_BEATS),
        ] {
            if count > most {
                return Err(invalid(format!("{name} takes {most} at most: {count}")));
            }
        }
        let mut presses = Vec::with_capacity(self.presses.len());
        for press in self.presses {
            let key = layout
                .key(press.light)
                .filter(|k| k.scancode != NO_SCANCODE)
                .ok_or_else(|| {
                    invalid(format!(
                        "light {} is not a key that can be pressed",
                        press.light
                    ))
                })?;
            presses.push((key.index, press.time));
        }
        let mut signals = crate::signals::store::Store::default();
        signals
            .apply(&Value::Object(self.signals), Some(0), 0)
            .map_err(invalid)?;
        let sound = self
            .sound
            .map(|s| -> Result<Sound, Failure> {
                let level = share("level", s.level)?;
                let bands = s.bands.unwrap_or([level; BANDS]);
                for band in bands {
                    share("bands", band)?;
                }
                Ok(Sound {
                    level,
                    peak: share("peak", s.peak.unwrap_or(level))?,
                    bands,
                    beats: s.beats,
                })
            })
            .transpose()?;
        let loads = |name: &str, value: Option<f32>| value.map(|v| share(name, v)).transpose();
        Ok(Simulated {
            presses,
            clock_ms: clock_ms(self.clock.as_deref().unwrap_or(DEFAULT_CLOCK))?,
            signals,
            sound,
            system: crate::system::Reading {
                cpu: loads("cpu", self.system.cpu)?,
                memory: loads("memory", self.system.memory)?,
                gpu: loads("gpu", self.system.gpu)?,
                cpu_celsius: self.system.cpu_celsius,
                gpu_celsius: self.system.gpu_celsius,
                cpu_watts: self.system.cpu_watts,
            },
        })
    }
}

/// The settings to run or save with: what the caller gives over the defaults.
/// A name the effect does not declare, or a value its setting cannot take, is
/// refused: ignored, the assistant would believe it had been set; kept, a preset
/// would hold what the window's controls never give.
pub(crate) fn settings_of(
    manifest: &Manifest,
    values: &Map<String, Value>,
    bindings: &Bindings,
) -> Result<Map<String, Value>, Failure> {
    let unknown = values
        .keys()
        .chain(bindings.keys())
        .find(|name| !manifest.params.contains_key(*name));
    if let Some(name) = unknown {
        return Err(invalid(format!("the effect declares no setting “{name}”")));
    }
    for (name, source) in bindings {
        if !follows(&manifest.params[name], source) {
            return Err(invalid(format!(
                "“{name}” follows a signal alone, not {source}"
            )));
        }
    }
    for (name, value) in values {
        if let Some(takes) = refused_by(&manifest.params[name], value) {
            return Err(invalid(format!("“{name}” takes {takes}: {value}")));
        }
    }
    Ok(crate::storage::starting_params(manifest, Some(values)))
}

/// Whether a setting can follow this source: the engine gives a level to a
/// number, a flag or a colour alone.
fn follows(spec: &Value, source: &str) -> bool {
    source.starts_with("signal:") || !matches!(spec["kind"].as_str(), Some("choice" | "text"))
}

/// The settings kept for an effect, in a preset or on a device, as the gallery
/// starts it with them (`merge` and `declaredBindings`): a value that no longer
/// fits gives way to the default, a binding its setting cannot follow goes. The
/// effect may have changed since they were kept, and nobody gave them now.
pub(crate) fn still_fitting(
    manifest: &Manifest,
    kept: Option<&Map<String, Value>>,
    bindings: &Bindings,
) -> (Map<String, Value>, Bindings) {
    let kept: Map<String, Value> = kept
        .into_iter()
        .flatten()
        .filter(|(name, value)| manifest.params.get(*name).is_some_and(|s| fits(s, value)))
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect();
    let bindings = bindings
        .iter()
        .filter(|(name, source)| {
            let declared = manifest.params.get(*name);
            crate::runtime::is_source(source) && declared.is_some_and(|s| follows(s, source))
        })
        .map(|(name, source)| (name.clone(), source.clone()))
        .collect();
    (
        crate::storage::starting_params(manifest, Some(&kept)),
        bindings,
    )
}

/// Whether a value kept is still one of its setting's kind, as `fits` in
/// `useSettings.ts` says it: a number out of bounds its author narrowed since
/// still is.
fn fits(spec: &Value, value: &Value) -> bool {
    match spec["kind"].as_str() {
        Some("number") => value.is_number(),
        Some("color") => ["r", "g", "b"].iter().all(|c| value[*c].is_number()),
        Some("boolean" | "choice" | "text") => refused_by(spec, value).is_none(),
        _ => false,
    }
}

/// What departs from the effect's defaults: what the gallery keeps, so that a
/// default its author changes later is followed where nobody chose otherwise.
pub(crate) fn departures(manifest: &Manifest, values: &Map<String, Value>) -> Map<String, Value> {
    values
        .iter()
        .filter(|(name, value)| {
            let default = manifest.params.get(*name).and_then(|s| s.get("default"));
            !default.is_some_and(|default| same_value(default, value))
        })
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect()
}

/// Whether two values of a setting are one: 1 and 1.0 are, which JSON writes
/// apart.
pub(crate) fn same_value(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(a), Value::Number(b)) => a.as_f64() == b.as_f64(),
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len()
                && a.iter()
                    .all(|(k, v)| b.get(k).is_some_and(|other| same_value(v, other)))
        }
        _ => a == b,
    }
}

/// What a setting takes, when `value` is not that. A kind this version does not
/// know takes anything.
fn refused_by(spec: &Value, value: &Value) -> Option<String> {
    let (fits, takes) = match spec["kind"].as_str()? {
        "number" => {
            let bound = |name: &str| spec[name].as_f64();
            let (min, max) = (bound("min")?, bound("max")?);
            let fits = value.as_f64().is_some_and(|v| (min..=max).contains(&v));
            (fits, format!("a number from {min} to {max}"))
        }
        "boolean" => (value.is_boolean(), "true or false".to_owned()),
        "color" => {
            let channel = |c: &str| {
                value[c]
                    .as_f64()
                    .is_some_and(|v| (0.0..=255.0).contains(&v))
            };
            let fits = ["r", "g", "b"].into_iter().all(channel);
            (
                fits,
                r#"{"r": 0, "g": 0, "b": 0}, each up to 255"#.to_owned(),
            )
        }
        "choice" => {
            let options = spec["options"].as_array()?;
            let options: Vec<&str> = options
                .iter()
                .filter_map(|o| o.as_str().or_else(|| o["value"].as_str()))
                .collect();
            let fits = value.as_str().is_some_and(|v| options.contains(&v));
            (fits, format!("one of {}", options.join(", ")))
        }
        "text" => {
            // As the engine and the window read it (`textLimit`).
            let declared = spec["maxLength"].as_f64();
            let whole = declared.filter(|n| *n > 0.0 && n.fract() == 0.0);
            let most = whole.unwrap_or(64.0).min(256.0) as u64;
            let fits = value
                .as_str()
                .is_some_and(|v| v.chars().count() as u64 <= most);
            (fits, format!("a text of {most} characters at most"))
        }
        _ => return None,
    };
    (!fits).then_some(takes)
}

// ---------------------------------------------------------------- what comes back

/// What a module declares, once it loads.
#[derive(Serialize, JsonSchema, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DeclaredView {
    /// A text, or one per language.
    pub description: Value,
    /// Its settings, each a `ParamSpec`, by name.
    pub params: Map<String, Value>,
    pub api_version: u32,
    /// What it reads besides time and its settings: `keys`, `clock`, `signals`,
    /// `audio`, `system`.
    pub inputs: Vec<String>,
    /// The lights it is for: `keys`, `zones` or `all`.
    pub kinds: Vec<String>,
    /// What it needs of a device: `matrix`, `geometry`.
    pub requires: Vec<String>,
}

impl From<Manifest> for DeclaredView {
    fn from(m: Manifest) -> Self {
        Self {
            inputs: inputs_of(&m),
            description: m.description,
            params: m.params,
            api_version: m.api_version,
            kinds: m.kinds,
            requires: m.requires,
        }
    }
}

#[derive(Serialize, JsonSchema, Debug, PartialEq)]
pub(crate) struct ValidationView {
    /// The effect can be saved and applied as it is.
    pub ok: bool,
    /// What is wrong, where the source says it.
    pub diagnostics: Vec<Diagnostic>,
    /// What the module declares, when it loads.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub declares: Option<DeclaredView>,
}

#[derive(Serialize, JsonSchema, Debug, PartialEq)]
pub(crate) struct PreviewView {
    /// The device whose lights were drawn, `0x1532:0x0292`; absent when the
    /// module does not load.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device: Option<DeviceRef>,
    /// The instants that rendered, in order.
    pub frames: Vec<FrameView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary: Option<SummaryView>,
    /// What is wrong, where the source says it; an instant that failed is not
    /// in `frames`.
    pub diagnostics: Vec<Diagnostic>,
}

#[derive(Serialize, JsonSchema, Debug, PartialEq)]
pub(crate) struct FrameView {
    /// In ms.
    pub time: u32,
    /// One `#rrggbb` per light, in the order `get_layout` lists them — the
    /// region's alone when one was asked for.
    pub lights: Vec<String>,
}

/// The frames in a few numbers.
#[derive(Serialize, JsonSchema, Debug, PartialEq)]
pub(crate) struct SummaryView {
    /// A few of its colours, as the library shows.
    pub swatch: Vec<String>,
    /// The share of lights that are not black, 0 to 1, over the frames.
    pub lit: f64,
    /// The share of lights changing from one frame to the next, 0 to 1: 0 for a
    /// still effect.
    pub changing: f64,
}

/// What a source is worth. On the engine's thread.
pub(crate) fn validate(source: &str, layout: Option<&'static Layout>) -> ValidationView {
    let check = workbench::check(source, layout);
    ValidationView {
        ok: check.diagnostics.is_empty(),
        diagnostics: check.diagnostics,
        declares: check.manifest.map(Into::into),
    }
}

/// What a preview is asked for, once its effect and its lights are found.
pub(crate) struct Preview {
    pub source: String,
    pub layout: Option<&'static Layout>,
    pub params: Map<String, Value>,
    pub bindings: Bindings,
    pub times: Option<Vec<u32>>,
    pub inputs: InputsInput,
    pub image: ImageInput,
}

impl Preview {
    /// The instants, in order, each rendered once: asked for twice, it is one.
    fn instants(&self) -> Result<Vec<u32>, Failure> {
        let mut times = match &self.times {
            None => DEFAULT_TIMES.to_vec(),
            Some(times) if times.is_empty() || times.len() > MAX_TIMES => {
                return Err(invalid(format!(
                    "times takes 1 to {MAX_TIMES} instants: {}",
                    times.len()
                )))
            }
            Some(times) => times.clone(),
        };
        if let Some(late) = times.iter().find(|&&t| t > MAX_TIME_MS) {
            return Err(invalid(format!("times go up to {MAX_TIME_MS} ms: {late}")));
        }
        times.sort_unstable();
        times.dedup();
        Ok(times)
    }

    /// Renders, and draws the sheet. On the engine's thread; `cancelled` stops
    /// it between two frames.
    pub(crate) fn run(
        self,
        cancelled: &CancellationToken,
    ) -> Result<(PreviewView, Option<Vec<u8>>), Failure> {
        let instants = self.instants()?;
        crate::runtime::checked_bindings(self.bindings.clone())?;
        let loaded = Loaded::load(&self.source, self.layout).and_then(|e| match e.misfit() {
            Some(misfit) => Err(vec![misfit.clone()]),
            None => Ok(e),
        });
        let mut effect = match loaded {
            Ok(effect) => effect,
            Err(diagnostics) => {
                let view = PreviewView {
                    device: None,
                    frames: Vec::new(),
                    summary: None,
                    diagnostics,
                };
                return Ok((view, None));
            }
        };
        let layout = effect.layout();
        let params = settings_of(effect.manifest(), &self.params, &self.bindings)?;
        let params = Value::Object(params).to_string();
        let inputs = self.inputs.simulated(layout)?;

        let mut frames: Vec<(u32, Vec<u8>)> = Vec::with_capacity(instants.len());
        let mut diagnostics: Vec<Diagnostic> = Vec::new();
        for at in instants {
            if cancelled.is_cancelled() {
                return Err(Failure::unexpected("the preview was cancelled"));
            }
            match effect.frame(at, &params, &self.bindings, &inputs) {
                Ok(bytes) => frames.push((at, bytes)),
                Err(problem) if diagnostics.contains(&problem) => {}
                Err(problem) => diagnostics.push(problem),
            }
        }
        let image = match self.image {
            ImageInput::None => None,
            ImageInput::Sheet => sheet::draw(layout, &frames)
                .map_err(|e| Failure::unexpected(format!("the picture was not drawn: {e}")))?,
        };
        let lights: Vec<Vec<[u8; 3]>> = frames
            .iter()
            .map(|(_, bytes)| colours(layout, bytes))
            .collect();
        let view = PreviewView {
            device: Some(DeviceRef::of(layout)),
            summary: (!frames.is_empty()).then(|| SummaryView {
                swatch: crate::runtime::swatch::of_frames(&frames, layout),
                lit: share_of(lights.iter().flatten().map(|&c| c != [0; 3])),
                changing: share_of(
                    lights
                        .windows(2)
                        .flat_map(|w| w[0].iter().zip(&w[1]).map(|(a, b)| a != b)),
                ),
            }),
            frames: frames
                .iter()
                .zip(&lights)
                .map(|(&(time, _), lights)| FrameView {
                    time,
                    lights: lights
                        .iter()
                        .map(|&c| crate::runtime::swatch::hex(c))
                        .collect(),
                })
                .collect(),
            diagnostics,
        };
        Ok((view, image))
    }
}

/// Each light's colour, in the order `get_layout` lists them.
fn colours(layout: &'static Layout, bytes: &[u8]) -> Vec<[u8; 3]> {
    crate::runtime::keys_in_order(layout)
        .map(|(_, _, key)| {
            let at = usize::from(key.index) * 3;
            bytes.get(at..at + 3).map_or([0; 3], |c| [c[0], c[1], c[2]])
        })
        .collect()
}

/// The share of `true`, to the thousandth; 0 of nothing.
fn share_of(all: impl Iterator<Item = bool>) -> f64 {
    let (yes, count) = all.fold((0u32, 0u32), |(yes, n), is| (yes + u32::from(is), n + 1));
    if count == 0 {
        return 0.0;
    }
    (f64::from(yes) / f64::from(count) * 1000.0).round() / 1000.0
}

#[cfg(test)]
mod tests {
    use super::*;

    const STILL: &str = "export default {
      params: { on: { kind: 'boolean', label: 'On', default: true } },
      render({ frame, params, layout }: any) {
        if (params.on) for (const k of layout.keys.slice(0, 2)) frame.set(k, { r: 1, g: 2, b: 3 })
      },
    }";

    fn preview(source: &str, input: Value) -> Result<(PreviewView, Option<Vec<u8>>), Failure> {
        let input: PreviewInput = serde_json::from_value(input).unwrap();
        Preview {
            source: source.into(),
            layout: None,
            params: input.params,
            bindings: input.bindings,
            times: input.times,
            inputs: input.inputs,
            image: input.image,
        }
        .run(&CancellationToken::new())
    }

    /// What no longer fits gives way, setting by setting, and what departs from
    /// the defaults is what is kept.
    #[test]
    fn settings_kept_earlier_are_read_against_the_effect_of_now() {
        let source = "export default {
          params: {
            n: { kind: 'number', label: 'N', min: 0, max: 9, default: 2 },
            c: { kind: 'color', label: 'C', default: { r: 1, g: 2, b: 3 } },
            on: { kind: 'boolean', label: 'On', default: true },
            pick: { kind: 'choice', label: 'P', default: 'a', options: ['a', 'b'] },
          },
          render() {},
        }";
        let manifest = crate::runtime::workbench::check(source, None).manifest;
        let manifest = manifest.unwrap();
        let map = |value: Value| value.as_object().cloned().unwrap();
        let bound = |pairs: &[(&str, &str)]| -> Bindings {
            let pairs = pairs.iter();
            pairs.map(|(a, b)| ((*a).into(), (*b).into())).collect()
        };
        let kept = map(serde_json::json!({
            "n": 40, "c": { "r": 9, "g": 9 }, "on": "yes", "pick": "gone", "old": 1,
        }));
        let bindings = bound(&[
            ("n", "sound:bass"),
            ("c", "door"),
            ("pick", "sound:bass"),
            ("on", "signal:door"),
            ("old", "signal:door"),
        ]);
        let (values, bindings) = still_fitting(&manifest, Some(&kept), &bindings);
        let colour = serde_json::json!({ "r": 1, "g": 2, "b": 3 });
        assert_eq!(
            Value::Object(values.clone()),
            serde_json::json!({ "n": 40, "c": colour, "on": true, "pick": "a" })
        );
        assert_eq!(
            bindings,
            bound(&[("n", "sound:bass"), ("on", "signal:door")])
        );
        let departs = departures(&manifest, &values);
        assert_eq!(Value::Object(departs), serde_json::json!({ "n": 40 }));
        // 2 and 2.0 are one number, in a colour too.
        let same = map(serde_json::json!({
            "n": 2.0, "c": { "r": 1.0, "g": 2, "b": 3 }, "on": true, "pick": "b",
        }));
        let departs = departures(&manifest, &same);
        assert_eq!(Value::Object(departs), serde_json::json!({ "pick": "b" }));
        // What still fits stays, and one channel makes another colour.
        let fits = map(serde_json::json!({
            "n": 2, "c": { "r": 1, "g": 2, "b": 9 }, "on": false, "pick": "b",
        }));
        let (values, _) = still_fitting(&manifest, Some(&fits), &Bindings::new());
        assert_eq!(values, fits);
        let departs = departures(&manifest, &values);
        assert_eq!(
            Value::Object(departs),
            serde_json::json!({ "c": { "r": 1, "g": 2, "b": 9 }, "on": false, "pick": "b" })
        );
    }

    /// The colours come in the order `get_layout` lists the lights: read against
    /// it, another order would say the wrong keys are lit.
    #[test]
    fn the_colours_follow_the_layout_given() {
        let (view, image) = preview(STILL, serde_json::json!({ "image": "none" })).unwrap();
        assert!(image.is_none());
        let layout = crate::LayoutInfo::from(crate::default_layout());
        assert_eq!(view.device, Some(DeviceRef::of(crate::default_layout())));
        let lights = &view.frames[0].lights;
        assert_eq!(lights.len(), layout.keys.len());
        assert_eq!(lights[..3], ["#010203", "#010203", "#000000"]);
        let summary = view.summary.unwrap();
        assert_eq!(summary.changing, 0.0);
        assert_eq!(summary.swatch.len(), 4);
        assert!(summary.lit > 0.0 && summary.lit < 0.1, "{}", summary.lit);
    }

    #[test]
    fn instants_are_rendered_in_order_and_once() {
        let asked = serde_json::json!({ "times": [500, 0, 500, 60_000] });
        let (view, _) = preview(STILL, asked).unwrap();
        let times: Vec<u32> = view.frames.iter().map(|f| f.time).collect();
        assert_eq!(times, [0, 500, 60_000]);
    }

    /// Ignored, any of these would leave the assistant believing it was done.
    #[test]
    fn what_a_preview_cannot_do_is_refused() {
        for (input, code) in [
            (serde_json::json!({ "times": [] }), "mcpInvalidArguments"),
            (
                serde_json::json!({ "times": (0..121).collect::<Vec<u32>>() }),
                "mcpInvalidArguments",
            ),
            (
                serde_json::json!({ "times": [60_001] }),
                "mcpInvalidArguments",
            ),
            (
                serde_json::json!({ "params": { "speed": 1 } }),
                "mcpInvalidArguments",
            ),
            (
                serde_json::json!({ "bindings": { "speed": "sound:volume" } }),
                "mcpInvalidArguments",
            ),
            (
                serde_json::json!({ "bindings": { "on": "weather" } }),
                "bindingInvalid",
            ),
            (
                serde_json::json!({ "inputs": { "presses": [{ "light": 9999, "time": 0 }] } }),
                "mcpInvalidArguments",
            ),
            (
                serde_json::json!({ "inputs": { "sound": { "level": 1.5 } } }),
                "mcpInvalidArguments",
            ),
            (
                serde_json::json!({ "inputs": { "clock": "noon" } }),
                "mcpInvalidArguments",
            ),
            (
                serde_json::json!({ "inputs": { "signals": { "door": [1] } } }),
                "mcpInvalidArguments",
            ),
        ] {
            let refused = preview(STILL, input.clone()).expect_err(&input.to_string());
            assert_eq!(refused.code, code, "{input}");
        }
    }

    /// A value no control of the window gives is refused, whatever its kind.
    #[test]
    fn a_value_its_setting_cannot_take_is_refused() {
        let source = "export default { params: {
          speed: { kind: 'number', label: 'S', min: 0, max: 100, default: 1 },
          on: { kind: 'boolean', label: 'O', default: true },
          tint: { kind: 'color', label: 'T', default: { r: 1, g: 2, b: 3 } },
          way: { kind: 'choice', label: 'W', options: ['left', { value: 'up', label: 'Up' }], default: 'up' },
          words: { kind: 'text', label: 'X', default: '', maxLength: 3 },
          free: { kind: 'text', label: 'F', default: '', maxLength: 0 },
        }, render() {} }";
        let given = |name: &str, value: Value| {
            let input =
                serde_json::json!({ "params": { name: value }, "image": "none", "times": [0] });
            preview(source, input).map(|_| ()).map_err(|f| f.code)
        };
        for (name, value) in [
            ("speed", serde_json::json!(100)),
            ("on", serde_json::json!(false)),
            ("tint", serde_json::json!({ "r": 255, "g": 0, "b": 0 })),
            ("way", serde_json::json!("left")),
            ("way", serde_json::json!("up")),
            ("words", serde_json::json!("été")),
            ("free", serde_json::json!("hello")),
        ] {
            assert_eq!(given(name, value.clone()), Ok(()), "{name}: {value}");
        }
        let bound = |name: &str, follows: &str| {
            let input = serde_json::json!({ "bindings": { name: follows }, "times": [0] });
            preview(source, input).map(|_| ()).map_err(|f| f.code)
        };
        assert_eq!(bound("speed", "sound:volume"), Ok(()));
        assert_eq!(bound("way", "signal:build"), Ok(()));
        assert_eq!(bound("way", "sound:volume"), Err("mcpInvalidArguments"));
        assert_eq!(bound("words", "system:cpu"), Err("mcpInvalidArguments"));
        for (name, value) in [
            ("speed", serde_json::json!(150)),
            ("speed", serde_json::json!(-1)),
            ("speed", serde_json::json!("fast")),
            ("on", serde_json::json!("yes")),
            ("tint", serde_json::json!("#ff0000")),
            ("tint", serde_json::json!({ "r": 256, "g": 0, "b": 0 })),
            ("way", serde_json::json!("down")),
            ("words", serde_json::json!("long")),
        ] {
            assert_eq!(
                given(name, value.clone()),
                Err("mcpInvalidArguments"),
                "{name}: {value}"
            );
        }
    }

    /// The lists the schema bounds are bounded for a client that ignores it.
    #[test]
    fn long_lists_are_refused() {
        let light = crate::default_layout().keys[0].index;
        let press = serde_json::json!({ "light": light, "time": 0 });
        for inputs in [
            serde_json::json!({ "presses": vec![press; 201] }),
            serde_json::json!({ "sound": { "level": 0.5, "beats": vec![0; 1001] } }),
        ] {
            let refused = preview(STILL, serde_json::json!({ "inputs": inputs })).unwrap_err();
            assert_eq!(refused.code, "mcpInvalidArguments");
        }
    }

    #[test]
    fn a_setting_given_or_followed_reaches_the_preview() {
        let off = serde_json::json!({ "params": { "on": false } });
        assert_eq!(preview(STILL, off).unwrap().0.summary.unwrap().lit, 0.0);
        let level = "export default {
          params: { level: { kind: 'number', label: 'L', min: 0, max: 200, default: 0 } },
          render({ frame, params }: any) { frame.fill({ r: params.level, g: 0, b: 0 }) },
        }";
        let bound = serde_json::json!({
            "bindings": { "level": "signal:build" },
            "inputs": { "signals": { "build": 64 } },
            "times": [0],
        });
        let (view, _) = preview(level, bound).unwrap();
        assert_eq!(view.frames[0].lights[0], "#400000");
    }

    /// The clock starts where it is asked to, in local time, and goes on.
    #[test]
    fn the_clock_is_the_one_given() {
        let clock = "export default { inputs: ['clock'], render({ frame, clock }: any) {
          frame.fill({ r: clock.hours, g: clock.minutes, b: clock.seconds }) } }";
        let at =
            serde_json::json!({ "inputs": { "clock": "2026-03-04T21:58:07" }, "times": [0, 2000] });
        let (view, _) = preview(clock, at).unwrap();
        assert_eq!(view.frames[0].lights[0], "#153a07");
        assert_eq!(view.frames[1].lights[0], "#153a09");
    }

    /// The computer's keys are never listened to for a check or a preview: an
    /// effect reading them sees the presses the call gives, and those alone.
    #[test]
    fn previewing_an_effect_that_reads_keys_captures_none() {
        use crate::runtime::presses::STARTED_HERE;
        let source = "export default { inputs: ['keys'], render({ frame, presses }: any) {
          for (const p of presses) frame.set(p.key, { r: 255, g: 0, b: 0 }) } }";
        let before = STARTED_HERE.get();
        assert!(validate(source, None).ok);
        let light = crate::default_layout().keys[0].index;
        let pressed = serde_json::json!({
            "inputs": { "presses": [{ "light": light, "time": 100 }] },
            "times": [0, 200],
        });
        let (view, _) = preview(source, pressed).unwrap();
        assert_eq!(STARTED_HERE.get(), before, "the keyboard was listened to");
        let lit = |frame: &FrameView| frame.lights.iter().filter(|c| *c == "#ff0000").count();
        assert_eq!([lit(&view.frames[0]), lit(&view.frames[1])], [0, 1]);
    }

    /// An instant that fails is said and left out; the others are shown.
    #[test]
    fn a_failing_instant_leaves_the_others() {
        let source = "export default { render({ time, frame }: any) {
          if (time > 0.4) null!.x
          frame.fill({ r: 9, g: 9, b: 9 }) } }";
        let (view, image) = preview(source, serde_json::json!({})).unwrap();
        assert_eq!(view.frames.len(), 2);
        assert_eq!(view.diagnostics.len(), 1, "{:?}", view.diagnostics);
        assert_eq!(view.diagnostics[0].line, Some(2));
        assert!(image.is_some());
    }

    #[test]
    fn a_cancelled_preview_stops() {
        let cancelled = CancellationToken::new();
        cancelled.cancel();
        let input: PreviewInput = serde_json::from_str("{}").unwrap();
        let stopped = Preview {
            source: STILL.into(),
            layout: None,
            params: input.params,
            bindings: input.bindings,
            times: input.times,
            inputs: input.inputs,
            image: input.image,
        }
        .run(&cancelled);
        assert!(stopped.is_err());
    }

    /// A region's preview shows its lights alone.
    #[test]
    fn a_region_is_previewed_alone() {
        // Among the built-in ones: `layouts()` leaves out those of other machines.
        let (region, whole) = candeo_device::definition::builtin()
            .iter()
            .find_map(|l| Some((l.regions.first()?, *l)))
            .expect("a built-in device with regions");
        let view = Preview {
            source: "export default { kinds: 'all', render({ frame }: any) { frame.fill({ r: 9, g: 0, b: 0 }) } }".into(),
            layout: Some(region.layout),
            params: Map::new(),
            bindings: Bindings::new(),
            times: Some(vec![0]),
            inputs: InputsInput::default(),
            image: ImageInput::None,
        }
        .run(&CancellationToken::new())
        .unwrap()
        .0;
        assert_eq!(view.frames[0].lights.len(), region.positions.len());
        assert!(region.positions.len() < whole.keys.len());
        assert!(view.frames[0].lights.iter().all(|c| c == "#090000"));
    }
}
