//! What rules draw over a device (`docs/design/composition.md` §3.6): effects
//! composed after every stack, under no layer of the device's own.
//!
//! A **wanted list**, not commands. The scheduler says which overlays belong to
//! a device; whichever loop runs there reads the list at every frame, loads
//! what it lacks and drops the rest. Nothing is started nor given back, so an
//! overlay outlives the loop under it and never touches a base or a layer.
//!
//! # What is late is not drawn
//!
//! A list takes time to make: rules, signals and effects are read first. If
//! *Resume*, the deletion or renaming of an effect or the closing of the device
//! comes in between, the list is out of date before it is handed over. Each of them
//! moves the table's **epoch** on; [`Table::set`] refuses a list whose epoch,
//! taken before anything was read, is not the current one. On its side the loop
//! reads the table a last time as the device takes a frame: if an overlay in it
//! is no longer wanted, it writes the frame without that one. Only the frame the
//! device is taking as one ends still shows it, and none after it.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use super::composition::Refusal;
use super::{LayerLoad, LayerStart, Part, PartShared};
use crate::DeviceRef;

/// Overlays drawn on one device at most (§3.7).
pub const MAX_OVERLAYS: usize = 4;

/// One overlay of one device: its effect, resolved on the device's layout, and
/// what became of it. The scheduler, the table and the loop hold the same one,
/// and compare it by address: an overlay with another effect, mask or look is
/// another overlay.
pub struct Overlay {
    pub(super) load: LayerLoad,
    pub(super) shared: Arc<PartShared>,
    drawn: AtomicBool,
}

impl Overlay {
    /// `start`, named by its rule, on the whole of `device`: a split device's
    /// regions are its base and layers' affair.
    pub fn new(
        device: &'static candeo_device::Layout,
        start: LayerStart,
    ) -> Result<Arc<Self>, Refusal> {
        let load = LayerLoad::of(device, None, start)?;
        let shared = PartShared::new(None, Some(load.id.clone()), load.look.clone(), &load.start);
        Ok(Arc::new(Self {
            load,
            shared: Arc::new(shared),
            drawn: AtomicBool::new(false),
        }))
    }

    /// The effect it runs, under the name it bears now.
    pub fn effect(&self) -> String {
        self.shared.effect_id().unwrap_or_default()
    }

    /// Composed in the last frame of the device's loop, rather than waiting for
    /// one.
    pub fn drawn(&self) -> bool {
        self.drawn.load(Ordering::Relaxed)
    }

    /// Drawn, without a loop to do it.
    #[cfg(test)]
    pub(crate) fn draw(&self) {
        self.drawn.store(true, Ordering::Relaxed);
    }

    /// Stopped as after too many failures, without a loop to run it.
    #[cfg(test)]
    pub(crate) fn fail(&self) {
        self.shared.stopped.store(true, Ordering::Relaxed);
    }

    /// It did not load, or failed too many times running: it draws nothing any
    /// more.
    pub fn failed(&self) -> bool {
        !self.shared.running()
    }
}

/// The overlays wanted on each device, the first on top.
#[derive(Default)]
pub struct Table(Mutex<Wanted>);

#[derive(Default)]
struct Wanted {
    epoch: u64,
    devices: HashMap<DeviceRef, Vec<Arc<Overlay>>>,
}

impl Table {
    /// Taken before reading what a list is made from: see the module.
    pub fn epoch(&self) -> u64 {
        self.0.lock().unwrap().epoch
    }

    /// The overlays wanted on `device`, unless something ended overlays since
    /// `epoch`; says whether they were taken.
    pub fn set(&self, epoch: u64, device: DeviceRef, overlays: Vec<Arc<Overlay>>) -> bool {
        let mut wanted = self.0.lock().unwrap();
        if wanted.epoch != epoch {
            return false;
        }
        if overlays.is_empty() {
            wanted.devices.remove(&device);
        } else {
            wanted.devices.insert(device, overlays);
        }
        true
    }

    pub fn of(&self, device: DeviceRef) -> Vec<Arc<Overlay>> {
        let wanted = self.0.lock().unwrap();
        wanted.devices.get(&device).cloned().unwrap_or_default()
    }

    /// `device` has none any more, nor will it from a list being made.
    pub fn clear(&self, device: DeviceRef) {
        let mut wanted = self.0.lock().unwrap();
        wanted.epoch += 1;
        wanted.devices.remove(&device);
    }

    /// No device draws `effect` any more, nor will from a list being made.
    pub(super) fn forget(&self, effect: &str) {
        let mut wanted = self.0.lock().unwrap();
        wanted.epoch += 1;
        for overlays in wanted.devices.values_mut() {
            overlays.retain(|o| o.effect() != effect);
        }
    }

    /// The overlays drawing `from` go on under its new name. A list being made
    /// was read under the old one.
    pub(super) fn rename(&self, from: &str, to: &str) {
        let mut wanted = self.0.lock().unwrap();
        wanted.epoch += 1;
        for overlay in wanted.devices.values().flatten() {
            overlay.shared.rename(from, to);
        }
    }
}

/// An overlay on its loop's thread.
struct Running {
    overlay: Arc<Overlay>,
    part: Part,
    /// Its clock runs: it is about to render, or did.
    begun: bool,
}

