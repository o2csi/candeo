//! The calls, in Candeo: the functions the window's commands call, on the main
//! thread (`docs/design/mcp-server.md` §2.8).
//!
//! Synchronous commands run on the main thread, and `write_settings` keeps a
//! fixed temporary name because of it (`storage.rs`): a tool running on a tokio
//! thread would break that. Reads go the same way, since some of them write
//! back what they learn, and one rule is simpler than a list of exceptions.

use candeo_device::Layout;
use serde_json::{Map, Value};
use tauri::{AppHandle, Emitter, Manager};

use super::changes::{Candeo, Changed};
use super::server::{Domain, Host};
use super::views::{
    self, AutomationsView, CheckView, DevicesView, EffectSourceView, EffectView, EffectsView,
    LayoutView, PresetsView, SavedEffectView, SignalsView,
};
use crate::failure::Failure;
use crate::language::Language;
use crate::runtime::Bindings;
use crate::storage::{self, EffectKey};
use crate::{activity, runtime, AppState, DeviceRef, LayoutInfo, Scope};

/// Candeo, as the server's host: each read is sent to the main thread, and its
/// answer back.
pub(crate) struct AppHost(pub AppHandle);

impl Host for AppHost {
    type Domain = AppDomain;

    async fn with<T, F>(&self, read: F) -> Result<T, Failure>
    where
        T: Send + 'static,
        F: FnOnce(&Self::Domain) -> Result<T, Failure> + Send + 'static,
    {
        let (answer, answered) = tokio::sync::oneshot::channel();
        let app = self.0.clone();
        self.0
            .run_on_main_thread(move || {
                let _ = answer.send(read(&AppDomain(app)));
            })
            .map_err(|e| Failure::unexpected(format!("main thread unreachable: {e}")))?;
        answered
            .await
            .map_err(|_| Failure::unexpected("the main thread dropped a read"))?
    }
}

/// The calls, on the main thread.
pub(crate) struct AppDomain(AppHandle);

impl AppDomain {
    fn settings(&self) -> Result<storage::Settings, Failure> {
        storage::store(&self.0)?.read_settings()
    }

    fn entry(&self, id: &str) -> Result<storage::EffectEntry, Failure> {
        entry(&storage::store(&self.0)?, id)
    }
}

pub(super) fn entry(store: &storage::Store, id: &str) -> Result<storage::EffectEntry, Failure> {
    store
        .list_effects()?
        .into_iter()
        .find(|e| e.id == id)
        .ok_or_else(|| Failure::new("effectNotFound").with("name", id))
}

/// A device's layout, one built in for another machine included: a preview runs
/// on such a device when the effect suits none here, and names it.
pub(super) fn known(device: DeviceRef) -> Result<&'static Layout, Failure> {
    crate::find_layout(device).or_else(|unknown| {
        let mut builtin = candeo_device::definition::builtin().iter().copied();
        builtin.find(|l| DeviceRef::of(l) == device).ok_or(unknown)
    })
}

/// A device's lights, or one region's.
pub(super) fn lights(
    layout: &'static Layout,
    region: Option<&str>,
) -> Result<&'static Layout, Failure> {
    let Some(id) = region else {
        return Ok(layout);
    };
    layout.region(id).map(|r| r.layout).ok_or_else(|| {
        let detail = format!("{} has no region “{id}”", DeviceRef::of(layout));
        Failure::new("mcpInvalidArguments").with("detail", detail)
    })
}

pub(super) fn saved(entry: storage::EffectEntry, hash: String) -> SavedEffectView {
    let view = EffectView::from(entry);
    SavedEffectView {
        id: view.id,
        hash,
        state: view.state,
        diagnostics: Vec::new(),
    }
}

impl Candeo for AppDomain {
    fn store(&self) -> Result<storage::Store, Failure> {
        storage::store(&self.0)
    }

