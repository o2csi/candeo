//! An effect checked and rendered apart, from its source alone: no device, no
//! file, no window (`docs/design/mcp-server.md` §4.3, §5).
//!
//! **Not a loop.** The module is loaded in a context of its own, asked for the
//! frames wanted one after the other, and dropped. What it reads comes from the
//! caller: nothing here holds the application's [`super::Inputs`], so no key
//! press, sound, signal or reading of this computer can reach a preview, and
//! none is captured for it.
//!
//! Run it on [`super::on_engine_thread`]'s terms: a thread with the engine's
//! stack, never the main one.

use std::rc::Rc;
use std::time::{Duration, Instant};

use candeo_device::Layout;
use rquickjs::{Context, Runtime};
use schemars::JsonSchema;
use serde::Serialize;

use super::presses::{positions, Press, KEEP_AT_MOST, KEEP_FOR};
use super::{Bindings, Budget, FrameInputs, FRAME_BUDGET, LOAD_BUDGET};
use crate::audio::analysis::{pulse_after, Frame, BANDS};
use crate::signals::store::Store;
use crate::storage::Manifest;

/// Which check found a problem.
#[derive(Serialize, JsonSchema, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Step {
    /// The source is over 1 MiB.
    Size,
    /// It does not parse.
    Syntax,
    /// It parses, and holds something the engine cannot run.
    Unsupported,
    /// It imports something other than what `@candeo/effects-api` exports.
    Import,
    /// The module does not load: its top level throws, or what it declares is
    /// refused.
    Load,
    /// `render` throws, or takes too long.
    Render,
}

impl From<candeo_compiler::Step> for Step {
    fn from(step: candeo_compiler::Step) -> Self {
        match step {
            candeo_compiler::Step::Size => Self::Size,
            candeo_compiler::Step::Syntax => Self::Syntax,
            candeo_compiler::Step::Unsupported => Self::Unsupported,
            candeo_compiler::Step::Import => Self::Import,
        }
    }
}

/// A problem in an effect, where its author wrote it.
#[derive(Serialize, JsonSchema, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Diagnostic {
    pub step: Step,
    /// From 1. Absent when the problem has no place in the source.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
    /// From 1, in UTF-16 units, as TypeScript counts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub column: Option<u32>,
    pub message: String,
}

impl From<candeo_compiler::Diagnostic> for Diagnostic {
    fn from(d: candeo_compiler::Diagnostic) -> Self {
        Self {
            step: d.step.into(),
            line: Some(d.line),
            column: Some(d.column),
            message: d.message,
        }
    }
}

/// What an effect is given besides the time, for a whole preview: made up by the
/// caller. The default is what an effect finds with nothing around it: no key
/// pressed, no signal, silence, a computer that says nothing.
#[derive(Default)]
pub(crate) struct Simulated {
    /// The keys going down, as frame positions, and when, in ms.
    pub presses: Vec<(u16, u32)>,
    /// The wall clock at the first instant, in ms since the epoch.
    pub clock_ms: f64,
    /// The signals held throughout.
    pub signals: Store,
    pub sound: Option<Sound>,
    pub system: crate::system::Reading,
}

/// The sound playing: steady, with beats.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Sound {
    pub level: f32,
    pub peak: f32,
    pub bands: [f32; BANDS],
    /// When beats land, in ms. Each is given to the first frame at or after it.
    pub beats: Vec<u32>,
}

impl Sound {
    /// What is heard at `at`, the frame before being at `before`.
    fn heard(&self, before: Option<u32>, at: u32) -> Frame {
        let last = self.beats.iter().copied().filter(|&b| b <= at).max();
        let beat = last.is_some_and(|b| before.is_none_or(|before| b > before));
        let pulse = last.map_or(0.0, |b| pulse_after((at - b) as f32 / 1000.0));
        let onset = if beat { 1.0 } else { 0.0 };
        Frame::new(self.level, self.peak, self.bands, beat, onset, pulse)
    }
}

/// The most a processor is taken to draw in a preview: what `cpuPower` is
/// measured against.
pub(crate) const PREVIEW_MOST_WATTS: f32 = 100.0;