/// The loop's side: what it loaded, and what its last frame showed.
#[derive(Default)]
pub(super) struct Over {
    running: Vec<Running>,
    /// The overlays of the last frame composed, bottom to top.
    shown: Vec<Arc<Overlay>>,
}

impl Over {
    /// Drops what `wanted` no longer holds and loads the first it lacks, false
    /// when it lacks none: one a call, so that a command waiting for the loop
    /// waits for one load. Says nothing of a failure but in the log and on the
    /// overlay.
    pub fn follow(&mut self, wanted: &[Arc<Overlay>], inputs: &super::Inputs) -> bool {
        self.running
            .retain(|r| wanted.iter().any(|o| Arc::ptr_eq(o, &r.overlay)));
        let missing = wanted
            .iter()
            .find(|o| !o.failed() && !self.running.iter().any(|r| Arc::ptr_eq(o, &r.overlay)));
        let Some(overlay) = missing else {
            // Together, now that all are there: the load of one is not in the
            // time of another.
            for running in self.running.iter_mut().filter(|r| !r.begun) {
                running.part.begin(inputs);
                running.begun = true;
            }
            return false;
        };
        let load = &overlay.load;
        let effect = overlay.effect();
        if effect != load.start.effect_id {
            overlay.shared.stopped.store(true, Ordering::Relaxed);
            tracing::warn!(
                rule = %load.id,
                effect = %load.start.effect_id,
                "a rule's layer not started: its effect was renamed {effect}"
            );
            return true;
        }
        let loaded = Part::load(
            Arc::clone(&overlay.shared),
            load.layout,
            Some(load.owns.clone()),
            &load.start.js,
            inputs,
        );
        match loaded {
            Ok(mut part) => {
                part.span = tracing::info_span!("overlay", rule = %load.id, effect = %effect);
                tracing::info!(rule = %load.id, effect, "a rule's layer started");
                self.running.push(Running {
                    overlay: Arc::clone(overlay),
                    part,
                    begun: false,
                });
            }
            Err(e) => {
                overlay.shared.stopped.store(true, Ordering::Relaxed);
                let error = super::loggable(&e, overlay.shared.private());
                tracing::error!(rule = %load.id, effect, "a rule's layer not started: {error}");
            }
        }
        true
    }

    /// Runs none any more: a stack with nothing left to draw them over.
    pub fn leave(&mut self) {
        self.running.clear();
    }

    /// A frame of each; whether one rendered. One that failed too many times
    /// running goes, with why in the log.
    pub fn render(
        &mut self,
        inputs: &super::Inputs,
        keyboard: Option<(u16, u16)>,
        frame_len: usize,
    ) -> bool {
        let mut rendered = false;
        self.running
            .retain_mut(|r| match r.part.frame(inputs, keyboard, frame_len) {
                super::Outcome::Rendered => {
                    rendered = true;
                    true
                }
                super::Outcome::Failed => true,
                super::Outcome::Stopped(e) => {
                    let _in = r.part.span.enter();
                    tracing::error!(
                        failures = super::MAX_CONSECUTIVE_ERRORS,
                        "a rule's layer stopped after {} consecutive failures, the rest of the \
                         device going on: {}",
                        super::MAX_CONSECUTIVE_ERRORS,
                        super::loggable(&e, r.part.shared.private())
                    );
                    false
                }
            });
        rendered
    }

    /// Settles what the frame being composed shows — what runs, has drawn and
    /// is still in `wanted` — and says whether it differs from the last one.
    pub fn show(&mut self, wanted: &[Arc<Overlay>]) -> bool {
        let shown: Vec<Arc<Overlay>> = wanted
            .iter()
            .rev()
            .filter(|o| self.part(o).is_some_and(|p| p.last.is_some()))
            .cloned()
            .collect();
        let same = shown.len() == self.shown.len()
            && shown
                .iter()
                .zip(&self.shown)
                .all(|(a, b)| Arc::ptr_eq(a, b));
        if !same {
            self.put_out();
            for overlay in &shown {
                overlay.drawn.store(true, Ordering::Relaxed);
            }
            self.shown = shown;
        }
        !same
    }

    /// What the frame shows, bottom to top.
    pub fn drawn(&self) -> impl Iterator<Item = super::Drawn<'_>> {
        self.shown.iter().filter_map(|overlay| {
            let look = &overlay.load.look;
            Some(super::Drawn {
                owns: Some(&overlay.load.owns),
                bytes: self.part(overlay)?.last.as_deref(),
                blend: look.blend,
                alpha: look.alpha(1.0),
            })
        })
    }

    pub fn shows_any(&self) -> bool {
        !self.shown.is_empty()
    }

    /// Whether `wanted` still holds all that the frame shows.
    pub fn is_wanted(&self, wanted: &[Arc<Overlay>]) -> bool {
        self.shown
            .iter()
            .all(|o| wanted.iter().any(|w| Arc::ptr_eq(w, o)))
    }

    fn part(&self, overlay: &Arc<Overlay>) -> Option<&Part> {
        self.running
            .iter()
            .find(|r| Arc::ptr_eq(&r.overlay, overlay))
            .map(|r| &r.part)
    }

    fn put_out(&self) {
        for overlay in &self.shown {
            overlay.drawn.store(false, Ordering::Relaxed);
        }
    }
}

/// The loop ended: what it drew waits for the next one.
impl Drop for Over {
    fn drop(&mut self) {
        self.put_out();
    }
}