    fn opened(&self, device: DeviceRef) -> Option<&'static Layout> {
        crate::with_keyboard(&self.0.state::<AppState>(), device, |kb| Ok(kb.layout())).ok()
    }

    fn engine(&self) -> Vec<runtime::DeviceEngineStatus> {
        runtime::engine_status(self.0.clone(), self.0.state::<AppState>()).devices
    }

    fn start(
        &self,
        device: DeviceRef,
        part: Scope,
        start: runtime::EffectStart,
    ) -> Result<(), Failure> {
        runtime::start_on(&self.0, device, part, start)
    }

    fn end_rules(&self, device: DeviceRef) {
        crate::automations::dismiss(&self.0, device);
    }

    fn go_dark(&self, device: DeviceRef, part: Scope, interrupted: bool) -> Result<(), Failure> {
        runtime::go_dark(&self.0, device, part, interrupted)
    }

    fn stop_everywhere(&self, effect: &str) -> Vec<DeviceRef> {
        self.0.state::<AppState>().engine.stop_everywhere(effect)
    }

    fn reveal(&self) -> Result<(), Failure> {
        crate::single_instance::reveal(&self.0).map_err(Failure::unexpected)
    }

    fn changed(&self, what: Changed<'_>) {
        let (part, effect) = match what {
            Changed::Effects => ("effects", None),
            Changed::Presets => ("presets", None),
            Changed::Applied => ("applied", None),
            Changed::Deleted(id) => ("deleted", Some(id)),
            // Settings follows this one, as it follows who is connected.
            Changed::Asking => {
                let _ = self.0.emit(super::CHANGED, ());
                return;
            }
        };
        let change = super::LibraryChange { part, effect };
        let _ = self.0.emit(super::LIBRARY_CHANGED, change);
        if matches!(what, Changed::Applied | Changed::Deleted(_)) {
            crate::tray::notify_state_changed(&self.0);
        }
    }

    fn record(
        &self,
        device: DeviceRef,
        region: Option<&str>,
        change: activity::Change,
        cause: activity::Cause,
    ) {
        activity::record(&self.0, device, region, change, cause);
    }
}

impl Domain for AppDomain {
    fn devices(&self) -> Result<DevicesView, Failure> {
        // English: the model reads it, as an effect's author reads TypeScript's
        // diagnostics (§4.1).
        let devices = crate::device_infos(&self.0, &self.0.state::<AppState>(), Language::En)?;
        Ok(views::devices_view(
            &devices,
            &self.engine(),
            &self.settings()?,
        ))
    }

    fn layout(&self, device: Option<DeviceRef>) -> Result<LayoutView, Failure> {
        let layout = match device {
            None => LayoutInfo::from(crate::default_layout()),
            Some(device) => crate::get_layout(self.0.state::<AppState>(), device)
                .or_else(|_| known(device).map(LayoutInfo::from))?,
        };
        Ok(layout.into())
    }

    fn effects(&self) -> Result<EffectsView, Failure> {
        let effects = storage::store(&self.0)?.list_effects()?;
        Ok(EffectsView {
            effects: effects.into_iter().map(EffectView::from).collect(),
        })
    }

    fn effect(&self, id: &str) -> Result<EffectSourceView, Failure> {
        let key = EffectKey::parse(id)?;
        let source = storage::store(&self.0)?.effect_source(&key)?;
        Ok(EffectSourceView {
            effect: self.entry(id)?.into(),
            source,
        })
    }

    fn presets(&self, effect: Option<&str>) -> Result<PresetsView, Failure> {
        Ok(views::presets_view(&self.settings()?, effect))
    }

    fn automations(&self) -> Result<AutomationsView, Failure> {
        Ok(views::automations_view(&self.settings()?, &self.engine()))
    }

    fn check_automation(&self, rule: &serde_json::Value) -> Result<CheckView, Failure> {
        let known: Vec<DeviceRef> = crate::layouts().iter().map(|l| DeviceRef::of(l)).collect();
        Ok(views::check_view(rule, &known, &chrono::Local::now()))
    }

    fn signals(&self) -> Result<SignalsView, Failure> {
        let receiving = self.settings()?.signals.enabled;
        let held = crate::signals::list_signals(self.0.clone());
        let now = chrono::Local::now().timestamp_millis();
        Ok(views::signals_view(receiving, &held, now))
    }

    fn target(&self, device: DeviceRef, region: Option<&str>) -> Result<&'static Layout, Failure> {
        let state = self.0.state::<AppState>();
        let layout = crate::with_keyboard(&state, device, |kb| Ok(kb.layout()))
            .or_else(|_| known(device))?;
        lights(layout, region)
    }

    fn save_effect(&self, name: &str, source: &str) -> Result<SavedEffectView, Failure> {
        // Not the window's commands: compiling there resumes an effect that
        // waited for it, and nothing here lights up.
        let added = storage::store(&self.0)?.add_effect(name, source);
        // In the library as soon as its file is, whatever compiling says.
        self.changed(Changed::Effects);
        let (entry, hash) = added?;
        Ok(saved(entry, hash))
    }

    fn save_preset(
        &self,
        effect: &str,
        name: &str,
        values: &Map<String, Value>,
        bindings: Bindings,
    ) -> Result<PresetsView, Failure> {
        let manifest = self.entry(effect)?.manifest;
        let values = super::authoring::settings_of(&manifest, values, &bindings)?;
        crate::presets::save_preset(self.0.clone(), effect.into(), name.into(), values, bindings)?;
        self.changed(Changed::Presets);
        self.presets(Some(effect))
    }

    fn rename_preset(&self, effect: &str, from: &str, to: &str) -> Result<PresetsView, Failure> {
        crate::presets::rename_preset(self.0.clone(), effect.into(), from.into(), to.into())?;
        self.changed(Changed::Presets);
        self.presets(Some(effect))
    }
}