/// An effect's module, loaded and ready to render.
pub(crate) struct Loaded {
    ctx: Context,
    /// Carries the module's loader: dropped after the context.
    _rt: Runtime,
    budget: Rc<Budget>,
    compiled: candeo_compiler::Compiled,
    manifest: Manifest,
    layout: &'static Layout,
    /// Said when the effect is not for these lights: loaded, never rendered.
    misfit: Option<Diagnostic>,
    before: Option<u32>,
}

impl Loaded {
    /// Compiles and loads `source` on `layout`; without one, on the default
    /// layout, or on the first one the effect is offered for when the default is
    /// not: an effect for a ring is not judged on a keyboard. Built-in devices of
    /// other machines count there, a preview needing none.
    pub(crate) fn load(
        source: &str,
        layout: Option<&'static Layout>,
    ) -> Result<Self, Vec<Diagnostic>> {
        let compiled = super::compile(source)
            .map_err(|problems| problems.into_iter().map(Into::into).collect::<Vec<_>>())?;
        let on = layout.unwrap_or_else(crate::default_layout);
        let mut loaded = Self::load_on(compiled, on).map_err(|d| vec![d])?;
        if loaded.manifest.applies_to(on) {
            return Ok(loaded);
        }
        let mut known = crate::layouts()
            .iter()
            .chain(candeo_device::definition::builtin())
            .copied();
        let fitting = known.find(|l| layout.is_none() && loaded.manifest.applies_to(l));
        if let Some(fitting) = fitting {
            return Self::load_on(loaded.compiled, fitting).map_err(|d| vec![d]);
        }
        let on = match layout {
            Some(_) => "this device does not suit this effect",
            None => "no device Candeo knows suits this effect",
        };
        loaded.misfit = Some(Diagnostic {
            step: Step::Load,
            line: None,
            column: None,
            message: format!("{on}: see its kinds, requires and inputs"),
        });
        Ok(loaded)
    }

    fn load_on(
        compiled: candeo_compiler::Compiled,
        layout: &'static Layout,
    ) -> Result<Self, Diagnostic> {
        let budget = Rc::new(Budget::default());
        budget.grant(LOAD_BUDGET);
        let (rt, ctx) = super::prepare_budgeted(&compiled.js, layout, &budget).map_err(|e| {
            let granted = format!("{} s to load", LOAD_BUDGET.as_secs());
            located(Step::Load, e, &compiled, &budget, "the module", &granted)
        })?;
        let manifest = ctx
            .with(|ctx| ctx.globals().get::<_, String>("__candeo_manifest"))
            .map_err(|e| format!("unreadable manifest: {e}"))
            .and_then(|raw| crate::storage::manifest_of(&raw))
            .map_err(|message| Diagnostic {
                step: Step::Load,
                line: None,
                column: None,
                message,
            })?;
        Ok(Self {
            ctx,
            _rt: rt,
            budget,
            compiled,
            manifest,
            layout,
            misfit: None,
            before: None,
        })
    }

    pub(crate) fn misfit(&self) -> Option<&Diagnostic> {
        self.misfit.as_ref()
    }

    pub(crate) fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    pub(crate) fn layout(&self) -> &'static Layout {
        self.layout
    }

    /// The frame at `at`, in ms, as raw bytes. The instants asked for never go
    /// back: an effect keeping state sees time pass, as in a loop.
    pub(crate) fn frame(
        &mut self,
        at: u32,
        params: &str,
        bindings: &Bindings,
        inputs: &Simulated,
    ) -> Result<Vec<u8>, Diagnostic> {
        let time = f64::from(at) / 1000.0;
        // What the signals hold is given for ever: no instant of theirs matters.
        let (mut bound, held) =
            inputs
                .signals
                .frame_inputs(bindings, self.manifest.reads_signals, 0);
        let heard = inputs.sound.as_ref().map(|s| s.heard(self.before, at));
        self.before = Some(at);
        let levels = super::sound_bound(bindings, heard.as_ref().unwrap_or(&Frame::SILENT));
        bound = super::with_levels(&bound, levels);
        let levels = super::system_bound(bindings, |s| inputs.system.level(s, PREVIEW_MOST_WATTS));
        bound = super::with_levels(&bound, levels);

        self.budget.grant(FRAME_BUDGET);
        let rendered = super::render_with(
            &self.ctx,
            time,
            (time * f64::from(super::FPS)).round() as u32,
            &FrameInputs {
                params,
                presses: &if self.manifest.reads_keys {
                    self.pressed(&inputs.presses, at, time)
                } else {
                    String::new()
                },
                clock_ms: inputs.clock_ms + f64::from(at),
                bound: &bound,
                signals: &held,
                audio: &heard.map(Frame::to_json).unwrap_or_default(),
                system: &inputs.system.to_json(PREVIEW_MOST_WATTS),
            },
            self.layout.led_count(),
        );
        rendered.map_err(|e| {
            let granted = format!("{} ms per frame", FRAME_BUDGET.as_millis());
            located(
                Step::Render,
                e,
                &self.compiled,
                &self.budget,
                "the effect",
                &granted,
            )
        })
    }

    /// The presses an effect sees at `at`, through what gives it real ones: the
    /// same age limit, the same number, both arms of an ISO Enter.
    fn pressed(&self, presses: &[(u16, u32)], at: u32, time: f64) -> String {
        let start = Instant::now();
        let when = |ms: u32| start + Duration::from_millis(u64::from(ms));
        let mut seen: Vec<(u32, Press)> = presses
            .iter()
            .filter(|&&(_, ms)| ms <= at && Duration::from_millis(u64::from(at - ms)) <= KEEP_FOR)
            .filter_map(|&(light, ms)| {
                let press = Press {
                    at: when(ms),
                    scancode: self.layout.key(light)?.scancode,
                    device: None,
                };
                Some((ms, press))
            })
            .collect();
        seen.sort_by_key(|&(ms, _)| ms);
        let last: Vec<Press> = seen
            .iter()
            .skip(seen.len().saturating_sub(KEEP_AT_MOST))
            .map(|&(_, press)| press)
            .collect();
        positions(self.layout).to_json(&last, when(at), time)
    }
}

/// What checking an effect says.
pub(crate) struct Check {
    /// What the module declares, once it loads.
    pub manifest: Option<Manifest>,
    pub diagnostics: Vec<Diagnostic>,
}

/// A few seconds of an effect, drawn apart.
pub(crate) struct Drawing {
    /// The lights it was drawn on.
    pub layout: &'static Layout,
    /// One frame every [`DRAWN_EVERY`] ms, as raw bytes.
    pub frames: Vec<Vec<u8>>,
}

/// How far apart a drawing's frames are, in ms, and how many it has: long enough
/// to see an effect move, little enough to draw before showing it.
pub(crate) const DRAWN_EVERY: u32 = 100;
const DRAWN: u32 = 40;

/// Draws an effect with `params` over its defaults and `bindings`, on `layout`
/// or on the device a check would take, reading the inputs of a check. Every
/// problem met is in the error: an effect that trips at one instant has no
/// drawing. `cancelled` stops it between two frames.
pub(crate) fn draw(
    source: &str,
    layout: Option<&'static Layout>,
    params: Option<&serde_json::Map<String, serde_json::Value>>,
    bindings: &Bindings,
    cancelled: impl Fn() -> bool,
) -> Result<Drawing, Vec<Diagnostic>> {
    let mut loaded = Loaded::load(source, layout)?;
    if let Some(misfit) = loaded.misfit {
        return Err(vec![misfit]);
    }
    let params = crate::storage::starting_params(&loaded.manifest, params);
    let params = serde_json::Value::Object(params).to_string();
    let inputs = made_up(loaded.layout);
    let mut frames = Vec::with_capacity(DRAWN as usize);
    let mut problems = Vec::new();
    for at in (0..DRAWN).map(|n| n * DRAWN_EVERY) {
        if cancelled() {
            break;
        }
        match loaded.frame(at, &params, bindings, &inputs) {
            Ok(frame) => frames.push(frame),
            Err(problem) if problems.contains(&problem) => {}
            Err(problem) => problems.push(problem),
        }
    }
    if problems.is_empty() {
        Ok(Drawing {
            layout: loaded.layout,
            frames,
        })
    } else {
        Err(problems)
    }
}

/// The instants a check renders, in ms: at rest, then around [`EVENT`].
const CHECKED: [u32; 5] = [0, 250, 1000, 1250, 2500];

/// When a check presses a key and lands a beat, for an effect reading them:
/// code that only runs on a press fails here rather than under someone's
/// fingers.
const EVENT: u32 = 1000;

/// What a check gives an effect to read: a key pressed and a beat at
/// [`EVENT`], and a steady sound.
fn made_up(layout: &'static Layout) -> Simulated {
    let pressed = super::keys_in_order(layout)
        .map(|(_, _, key)| key)
        .find(|key| key.scancode != candeo_device::NO_SCANCODE);
    Simulated {
        presses: pressed.map(|key| (key.index, EVENT)).into_iter().collect(),
        sound: Some(Sound {
            level: 0.5,
            peak: 0.5,
            bands: [0.5; BANDS],
            beats: vec![EVENT],
        }),
        ..Simulated::default()
    }
}

/// Checks an effect as the library would, then renders a few frames with its
/// default settings. Writes nothing, caches nothing.
pub(crate) fn check(source: &str, layout: Option<&'static Layout>) -> Check {
    let mut loaded = match Loaded::load(source, layout) {
        Ok(loaded) => loaded,
        Err(diagnostics) => {
            return Check {
                manifest: None,
                diagnostics,
            }
        }
    };
    if let Some(misfit) = loaded.misfit {
        return Check {
            manifest: Some(loaded.manifest),
            diagnostics: vec![misfit],
        };
    }
    let defaults = crate::storage::starting_params(&loaded.manifest, None);
    let params = serde_json::Value::Object(defaults).to_string();
    let inputs = made_up(loaded.layout);
    let mut diagnostics = Vec::new();
    for at in CHECKED {
        if let Err(problem) = loaded.frame(at, &params, &Bindings::new(), &inputs) {
            if !diagnostics.contains(&problem) {
                diagnostics.push(problem);
            }
        }
    }
    Check {
        manifest: Some(loaded.manifest),
        diagnostics,
    }
}

/// An engine error, brought back to where its author wrote it.
fn located(
    step: Step,
    error: String,
    compiled: &candeo_compiler::Compiled,
    budget: &Budget,
    subject: &str,
    granted: &str,
) -> Diagnostic {
    let place = thrown_at(&error).and_then(|(line, column)| compiled.original(line, column));
    // The stack names the engine's own modules and the compiled file's lines:
    // the place found in it is what the author can use.
    let said = error.split("\n    at ").next().unwrap_or_default();
    let said = said.strip_prefix("loading the effect: ").unwrap_or(said);
    let said = said.strip_prefix("Error: ").unwrap_or(said).trim();
    Diagnostic {
        step,
        line: place.map(|(line, _)| line),
        column: place.map(|(_, column)| column),
        message: super::name_the_cause(said.to_owned(), budget, subject, granted),
    }
}

/// Where in the compiled module an error was thrown, or the call that led to
/// it: the first place its stack names in the module `effect`.
fn thrown_at(error: &str) -> Option<(u32, u32)> {
    error
        .lines()
        .filter(|line| line.trim_start().starts_with("at "))
        .find_map(|line| {
            let place = line.trim_end().trim_end_matches(')');
            let (rest, column) = place.rsplit_once(':')?;
            let (module, line) = rest.rsplit_once(':')?;
            module
                .rsplit([' ', '('])
                .next()
                .is_some_and(|m| m == "effect")
                .then_some(())?;
            Some((line.parse().ok()?, column.parse().ok()?))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn loaded(source: &str) -> Loaded {
        Loaded::load(source, None).unwrap_or_else(|d| panic!("{d:?}"))
    }

    fn problem(source: &str) -> Diagnostic {
        let mut found = check(source, None).diagnostics;
        assert_eq!(found.len(), 1, "{found:?}");
        found.remove(0)
    }

    /// The colour of one light in a frame.
    fn at(bytes: &[u8], light: u16) -> [u8; 3] {
        let from = usize::from(light) * 3;
        bytes[from..from + 3].try_into().unwrap()
    }

    /// Each step names itself, and a runtime error is placed in the TypeScript,
    /// not in the JavaScript it became: here an interface, gone once compiled,
    /// and an accent, two bytes for one column.
    #[test]
    fn each_step_reports_where_the_source_is_wrong() {
        let size = "/".repeat(candeo_compiler::MAX_SOURCE_BYTES + 1);
        assert_eq!(problem(&size).step, Step::Size);

        let syntax = problem("export default { render( {} }");
        assert_eq!((syntax.step, syntax.line), (Step::Syntax, Some(1)));

        let unsupported = problem("class A { accessor x = 1 }\nexport default { render() {} }");
        assert_eq!(
            (unsupported.step, unsupported.line, unsupported.column),
            (Step::Unsupported, Some(1), Some(11))
        );

        let import = problem("import _ from 'lodash'\n_()\nexport default { render() {} }");
        assert_eq!((import.step, import.line), (Step::Import, Some(1)));

        let load = problem(
            "interface Gone { a: number }\n\nconst nothing: any = null\nnothing.missing\nexport default { render() {} }",
        );
        assert_eq!((load.step, load.line), (Step::Load, Some(4)), "{load:?}");
        assert_eq!(load.message, "cannot read property 'missing' of null");

        let version = problem("export default { apiVersion: 9, render() {} }");
        assert_eq!((version.step, version.line), (Step::Load, None));
        assert!(version.message.contains("version 9"), "{version:?}");

        let render = problem(
            "interface Gone { a: number }\n\nexport default {\n  render({ params }: any) {\n    const é = 'été'; params.colour.r\n  },\n}",
        );
        assert_eq!(
            (render.step, render.line, render.column),
            (Step::Render, Some(5), Some(22)),
            "{render:?}"
        );
        assert_eq!(render.message, "cannot read property 'r' of undefined");
    }

    /// An error thrown by a helper of the API is placed at the call the effect
    /// makes, the only line its author can change.
    #[test]
    fn an_error_in_the_api_is_placed_at_the_call() {
        let found = problem(
            "import { center } from '@candeo/effects-api'\nexport default {\n  render() {\n    center({ index: 3 } as any)\n  },\n}",
        );
        assert_eq!((found.step, found.line), (Step::Render, Some(4)));
    }

    #[test]
    fn a_loop_that_never_ends_is_stopped_and_named() {
        let found = problem("export default { render() { for (;;) {} } }");
        assert_eq!(found.step, Step::Render);
        assert!(found.message.contains("computing time"), "{found:?}");

        let found = problem("for (;;) {}\nexport default { render() {} }");
        assert_eq!(found.step, Step::Load);
        assert!(found.message.contains("computing time"), "{found:?}");
    }

    /// Code that runs only once a key is pressed, or on a beat, is run by the
    /// check too.
    #[test]
    fn a_check_presses_a_key_and_lands_a_beat() {
        let on_press = problem(
            "export default { inputs: ['keys'], render({ presses }: any) {\n if (presses.length) null!.x\n} }",
        );
        assert_eq!((on_press.step, on_press.line), (Step::Render, Some(2)));
        let on_beat = problem(
            "export default { inputs: ['audio'], render({ audio }: any) {\n if (audio.beat) null!.x\n} }",
        );
        assert_eq!((on_beat.step, on_beat.line), (Step::Render, Some(2)));
    }

    #[test]
    fn every_shipped_effect_passes_the_check() {
        for shipped in &crate::shipped::ALL {
            let found = check(shipped.source, None);
            assert_eq!(found.diagnostics, [], "{}", shipped.name);
            assert!(found.manifest.is_some(), "{}", shipped.name);
        }
    }

    /// An effect for zones alone is loaded on a device that has some, unless a
    /// layout is asked for.
    #[test]
    fn an_effect_is_judged_on_lights_it_is_for() {
        let zones = "export default { kinds: ['zones'], render() {} }";
        assert_eq!(loaded(zones).layout().lights, candeo_device::Lights::Zones);
        assert_eq!(check(zones, None).diagnostics, []);
        // Not on the lights asked for, nor on any when it contradicts itself:
        // said, with what it declares.
        let keyed = "export default { kinds: ['zones'], inputs: ['keys'], render() {} }";
        for (source, on) in [(zones, Some(crate::default_layout())), (keyed, None)] {
            let checked = check(source, on);
            assert_eq!(checked.manifest.unwrap().kinds, ["zones"]);
            assert_eq!(checked.diagnostics.len(), 1);
            assert!(checked.diagnostics[0].message.contains("suit"));
        }
    }

    /// The made-up inputs reach the effect as the real ones would: a press on
    /// its key until it is 10 seconds old, and never before it happens; the
    /// clock going on; a bound setting, a beat for one frame.
    #[test]
    fn made_up_inputs_reach_the_effect() {
        let mut effect = loaded(
            "export default {
               inputs: ['keys', 'clock', 'signals', 'audio', 'system'],
               params: { level: { kind: 'number', label: 'L', min: 0, max: 200, default: 10 } },
               render({ frame, presses, clock, signals, audio, system, params, layout }: any) {
                 for (const p of presses) frame.set(p.key, { r: 255, g: 0, b: 0 })
                 const [a, b, c, d] = layout.keys
                 frame.set(b, { r: clock.seconds, g: signals.build === 'ok' ? 7 : 0, b: params.level })
                 frame.set(c, { r: audio.beat ? 9 : 0, g: audio.level * 100, b: system.memory * 100 })
               },
             }",
        );
        let first = super::super::keys_in_order(effect.layout())
            .map(|(_, _, k)| k.index)
            .collect::<Vec<_>>();
        let mut signals = Store::default();
        signals
            .apply(&serde_json::json!({ "build": "ok" }), Some(0), 0)
            .unwrap();
        let inputs = Simulated {
            presses: vec![(first[0], 500)],
            clock_ms: 0.0,
            signals,
            sound: Some(Sound {
                level: 0.5,
                peak: 0.5,
                bands: [0.0; BANDS],
                beats: vec![400],
            }),
            system: crate::system::Reading {
                memory: Some(0.25),
                ..Default::default()
            },
        };
        let bindings = Bindings::from([("level".to_owned(), "system:memory".to_owned())]);
        let mut frame = |ms| {
            effect
                .frame(ms, r#"{"level":10}"#, &bindings, &inputs)
                .unwrap()
        };
        let before = frame(0);
        assert_eq!(at(&before, first[0]), [0, 0, 0], "not pressed yet");
        assert_eq!(at(&before, first[1]), [0, 7, 50], "a quarter of 0 to 200");
        assert_eq!(at(&before, first[2]), [0, 50, 25]);
        let after = frame(3500);
        assert_eq!(at(&after, first[0]), [255, 0, 0]);
        assert_eq!(at(&after, first[1])[0], 3, "the clock goes on");
        assert_eq!(at(&after, first[2])[0], 9, "the beat since the last frame");
        assert_eq!(at(&frame(3600), first[2])[0], 0, "one beat, one frame");
        assert_eq!(at(&frame(10_501), first[0]), [0, 0, 0], "too old");
    }

    /// An effect that does not declare a key input is not handed presses,
    /// simulated or not.
    #[test]
    fn presses_need_the_input_declared() {
        let mut effect = loaded(
            "export default { render({ frame, presses }: any) { if (presses.length) frame.fill({ r: 255, g: 0, b: 0 }) } }",
        );
        let inputs = Simulated {
            presses: vec![(crate::default_layout().keys[0].index, 0)],
            ..Simulated::default()
        };
        let frame = effect.frame(100, "{}", &Bindings::new(), &inputs).unwrap();
        assert!(frame.iter().all(|&b| b == 0));
    }
}
