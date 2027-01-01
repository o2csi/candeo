//! The MCP server one connection talks to (`docs/design/mcp-server.md` §4, §6):
//! the tools and the resources, over rmcp.
//!
//! Generic over a [`Host`], which runs the calls where the domain lives: the
//! main thread for Candeo, the test itself for the tests. So the whole protocol
//! side — schemas, errors, the bounds, the resources' URIs — is tested through
//! rmcp's own client, with no window and no device.
//!
//! Tools are listed and dispatched by hand rather than through rmcp's macros:
//! an argument of the wrong shape must come back as a tool error the model can
//! read and correct, never as a protocol error it does not see.
//!
//! Checking and previewing an effect run code: they go to a thread of their
//! own, neither the main one nor the runtime's (§2.8).

use std::borrow::Cow;
use std::collections::VecDeque;
use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::Engine;
use candeo_device::Layout;
use rmcp::model::{
    CacheScope, CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock,
    GetPromptRequestParams, GetPromptResponse, GetPromptResult, Implementation, JsonObject,
    ListPromptsResult, ListResourceTemplatesResult, ListResourcesResult, ListToolsResult,
    MetaObject, PaginatedRequestParams, Prompt, PromptArgument, PromptMessage, ProtocolVersion,
    ReadResourceRequestParams, ReadResourceResponse, ReadResourceResult, Resource,
    ResourceContents, ResourceTemplate, Role, ServerCapabilities, ServerConfig, Tool,
    ToolAnnotations,
};
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer, ServerHandler};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use tokio_util::sync::CancellationToken;

use super::authoring::{self, Preview, PreviewInput, PreviewView, ValidateInput, ValidationView};
use super::changes::{
    self, ApplyInput, Caller, Candeo, Confirmed, DeleteEffectInput, DeletePresetInput, DeletedView,
    Plan, Prepared, StopInput, Unasked,
};
use super::request::{ended, Asking, Beat, Place};
use super::views::{
    AutomationsView, CheckView, DeviceView, DevicesView, EffectSourceView, EffectsApiView,
    EffectsView, LayoutView, PresetsView, SavedEffectView, SignalsView,
};
use super::Connections;
use crate::failure::Failure;
use crate::runtime::workbench::Diagnostic;
use crate::runtime::Bindings;
use crate::DeviceRef;

/// What the domain answers and does: each call is what one window command
/// reads or writes.
pub(crate) trait Domain: Candeo {
    fn devices(&self) -> Result<DevicesView, Failure>;
    /// `None`: the default layout, which a preview borrows without a device.
    fn layout(&self, device: Option<DeviceRef>) -> Result<LayoutView, Failure>;
    fn effects(&self) -> Result<EffectsView, Failure>;
    fn effect(&self, id: &str) -> Result<EffectSourceView, Failure>;
    fn presets(&self, effect: Option<&str>) -> Result<PresetsView, Failure>;
    fn automations(&self) -> Result<AutomationsView, Failure>;
    fn check_automation(&self, rule: &Value) -> Result<CheckView, Failure>;
    fn signals(&self) -> Result<SignalsView, Failure>;
    /// The lights to check or preview an effect on: a device's, or one region's.
    fn target(&self, device: DeviceRef, region: Option<&str>) -> Result<&'static Layout, Failure>;
    /// Adds an effect to the library, compiled; refused if its name is taken.
    fn save_effect(&self, name: &str, source: &str) -> Result<SavedEffectView, Failure>;
    /// Adds a preset; refused if its effect has one of that name.
    fn save_preset(
        &self,
        effect: &str,
        name: &str,
        values: &Map<String, Value>,
        bindings: Bindings,
    ) -> Result<PresetsView, Failure>;
    fn rename_preset(&self, effect: &str, from: &str, to: &str) -> Result<PresetsView, Failure>;
}

/// Where the calls run.
pub(crate) trait Host: Send + Sync + 'static {
    type Domain: Domain;
    fn with<T, F>(&self, call: F) -> impl Future<Output = Result<T, Failure>> + Send
    where
        T: Send + 'static,
        F: FnOnce(&Self::Domain) -> Result<T, Failure> + Send + 'static;
}

/// Calls a connection may make in a second (§4.1): the specification asks
/// servers to rate-limit, and no reading loop needs more.
pub(crate) const CALLS_PER_SECOND: usize = 20;

/// The longest message a connection may send: a source of 1 MiB fits four
/// times over, escaped as JSON (§4.1).
pub(crate) const MAX_MESSAGE: usize = 4 * 1024 * 1024;

/// How long the effects API's resources stay fresh: they change only with
/// Candeo. Everything else is read again each time.
const API_TTL_MS: u64 = 24 * 60 * 60 * 1000;

/// The installed effects API, its guide and its starting point: the files
/// themselves, embedded, never a copy that could drift (§6).
pub(crate) const API_DECLARATION: &str =
    include_str!("../../../../../packages/effects-api/src/index.ts");
pub(crate) const API_GUIDE: &str = include_str!("../../../../../packages/effects-api/src/guide.md");
const API_EXAMPLE: &str = include_str!("../../../../../packages/effects-api/src/example.ts");

const API_URI: &str = "candeo://effects-api";
const GUIDE_URI: &str = "candeo://effects-api/guide";
const EXAMPLE_URI: &str = "candeo://effects-api/example";
const STATE_URI: &str = "candeo://state";
const EFFECT_TEMPLATE: &str = "candeo://effects/{source}/{name}";
const LAYOUT_TEMPLATE: &str = "candeo://devices/{device}/layout";
const DEFAULT_LAYOUT_URI: &str = "candeo://devices/default/layout";

/// The example as a person's effect writes it: inside the package it imports
/// `./index`, which the engine does not resolve (`editor/template.ts`).
fn example() -> String {
    API_EXAMPLE.replace("'./index'", "'@candeo/effects-api'")
}

fn candeo_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// The longest assistant name kept: it is a label it chooses, shown and logged.
const MAX_NAME: usize = 64;

/// The name an assistant gives, made safe to show and log: printable, short.
pub(crate) fn assistant_name(given: &str) -> String {
    given
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_NAME)
        .collect::<String>()
        .trim()
        .to_owned()
}

// ---------------------------------------------------------------- inputs

#[derive(Deserialize, JsonSchema, Default)]
#[serde(deny_unknown_fields)]
struct NoInput {}

#[derive(Deserialize, JsonSchema, Default)]
#[serde(deny_unknown_fields)]
struct LayoutInput {
    /// The device whose layout to give; absent, the default layout, which
    /// effects are written and previewed against without a device.
    #[serde(default)]
    device: Option<DeviceRef>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct EffectsInput {
    /// Only the effects shipped with Candeo, or only the person's.
    #[serde(default)]
    kind: Option<KindFilter>,
}

#[derive(Deserialize, JsonSchema, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
enum KindFilter {
    Builtin,
    User,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct EffectInput {
    /// The effect's id, as `list_effects` gives it: `shipped:Rain`, `user:Rain`.
    id: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PresetsInput {
    /// Only this effect's presets, by its id.
    #[serde(default)]
    effect: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct CheckInput {
    /// The rule to check, as `list_automations` gives rules, with the program an
    /// `app` trigger waits for, which it leaves out.
    #[schemars(with = "crate::automations::resolver::Rule")]
    rule: Value,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SaveEffectInput {
    /// The effect's name, which becomes its file's: `Northern lights`. Shown to
    /// the person as it is, in the gallery.
    name: String,
    /// The effect's whole TypeScript module.
    source: String,
    /// Whether to write over the person's effect of that name, if there is one.
    /// Candeo then asks them.
    #[serde(default)]
    replace: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SavePresetInput {
    /// The effect's id: `shipped:Rain`, `user:Rain`.
    effect: String,
    /// The preset's name, as the person will read it.
    name: String,
    /// Settings' values, by name; the others take the effect's default.
    #[serde(default)]
    values: Map<String, Value>,
    /// Settings following something, by name: `signal:<name>`; `sound:` and one
    /// of `volume`, `beat`, `bass`, `mids`, `highs`, `tone`; `system:` and one of
    /// `cpu`, `memory`, `gpu`, `cpuTemp`, `gpuTemp`, `cpuPower`.
    #[serde(default)]
    bindings: Bindings,
    /// Whether to write over the effect's preset of that name, if there is one.
    /// Candeo then asks the person.
    #[serde(default)]
    replace: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct RenamePresetInput {
    /// The effect's id.
    effect: String,
    /// The preset's name now.
    from: String,
    to: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateEffectInput {
    description: String,
    #[serde(default)]
    device: Option<String>,
}

/// A refusal, as the model reads it (§4.1): the `Failure` code
/// (`errors.<code>` in the catalogs), its parameters, and its English text.
#[derive(Serialize, Debug, PartialEq)]
pub(crate) struct ToolError {
    pub code: String,
    pub params: std::collections::BTreeMap<String, String>,
    pub message: String,
    /// What is wrong in a source refused, and where.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub diagnostics: Vec<Diagnostic>,
}

/// What an assistant is told of a failure nobody can act on: its detail may name
/// a file, and a path is never handed out (§3.6).
const LOGGED: &str = "Candeo's log says what";

/// A failure as an assistant is told it: without what names a file or quotes
/// one, which the log keeps.
fn told(failure: &Failure) -> Failure {
    match failure.code {
        // Told already.
        _ if failure.params.values().any(|v| v == LOGGED) => failure.clone(),
        "unexpected" => {
            tracing::warn!("an assistant's call failed: {failure}");
            Failure::unexpected(LOGGED)
        }
        // Its detail may quote a value of the settings: kept out of the log too.
        "settingsUnreadable" => {
            tracing::warn!("an assistant's call failed: settings.json cannot be read");
            Failure::new("settingsUnreadable")
                .with("path", "settings.json")
                .with("detail", LOGGED)
        }
        _ => failure.clone(),
    }
}

impl From<&Failure> for ToolError {
    fn from(failure: &Failure) -> Self {
        let failure = told(failure);
        Self {
            code: failure.code.to_owned(),
            params: failure
                .params
                .iter()
                .map(|(k, v)| ((*k).to_owned(), v.clone()))
                .collect(),
            message: failure.to_string(),
            diagnostics: Vec::new(),
        }
    }
}

/// Why a call did nothing: a [`Failure`], and what is wrong in the source it was
/// given.
#[derive(Debug)]
pub(crate) struct Refusal {
    pub failure: Failure,
    pub diagnostics: Vec<Diagnostic>,
}

impl From<Failure> for Refusal {
    fn from(failure: Failure) -> Self {
        Self {
            failure,
            diagnostics: Vec::new(),
        }
    }
}

/// A tool error. Its JSON goes as text only: a client checking structured
/// content against the tool's output schema would find an error's shape wrong.
fn error_result(refusal: Refusal) -> CallToolResult {
    let error = ToolError {
        diagnostics: refusal.diagnostics,
        ..ToolError::from(&refusal.failure)
    };
    let json = serde_json::to_string(&error).unwrap_or_default();
    CallToolResult::error(vec![ContentBlock::text(json)])
}

fn structured(value: Value) -> CallToolResult {
    CallToolResult::structured(value)
}

fn arguments<T: for<'de> Deserialize<'de>>(arguments: &Option<JsonObject>) -> Result<T, Failure> {
    let value = Value::Object(arguments.clone().unwrap_or_default());
    serde_json::from_value(value).map_err(|e| Failure::new("mcpInvalidArguments").with("detail", e))
}

// ---------------------------------------------------------------- tools

/// One tool: its name, what the model reads of it, its input and output
/// schemas. It reads, and reaches nothing beyond the computer (§3.4); [`adding`]
/// says otherwise of the ones that write.
fn tool<I: JsonSchema + 'static, O: JsonSchema + 'static>(
    name: &'static str,
    title: &'static str,
    description: &'static str,
) -> Tool {
    Tool::new(name, description, Arc::new(JsonObject::new()))
        .with_title(title)
        .with_input_schema::<I>()
        .with_output_schema::<O>()
        .annotate(
            ToolAnnotations::with_title(title)
                .read_only(true)
                .destructive(false)
                .idempotent(true)
                .open_world(false),
        )
}

/// A tool that writes, and neither replaces nor deletes: a second identical call
/// finds the name taken, and is refused.
fn adding(mut tool: Tool) -> Tool {
    if let Some(annotations) = &mut tool.annotations {
        annotations.read_only_hint = Some(false);
        annotations.idempotent_hint = Some(false);
    }
    tool
}

/// A tool that may replace or erase what the person has: Candeo asks them first,
/// whatever a client makes of the annotation (§3.4).
fn replacing(tool: Tool) -> Tool {
    let mut tool = adding(tool);
    if let Some(annotations) = &mut tool.annotations {
        annotations.destructive_hint = Some(true);
    }
    tool
}

/// A tool whose second call finds nothing left to do.
fn stopping(mut tool: Tool) -> Tool {
    if let Some(annotations) = &mut tool.annotations {
        annotations.idempotent_hint = Some(true);
    }
    tool
}

/// Whether a tool only reads: what its annotation says decides how it is logged,
/// so the two never disagree.
fn only_reads(tool: &Tool) -> bool {
    tool.annotations
        .as_ref()
        .is_some_and(|a| a.read_only_hint == Some(true))
}

pub(crate) fn tools() -> Vec<Tool> {
    vec![
        tool::<NoInput, DevicesView>(
            "list_devices",
            "List devices",
            "The lighting devices Candeo knows, plugged in or not: whether each is controlled, \
             open and split into regions, what effect runs on it or on each region with its \
             settings, the person's layers over it, which may hide it, the rule interrupting it, \
             what rules draw over it, and whether automations are paused.",
        ),
        tool::<LayoutInput, LayoutView>(
            "get_layout",
            "Get a layout",
            "A device's lights: each light's index, matrix row and column, key name and \
             rectangle in key units, its regions and outline. Without a device, the default \
             layout effects are written against. An effect receives these lights as `layout.keys`.",
        ),
        tool::<EffectsInput, EffectsView>(
            "list_effects",
            "List effects",
            "The effects in the library: id, state, what each declares (description, settings, \
             inputs, the lights it suits, what it requires) and a sample of its colours.",
        ),
        tool::<EffectInput, EffectSourceView>(
            "get_effect",
            "Get an effect",
            "One effect from the library, with its TypeScript source. The shipped effects are \
             examples of the effects API.",
        ),
        tool::<NoInput, EffectsApiView>(
            "get_effects_api",
            "Get the effects API",
            "The installed effects API's declaration (`@candeo/effects-api`, every type and \
             helper with its documentation) and the guide to writing an effect, as embedded \
             resources, with the API's version and Candeo's. Read it before writing an effect.",
        ),
        tool::<PresetsInput, PresetsView>(
            "list_presets",
            "List presets",
            "Named settings saved for an effect, offered on every device and region.",
        ),
        tool::<NoInput, AutomationsView>(
            "list_automations",
            "List automations",
            "The automation rules in priority order: when each applies, on which devices, what \
             it shows, or draws over what the device runs, and for how long; why a rule does \
             nothing; which devices each applies to now; and whether automations are paused. Of a \
             rule for an application in front, which application is left out.",
        ),
        tool::<CheckInput, CheckView>(
            "check_automation",
            "Check an automation",
            "Whether a rule would be accepted, without saving anything: why not, its next three \
             starts for a cron rule, and the devices it names that Candeo does not know. A rule \
             for an application in front needs its program's file name; nothing says whether it \
             is running.",
        ),
        tool::<NoInput, SignalsView>(
            "list_signals",
            "List signals",
            "Whether Candeo receives signals from other software, and the signals held now, by \
             name, with the time each has left. Their values are never given.",
        ),
        tool::<ValidateInput, ValidationView>(
            "validate_effect",
            "Check an effect",
            "Whether an effect's TypeScript would work, without saving anything: it is \
             compiled, loaded and rendered for a few frames, a key pressed and a beat among \
             them. Each problem has its step, a message and, when it has a place in the source, \
             its line and column. \
             Candeo runs effects; it does not check types.",
        ),
        tool::<PreviewInput, PreviewView>(
            "preview_effect",
            "Preview an effect",
            "What an effect looks like, without touching any device: the colour of each light at \
             the instants asked for, and a picture of these frames side by side. Takes a source, \
             or an effect of the library, with settings and made-up inputs (key presses, clock, \
             signals, sound, system); nothing of the computer is read.",
        ),
        replacing(tool::<ApplyInput, DeviceView>(
            "apply_effect",
            "Apply an effect",
            "Lights an open device, or one of its regions, with an effect of the library, and \
             keeps it there with its settings, under the layers there. The person agrees in Candeo's window first, unless \
             they turned that off: the call waits for them, two minutes at most. Answers with the \
             device, as `list_devices` gives it.",
        )),
        stopping(replacing(tool::<StopInput, DeviceView>(
            "stop_effect",
            "Stop an effect",
            "Stops the effect of an open device, or of one of its regions; its layers stay. The \
             person agrees in Candeo's window first, unless they turned that off or there is \
             nothing to stop. Answers with the device, as `list_devices` gives it.",
        ))),
        replacing(tool::<SaveEffectInput, SavedEffectView>(
            "save_effect",
            "Save an effect",
            "Adds an effect to the person's library, where it shows at once. A name taken among \
             their effects is refused, unless `replace` is true: the person then agrees in \
             Candeo's window before their effect is written over. Replaced with the source it \
             already has, nothing changes and nobody is asked. Any other source that does not \
             load is refused with its problems, and so is one that replaces an effect and has any. \
             Saving lights nothing: what runs keeps its code until `apply_effect`.",
        )),
        replacing(tool::<DeleteEffectInput, DeletedView>(
            "delete_effect",
            "Delete an effect",
            "Deletes one of the person's effects, with its presets, its layers and the settings \
             kept for it, and stops it where it runs. The person agrees in Candeo's window first.",
        )),
        replacing(tool::<SavePresetInput, PresetsView>(
            "save_preset",
            "Save a preset",
            "Names settings for an effect, for the person to pick in Candeo. A name taken among \
             the effect's presets is refused, unless `replace` is true: the person then agrees \
             in Candeo's window before it is written over. Replaced with the settings it already \
             has, nothing changes and nobody is asked. Answers with the effect's presets.",
        )),
        replacing(tool::<DeletePresetInput, PresetsView>(
            "delete_preset",
            "Delete a preset",
            "Deletes a preset. The person agrees in Candeo's window first. Answers with the \
             presets left for its effect.",
        )),
        adding(tool::<RenamePresetInput, PresetsView>(
            "rename_preset",
            "Rename a preset",
            "Gives a preset another name, free among its effect's presets. Answers with the \
             effect's presets.",
        )),
    ]
}

// ---------------------------------------------------------------- the prompt

const CREATE_EFFECT: &str = "create_effect";

fn prompts() -> Vec<Prompt> {
    vec![Prompt::new(
        CREATE_EFFECT,
        Some("Write a lighting effect, check it, look at it and save it to Candeo."),
        Some(vec![
            PromptArgument::new("description")
                .with_description("What the effect should look like.")
                .with_required(true),
            PromptArgument::new("device")
                .with_description(
                    "The device it is for, `0x1532:0x0292`; absent, the default layout.",
                )
                .with_required(false),
        ]),
    )
    .with_title("Create an effect")]
}

/// What the person asks, then how to get there with these tools (§7).
fn create_effect_text(description: &str, device: Option<DeviceRef>) -> String {
    let on = device.map_or_else(
        || "the default layout".to_owned(),
        |d| format!("the device {d}, whose layout is attached: pass `device` to the tools"),
    );
    format!(
        "Create a Candeo lighting effect: {description}\n\n\
         It is for {on}. The guide to writing an effect and the installed effects API are \
         attached.\n\n\
         1. Write the effect: one TypeScript module, its text in English and in the person's \
         language.\n\
         2. Check it with `validate_effect`, and correct what it says until `ok` is true.\n\
         3. Look at it with `preview_effect`: compare the picture with what was asked, at \
         instants that show its movement, with made-up inputs if it reads any. Correct it and \
         look again until it matches.\n\
         4. Save it with `save_effect` under a new, short name.\n\
         5. Tell the person it is in Candeo, under *Effects*, and offer to light their device \
         with it: `apply_effect`, which Candeo asks them to agree to.\n"
    )
}

// ---------------------------------------------------------------- the bounds

/// At most [`CALLS_PER_SECOND`] calls in any second.
#[derive(Default)]
pub(crate) struct RateLimit {
    recent: VecDeque<Instant>,
}

impl RateLimit {
    pub(crate) fn allow(&mut self, now: Instant) -> bool {
        while self
            .recent
            .front()
            .is_some_and(|&at| now.duration_since(at) >= Duration::from_secs(1))
        {
            self.recent.pop_front();
        }
        if self.recent.len() >= CALLS_PER_SECOND {
            return false;
        }
        self.recent.push_back(now);
        true
    }
}

// ---------------------------------------------------------------- the server

/// A call under way.
struct Called {
    /// Cancelled when the assistant cancels, when its connection ends and when
    /// MCP is turned off.
    cancelled: CancellationToken,
    beat: Beat,
    caller: Caller,
}

pub(crate) struct Server<H: Host> {
    host: Arc<H>,
    connections: Arc<Connections>,
    connection: u64,
    /// The one request there can be in Candeo, whichever connection asks.
    asking: Arc<Asking>,
    limit: Mutex<RateLimit>,
    /// Held while this connection's effect code runs: one check or preview at a
    /// time (§5), the next waits.
    engine: Arc<tokio::sync::Mutex<()>>,
}

impl<H: Host> Server<H> {
    pub(crate) fn new(
        host: Arc<H>,
        connections: Arc<Connections>,
        connection: u64,
        asking: Arc<Asking>,
    ) -> Self {
        Self {
            host,
            connections,
            connection,
            asking,
            limit: Mutex::new(RateLimit::default()),
            engine: Arc::default(),
        }
    }

    /// The assistant's name, as it sends it with every request (2026-07-28) or
    /// once at `initialize` (2025-11-25): a label, never an authorisation.
    fn learn_name(&self, context: &RequestContext<RoleServer>) {
        if let Some(info) = context.client_info() {
            self.connections
                .name(self.connection, &assistant_name(&info.name));
        }
    }

    fn allowed(&self) -> bool {
        self.limit.lock().unwrap().allow(Instant::now())
    }

    /// One line for each call that writes (§3.5): who, what, on what, how it was
    /// allowed and how it ended. Only what Candeo recognised of the arguments:
    /// never one as it was given, a source, a value, a preset's title or a
    /// message, which may quote one.
    fn audit(&self, tool: &str, caller: &Caller, refused: Option<&Refusal>) {
        let trace = caller.trace.lock().unwrap().clone();
        tracing::info!(
            connection = self.connection,
            assistant = caller.assistant,
            tool,
            device = trace.device.map(tracing::field::display),
            region = trace.region,
            effect = trace.effect,
            confirmed = trace.confirmed.as_str(),
            outcome = refused.map_or("done", |r| r.failure.code),
            "assistant wrote"
        );
    }

    async fn read<T, F>(&self, read: F) -> Result<Value, Failure>
    where
        T: Serialize + Send + 'static,
        F: FnOnce(&H::Domain) -> Result<T, Failure> + Send + 'static,
    {
        let value = self.host.with(read).await?;
        serde_json::to_value(value).map_err(Failure::unexpected)
    }

    /// Runs a step of a change where the domain lives. It does nothing once the
    /// call or its activation of MCP has ended: queued behind what ended them, it
    /// still runs.
    async fn write<T, F>(&self, called: &Called, write: F) -> Result<T, Failure>
    where
        T: Send + 'static,
        F: FnOnce(&H::Domain) -> Result<T, Failure> + Send + 'static,
    {
        let cancelled = called.cancelled.clone();
        self.host
            .with(move |d| {
                if cancelled.is_cancelled() {
                    return Err(ended());
                }
                write(d)
            })
            .await
    }

    /// Prepares a change, has the person agree to it unless it needs no
    /// agreement, and makes it (§3.2). `None` when nothing holds the name it was
    /// to replace: it is an addition.
    async fn change<F>(&self, called: &Called, prepare: F) -> Result<Option<Value>, Refusal>
    where
        F: FnOnce(&H::Domain, Caller) -> Result<Prepared, Failure> + Send + 'static,
    {
        let caller = called.caller.clone();
        let prepared = self.write(called, move |d| {
            Ok(match prepare(d, caller)? {
                Prepared::Ask(plan) => (plan.asks(d)?, Prepared::Ask(plan)),
                settled => (false, settled),
            })
        });
        let (asks, plan) = match prepared.await? {
            (_, Prepared::Done(answer)) => return Ok(Some(answer)),
            (_, Prepared::Free) => return Ok(None),
            (asks, Prepared::Ask(plan)) => (asks, Arc::from(plan)),
        };
        // The place first: two calls drawing at once would end in one of them
        // refused after its work.
        let mut place = asks.then(|| self.reserve(called)).transpose()?;
        let drawing = self.draw(called, &plan).await?;
        // Cut short, a drawing is no failure: nothing shows for a call that ended.
        if called.cancelled.is_cancelled() {
            return Err(ended().into());
        }
        if place.is_none() {
            let plan = Arc::clone(&plan);
            match self.write(called, move |d| plan.make_unasked(d)).await? {
                Unasked::Done(answer) => return Ok(Some(answer)),
                Unasked::Ask => {}
            }
        }
        let mut place = match place.take() {
            Some(place) => place,
            None => self.reserve(called)?,
        };
        place.show(serde_json::json!({
            "assistant": called.caller.assistant,
            "change": plan.view,
            "drawing": drawing,
        }));
        // Shown first: a window opened for it reads the request as it loads.
        self.write(called, |d| d.reveal()).await?;
        let always = place
            .agreed(&called.cancelled, called.beat.beating())
            .await?;
        called.caller.confirmed(Confirmed::Window);
        let claim = place.claim(&called.cancelled);
        let done = self.host.with(move |d| {
            claim.take()?;
            plan.make(d, always)
        });
        Ok(Some(done.await?))
    }

    fn reserve(&self, called: &Called) -> Result<Place, Failure> {
        called.caller.confirmed(Confirmed::No);
        self.asking.reserve()
    }

    async fn draw(&self, called: &Called, plan: &Arc<Plan>) -> Result<Option<Value>, Refusal> {
        if plan.drawn.is_none() {
            return Ok(None);
        }
        let plan = Arc::clone(plan);
        self.apart(&called.cancelled, move |cancelled| match &plan.drawn {
            Some(drawn) => drawn.draw(|| cancelled.is_cancelled()),
            None => Ok(None),
        })
        .await?
    }

    /// Runs effect code apart, once this connection's previous run is over. The
    /// thread keeps its turn when the call is cancelled, until `run` returns.
    async fn apart<T, F>(&self, cancelled: &CancellationToken, run: F) -> Result<T, Failure>
    where
        T: Send + 'static,
        F: FnOnce(&CancellationToken) -> T + Send + 'static,
    {
        let turn = tokio::select! {
            turn = Arc::clone(&self.engine).lock_owned() => turn,
            () = cancelled.cancelled() => return Err(ended()),
        };
        let cancelled = cancelled.clone();
        tokio::task::spawn_blocking(move || {
            let _turn = turn;
            crate::runtime::on_engine_thread(|| run(&cancelled))
        })
        .await
        .map_err(Failure::unexpected)?
    }

    async fn target(
        &self,
        device: Option<DeviceRef>,
        region: Option<String>,
    ) -> Result<Option<&'static Layout>, Failure> {
        match device {
            Some(device) => self
                .host
                .with(move |d| d.target(device, region.as_deref()))
                .await
                .map(Some),
            None if region.is_some() => Err(Failure::new("mcpInvalidArguments")
                .with("detail", "a region goes with the device it is of")),
            None => Ok(None),
        }
    }

    async fn preview(
        &self,
        input: PreviewInput,
        cancelled: &CancellationToken,
    ) -> Result<CallToolResult, Failure> {
        let source = match (input.source, input.effect) {
            (Some(source), None) => source,
            (None, Some(id)) => self.host.with(move |d| d.effect(&id)).await?.source,
            _ => {
                return Err(Failure::new("mcpInvalidArguments")
                    .with("detail", "give either source or effect"))
            }
        };
        let preview = Preview {
            source,
            layout: self.target(input.device, input.region).await?,
            params: input.params,
            bindings: input.bindings,
            times: input.times,
            inputs: input.inputs,
            image: input.image,
        };
        let (view, image) = self.apart(cancelled, |c| preview.run(c)).await??;
        let mut result = structured(serde_json::to_value(view).map_err(Failure::unexpected)?);
        if let Some(png) = image {
            let data = base64::engine::general_purpose::STANDARD.encode(png);
            result.content.push(ContentBlock::image(data, "image/png"));
        }
        Ok(result)
    }

    /// Checks the source apart, then saves it on the main thread. A new effect
    /// that loads and trips at some instant is saved as the editor saves it, what
    /// is wrong said beside; one that replaces another is not.
    async fn save_effect(&self, input: SaveEffectInput, called: &Called) -> Result<Value, Refusal> {
        let source = input.source.clone();
        let checked = self
            .apart(&called.cancelled, move |_| {
                authoring::validate(&source, None)
            })
            .await?;
        if input.replace {
            let (name, source) = (input.name.clone(), input.source.clone());
            let sound = checked.diagnostics.is_empty();
            let replaced = self.change(called, move |d, caller| {
                changes::prepare_replace_effect(d, &name, &source, sound, caller)
            });
            match replaced.await {
                Ok(Some(mut saved)) => {
                    saved["diagnostics"] =
                        serde_json::to_value(&checked.diagnostics).unwrap_or_default();
                    return Ok(saved);
                }
                Ok(None) => {}
                Err(refusal) if refusal.failure.code == "effectInvalid" && !sound => {
                    return Err(Refusal {
                        diagnostics: checked.diagnostics,
                        ..refusal
                    })
                }
                Err(refusal) => return Err(refusal),
            }
        }
        if checked.declares.is_none() {
            return Err(Refusal {
                failure: Failure::new("effectInvalid").with("name", input.name),
                diagnostics: checked.diagnostics,
            });
        }
        let caller = called.caller.clone();
        let saved = self
            .write(called, move |d| {
                let saved = d.save_effect(&input.name, &input.source)?;
                caller.effect(&saved.id);
                Ok(saved)
            })
            .await?;
        let saved = SavedEffectView {
            diagnostics: checked.diagnostics,
            ..saved
        };
        serde_json::to_value(saved).map_err(|e| Failure::unexpected(e).into())
    }

    async fn save_preset(&self, input: SavePresetInput, called: &Called) -> Result<Value, Refusal> {
        let SavePresetInput {
            effect,
            name,
            values,
            bindings,
            replace,
        } = input;
        if replace {
            let (effect, name) = (effect.clone(), name.clone());
            let (values, bindings) = (values.clone(), bindings.clone());
            let replaced = self.change(called, move |d, caller| {
                changes::prepare_replace_preset(d, &effect, &name, &values, bindings, caller)
            });
            if let Some(replaced) = replaced.await? {
                return Ok(replaced);
            }
        }
        let caller = called.caller.clone();
        let saved = self
            .write(called, move |d| {
                caller.recognise(d, &effect);
                d.save_preset(&effect, &name, &values, bindings)
            })
            .await?;
        serde_json::to_value(saved).map_err(|e| Failure::unexpected(e).into())
    }

    async fn call(
        &self,
        request: &CallToolRequestParams,
        called: &Called,
    ) -> Result<CallToolResult, Refusal> {
        // A change that is always asked for never finds its name free.
        let made = |made: Option<Value>| made.ok_or_else(|| Failure::unexpected("nothing changed"));
        let cancelled = &called.cancelled;
        let args = &request.arguments;
        let value = match request.name.as_ref() {
            "list_devices" => {
                arguments::<NoInput>(args)?;
                self.read(|r| r.devices()).await?
            }
            "get_layout" => {
                let input: LayoutInput = arguments(args)?;
                self.read(move |r| r.layout(input.device)).await?
            }
            "list_effects" => {
                let input: EffectsInput = arguments(args)?;
                self.read(move |r| {
                    let mut view = r.effects()?;
                    if let Some(kind) = input.kind {
                        view.effects.retain(|e| {
                            (kind == KindFilter::User) == (e.kind == super::views::KindView::User)
                        });
                    }
                    Ok(view)
                })
                .await?
            }
            "get_effect" => {
                let input: EffectInput = arguments(args)?;
                self.read(move |r| r.effect(&input.id)).await?
            }
            "get_effects_api" => {
                arguments::<NoInput>(args)?;
                return Ok(effects_api_result());
            }
            "list_presets" => {
                let input: PresetsInput = arguments(args)?;
                self.read(move |r| r.presets(input.effect.as_deref()))
                    .await?
            }
            "list_automations" => {
                arguments::<NoInput>(args)?;
                self.read(|r| r.automations()).await?
            }
            "check_automation" => {
                let input: CheckInput = arguments(args)?;
                self.read(move |r| r.check_automation(&input.rule)).await?
            }
            "list_signals" => {
                arguments::<NoInput>(args)?;
                self.read(|r| r.signals()).await?
            }
            "validate_effect" => {
                let input: ValidateInput = arguments(args)?;
                let layout = self.target(input.device, None).await?;
                let view = self
                    .apart(cancelled, move |_| {
                        authoring::validate(&input.source, layout)
                    })
                    .await?;
                serde_json::to_value(view).map_err(Failure::unexpected)?
            }
            "preview_effect" => return Ok(self.preview(arguments(args)?, cancelled).await?),
            "apply_effect" => {
                let input: ApplyInput = arguments(args)?;
                made(
                    self.change(called, move |d, c| changes::prepare_apply(d, &input, c))
                        .await?,
                )?
            }
            "stop_effect" => {
                let input: StopInput = arguments(args)?;
                made(
                    self.change(called, move |d, c| changes::prepare_stop(d, &input, c))
                        .await?,
                )?
            }
            "save_effect" => self.save_effect(arguments(args)?, called).await?,
            "delete_effect" => {
                let input: DeleteEffectInput = arguments(args)?;
                made(
                    self.change(called, move |d, c| {
                        changes::prepare_delete_effect(d, &input, c)
                    })
                    .await?,
                )?
            }
            "save_preset" => self.save_preset(arguments(args)?, called).await?,
            "delete_preset" => {
                let input: DeletePresetInput = arguments(args)?;
                made(
                    self.change(called, move |d, c| {
                        changes::prepare_delete_preset(d, &input, c)
                    })
                    .await?,
                )?
            }
            "rename_preset" => {
                let input: RenamePresetInput = arguments(args)?;
                let caller = called.caller.clone();
                let presets = self
                    .write(called, move |d| {
                        caller.recognise(d, &input.effect);
                        d.rename_preset(&input.effect, &input.from, &input.to)
                    })
                    .await?;
                serde_json::to_value(presets).map_err(Failure::unexpected)?
            }
            // Checked by the caller before coming here.
            other => return Err(Failure::unexpected(format!("no tool {other}")).into()),
        };
        Ok(structured(value))
    }

    async fn resource(&self, uri: &str) -> Result<ReadResourceResult, ErrorData> {
        let text = |uri: &str, mime: &str, text: String| {
            ResourceContents::text(text, uri).with_mime_type(mime)
        };
        let api_meta = || {
            let mut meta = MetaObject::new();
            meta.0.insert(
                "apiVersion".into(),
                crate::storage::EFFECTS_API_VERSION.into(),
            );
            meta.0
                .insert("candeoVersion".into(), candeo_version().into());
            meta
        };
        let fresh = |contents: ResourceContents| {
            ReadResourceResult::new(vec![contents])
                .with_ttl_ms(0)
                .with_cache_scope(CacheScope::Private)
        };
        let api = |contents: ResourceContents| {
            ReadResourceResult::new(vec![contents.with_meta(api_meta())])
                .with_ttl_ms(API_TTL_MS)
                .with_cache_scope(CacheScope::Private)
        };
        let json = |value: Result<Value, Failure>| {
            value
                .map(|v| fresh(text(uri, "application/json", v.to_string())))
                .map_err(|f| resource_error(uri, &f))
        };
        match Uri::parse(uri) {
            Some(Uri::Api) => Ok(api(text(uri, "text/x-typescript", API_DECLARATION.into()))),
            Some(Uri::Guide) => Ok(api(text(uri, "text/markdown", API_GUIDE.into()))),
            Some(Uri::Example) => Ok(api(text(uri, "text/x-typescript", example()))),
            Some(Uri::State) => json(
                self.read(|r| Ok(super::views::state_view(r.devices()?)))
                    .await,
            ),
            Some(Uri::Layout(device)) => json(self.read(move |r| r.layout(device)).await),
            Some(Uri::Effect(id)) => {
                let read = self.read(move |r| r.effect(&id).map(|e| e.source)).await;
                match read {
                    Ok(Value::String(source)) => Ok(fresh(text(uri, "text/x-typescript", source))),
                    Ok(_) => Err(ErrorData::internal_error("source is not text", None)),
                    Err(f) => Err(resource_error(uri, &f)),
                }
            }
            None => Err(ErrorData::resource_not_found(
                format!("no resource {uri}"),
                None,
            )),
        }
    }
}

/// A resource that cannot be read: not found when it names nothing, otherwise
/// the refusal as a tool would give it.
fn resource_error(uri: &str, failure: &Failure) -> ErrorData {
    let failure = &told(failure);
    let data = serde_json::to_value(ToolError::from(failure)).ok();
    match failure.code {
        "effectNotFound" | "noLayout" | "deviceNotFound" => {
            ErrorData::resource_not_found(format!("no resource {uri}"), data)
        }
        _ => ErrorData::internal_error(failure.to_string(), data),
    }
}

fn effects_api_result() -> CallToolResult {
    let view = EffectsApiView {
        api_version: crate::storage::EFFECTS_API_VERSION,
        candeo_version: candeo_version().to_owned(),
        resources: vec![API_URI.into(), GUIDE_URI.into()],
    };
    let value = serde_json::to_value(&view).unwrap_or_default();
    let mut result = CallToolResult::structured(value);
    for (uri, mime, text) in [
        (API_URI, "text/x-typescript", API_DECLARATION),
        (GUIDE_URI, "text/markdown", API_GUIDE),
    ] {
        result.content.push(ContentBlock::resource(
            ResourceContents::text(text, uri).with_mime_type(mime),
        ));
    }
    result
}

/// A resource's URI, read.
#[derive(Debug, PartialEq)]
enum Uri {
    Api,
    Guide,
    Example,
    State,
    /// `None`: the default layout.
    Layout(Option<DeviceRef>),
    /// An effect's id, `user:Rain`.
    Effect(String),
}

impl Uri {
    fn parse(uri: &str) -> Option<Self> {
        match uri {
            API_URI => return Some(Self::Api),
            GUIDE_URI => return Some(Self::Guide),
            EXAMPLE_URI => return Some(Self::Example),
            STATE_URI => return Some(Self::State),
            DEFAULT_LAYOUT_URI => return Some(Self::Layout(None)),
            _ => {}
        }
        if let Some(rest) = uri.strip_prefix("candeo://effects/") {
            let (source, name) = rest.split_once('/')?;
            if !matches!(source, "shipped" | "user") {
                return None;
            }
            let name = decode(name)?;
            return (!name.is_empty()).then(|| Self::Effect(format!("{source}:{name}")));
        }
        let device = uri
            .strip_prefix("candeo://devices/")?
            .strip_suffix("/layout")?;
        let (vid, pid) = device.split_once('-')?;
        let hex = |s: &str| {
            (s.len() == 4)
                .then(|| u16::from_str_radix(s, 16).ok())
                .flatten()
        };
        Some(Self::Layout(Some(DeviceRef {
            vid: hex(vid)?,
            pid: hex(pid)?,
        })))
    }
}

fn effect_uri(id: &str) -> Option<String> {
    let (source, name) = id.split_once(':')?;
    Some(format!("candeo://effects/{source}/{}", crate::query(name)))
}

fn layout_uri(device: DeviceRef) -> String {
    format!(
        "candeo://devices/{:04x}-{:04x}/layout",
        device.vid, device.pid
    )
}

/// A device as a prompt's argument writes it, all of them being text:
/// `0x1532:0x0292`.
fn parse_device(text: &str) -> Option<DeviceRef> {
    let (vid, pid) = text.trim().split_once(':')?;
    let hex = |s: &str| u16::from_str_radix(s.strip_prefix("0x").unwrap_or(s), 16).ok();
    Some(DeviceRef {
        vid: hex(vid)?,
        pid: hex(pid)?,
    })
}

/// Percent-decoding, of what [`crate::query`] encodes.
fn decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = text.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

impl<H: Host> ServerHandler for Server<H> {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(
            ServerCapabilities::builder()
                .enable_tools()
                .enable_resources()
                .enable_prompts()
                .build(),
        )
        .with_server_info(
            Implementation::new("candeo", candeo_version())
                .with_title("Candeo")
                .with_website_url(env!("CARGO_PKG_REPOSITORY")),
        )
        .with_instructions(
            "Candeo drives keyboard and device lighting on this computer. These tools read \
             the devices, their layouts, the effects library, presets, automation rules and \
             the installed effects API; check and preview an effect apart from any device; add \
             effects and presets to the library; apply and stop effects; and replace or delete \
             the person's effects and presets. Effects are TypeScript modules written against \
             `@candeo/effects-api`: read `candeo://effects-api/guide` first, then validate, \
             preview, save and apply. Lighting, replacing and deleting are the person's to allow: \
             Candeo's window asks them, and the call waits for their answer, two minutes at \
             most. Tell them to look at it. When they refuse, do not ask again unless they say \
             so.",
        )
    }

    /// This server implements 2026-07-28, and answers clients still on an
    /// earlier revision through the `initialize` handshake. A later revision is
    /// claimed once implemented.
    fn supported_protocol_versions(&self) -> Cow<'static, [ProtocolVersion]> {
        Cow::Borrowed(ProtocolVersion::known_up_to(&ProtocolVersion::V_2026_07_28))
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        self.learn_name(&context);
        Ok(ListToolsResult::with_all_items(tools())
            .with_ttl_ms(API_TTL_MS)
            .with_cache_scope(CacheScope::Private))
    }

    fn get_tool(&self, name: &str) -> Option<Tool> {
        tools().into_iter().find(|t| t.name == name)
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        self.learn_name(&context);
        // An unknown tool is the one protocol error (§4.1).
        let Some(tool) = self.get_tool(&request.name) else {
            return Err(ErrorData::invalid_params(
                format!("Unknown tool: {}", request.name),
                None,
            ));
        };
        let reads = only_reads(&tool);
        if reads {
            tracing::debug!(connection = self.connection, tool = %tool.name, "assistant read");
        }
        let called = Called {
            cancelled: context.ct.clone(),
            beat: Beat::new(&context),
            caller: Caller::new(self.connections.name_of(self.connection)),
        };
        let done = if self.allowed() {
            self.call(&request, &called).await
        } else {
            Err(Failure::new("mcpTooManyCalls")
                .with("max", CALLS_PER_SECOND)
                .into())
        };
        if !reads {
            self.audit(&tool.name, &called.caller, done.as_ref().err());
        }
        Ok(done.unwrap_or_else(error_result).into())
    }

    async fn list_prompts(
        &self,
        _request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListPromptsResult, ErrorData> {
        self.learn_name(&context);
        Ok(ListPromptsResult::with_all_items(prompts())
            .with_ttl_ms(API_TTL_MS)
            .with_cache_scope(CacheScope::Private))
    }

    async fn get_prompt(
        &self,
        request: GetPromptRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<GetPromptResponse, ErrorData> {
        self.learn_name(&context);
        if !self.allowed() {
            let failure = Failure::new("mcpTooManyCalls").with("max", CALLS_PER_SECOND);
            return Err(ErrorData::internal_error(failure.to_string(), None));
        }
        if request.name != CREATE_EFFECT {
            return Err(ErrorData::invalid_params(
                format!("Unknown prompt: {}", request.name),
                None,
            ));
        }
        let invalid = |e: Failure| ErrorData::invalid_params(told(&e).to_string(), None);
        let input: CreateEffectInput = arguments(&request.arguments).map_err(invalid)?;
        let device = input
            .device
            .filter(|d| !d.trim().is_empty())
            .map(|d| {
                parse_device(&d).ok_or_else(|| {
                    ErrorData::invalid_params(format!("device is written 0x1532:0x0292: {d}"), None)
                })
            })
            .transpose()?;
        let layout = self
            .read(move |d| d.layout(device))
            .await
            .map_err(invalid)?;
        let attached = [
            (GUIDE_URI.to_owned(), "text/markdown", API_GUIDE.to_owned()),
            (
                API_URI.to_owned(),
                "text/x-typescript",
                API_DECLARATION.to_owned(),
            ),
            (
                device.map_or_else(|| DEFAULT_LAYOUT_URI.to_owned(), layout_uri),
                "application/json",
                layout.to_string(),
            ),
        ];
        let mut messages = vec![PromptMessage::new_text(
            Role::User,
            create_effect_text(input.description.trim(), device),
        )];
        messages.extend(attached.map(|(uri, mime, text)| {
            PromptMessage::new(
                Role::User,
                ContentBlock::resource(ResourceContents::text(text, uri).with_mime_type(mime)),
            )
        }));
        Ok(GetPromptResult::new(messages).into())
    }

    async fn list_resources(
        &self,
        _request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListResourcesResult, ErrorData> {
        self.learn_name(&context);
        // Listing reads the library and enumerates the devices: bounded as a call.
        if !self.allowed() {
            let failure = Failure::new("mcpTooManyCalls").with("max", CALLS_PER_SECOND);
            return Err(ErrorData::internal_error(failure.to_string(), None));
        }
        let listed = self
            .host
            .with(|r| Ok((r.effects()?, r.devices()?)))
            .await
            .map_err(|f| ErrorData::internal_error(told(&f).to_string(), None))?;
        let (effects, devices) = listed;
        let mut resources = vec![
            Resource::new(API_URI, "effects-api")
                .with_title("The effects API")
                .with_description("Every type and helper of `@candeo/effects-api`, as installed.")
                .with_mime_type("text/x-typescript"),
            Resource::new(GUIDE_URI, "effects-api-guide")
                .with_title("Writing an effect")
                .with_description("How to write, check and save an effect for this version.")
                .with_mime_type("text/markdown"),
            Resource::new(EXAMPLE_URI, "effects-api-example")
                .with_title("A first effect")
                .with_description("The editor's starting point.")
                .with_mime_type("text/x-typescript"),
            Resource::new(STATE_URI, "state")
                .with_title("What runs")
                .with_description(
                    "What runs on each device and region, what rules show instead of it or draw \
                     over it, the pause.",
                )
                .with_mime_type("application/json"),
            Resource::new(DEFAULT_LAYOUT_URI, "default-layout")
                .with_title("The default layout")
                .with_mime_type("application/json"),
        ];
        resources.extend(effects.effects.iter().filter_map(|e| {
            Some(
                Resource::new(effect_uri(&e.id)?, e.id.clone())
                    .with_title(e.name.clone())
                    .with_mime_type("text/x-typescript"),
            )
        }));
        let mut seen = Vec::new();
        for device in &devices.devices {
            if !seen.contains(&device.device) {
                seen.push(device.device);
                resources.push(
                    Resource::new(
                        layout_uri(device.device),
                        format!("layout-{}", device.device),
                    )
                    .with_title(format!("{}'s layout", device.name))
                    .with_mime_type("application/json"),
                );
            }
        }
        Ok(ListResourcesResult::with_all_items(resources)
            .with_ttl_ms(0)
            .with_cache_scope(CacheScope::Private))
    }

    async fn list_resource_templates(
        &self,
        _request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListResourceTemplatesResult, ErrorData> {
        self.learn_name(&context);
        Ok(ListResourceTemplatesResult::with_all_items(vec![
            ResourceTemplate::new(EFFECT_TEMPLATE, "effect")
                .with_title("An effect's source")
                .with_description("`source` is `shipped` or `user`, as in the effect's id; the name is percent-encoded.")
                .with_mime_type("text/x-typescript"),
            ResourceTemplate::new(LAYOUT_TEMPLATE, "layout")
                .with_title("A device's layout")
                .with_description("`device` is its VID and PID, four hexadecimal digits each: `1532-0292`.")
                .with_mime_type("application/json"),
        ])
        .with_ttl_ms(API_TTL_MS)
        .with_cache_scope(CacheScope::Private))
    }

    async fn read_resource(
        &self,
        request: ReadResourceRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<ReadResourceResponse, ErrorData> {
        self.learn_name(&context);
        if !self.allowed() {
            let failure = Failure::new("mcpTooManyCalls").with("max", CALLS_PER_SECOND);
            return Err(ErrorData::internal_error(
                failure.to_string(),
                serde_json::to_value(ToolError::from(&failure)).ok(),
            ));
        }
        tracing::debug!(connection = self.connection, "assistant read a resource");
        self.resource(&request.uri).await.map(Into::into)
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::activity;
    use crate::mcp::changes::Changed;
    use crate::mcp::views::{
        DecisionView, DeviceView, EffectStateView, EffectView, KindView, LayoutView,
    };
    use crate::runtime::{DeviceEngineStatus, EffectStart, EngineStatus};
    use crate::storage::{Settings, Store};
    use crate::Scope;
    use rmcp::model::{ClientCapabilities, ClientConfig, ProtocolVersion};
    use rmcp::{ClientHandler, ClientLifecycleMode, ClientServiceExt, ServiceExt};

    pub(in crate::mcp) const KEYBOARD: DeviceRef = DeviceRef {
        vid: 0x1532,
        pid: 0x0292,
    };

    /// How the stand-in fails to start an effect, with a text of the effect's.
    #[derive(Clone, Copy, PartialEq, Eq)]
    pub(in crate::mcp) enum Fails {
        /// What ran goes on.
        Before,
        /// What ran has stopped.
        After,
    }

    /// Made-up answers to the reads, whose own logic is tested in `views`: here,
    /// what crosses the protocol. What is written goes to a real library and real
    /// settings, in a folder of its own; the lights and the window are stand-ins
    /// that keep what they were told.
    pub(in crate::mcp) struct Fixture {
        pub folder: tempfile::TempDir,
        pub asking: Arc<Asking>,
        /// MCP turned on: cancelled, everything of it ends.
        pub activation: Mutex<CancellationToken>,
        pub open: Mutex<Vec<&'static Layout>>,
        pub engine: Mutex<Vec<DeviceEngineStatus>>,
        pub fails: Mutex<Option<Fails>>,
        /// What the stand-ins were told, in order.
        pub told: Mutex<Vec<Told>>,
        /// Closures let through to the domain, and how many came.
        gate: tokio::sync::Semaphore,
        arrived: std::sync::atomic::AtomicUsize,
    }

    #[derive(Clone, Debug, PartialEq)]
    pub(in crate::mcp) enum Told {
        Started {
            device: DeviceRef,
            region: Option<String>,
            effect: String,
            js: String,
            params: Value,
            bindings: Bindings,
        },
        RulesEnded(DeviceRef),
        Dark(DeviceRef, Option<String>, bool),
        StoppedEverywhere(String),
        Revealed,
        Changed(String),
        Line(DeviceRef, Option<String>, activity::Change, activity::Cause),
    }

    impl Fixture {
        pub(in crate::mcp) fn new() -> Arc<Self> {
            Arc::new(Self {
                folder: tempfile::tempdir().unwrap(),
                asking: Arc::default(),
                activation: Mutex::default(),
                open: Mutex::new(vec![super::super::domain::known(KEYBOARD).unwrap()]),
                engine: Mutex::default(),
                fails: Mutex::default(),
                told: Mutex::default(),
                gate: tokio::sync::Semaphore::new(1_000_000),
                arrived: Default::default(),
            })
        }

        pub(in crate::mcp) fn library(&self) -> Store {
            let at = |part: &str| self.folder.path().join(part);
            Store::new(&at("data"), &at("effects"), &at("config"), &at("cache"))
        }

        /// What the person's folder holds of an effect.
        pub(in crate::mcp) fn file(&self, name: &str) -> Option<String> {
            let path = self.folder.path().join("effects").join(name);
            std::fs::read_to_string(path.with_extension("ts")).ok()
        }

        pub(in crate::mcp) fn settings(&self) -> Settings {
            self.library().read_settings().unwrap()
        }

        pub(in crate::mcp) fn change(&self, change: impl FnOnce(&mut Settings)) {
            let mut settings = self.settings();
            change(&mut settings);
            self.library().write_settings(&settings).unwrap();
        }

        /// Holds back every closure after the next `n`.
        pub(in crate::mcp) fn let_through(&self, n: usize) {
            self.gate.forget_permits(usize::MAX >> 4);
            self.gate.add_permits(n);
        }

        /// Until `n` closures came since the start, let through or not.
        pub(in crate::mcp) async fn arrived(&self, n: usize) {
            while self.came() < n {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        }

        pub(in crate::mcp) fn came(&self) -> usize {
            self.arrived.load(std::sync::atomic::Ordering::SeqCst)
        }

        fn tell(&self, told: Told) {
            self.told.lock().unwrap().push(told);
        }

        /// What runs on a device, changed.
        pub(in crate::mcp) fn runs(
            &self,
            device: DeviceRef,
            change: impl FnOnce(&mut EngineStatus),
        ) {
            let mut engine = self.engine.lock().unwrap();
            if !engine.iter().any(|s| s.device == device) {
                engine.push(DeviceEngineStatus {
                    device,
                    status: EngineStatus::default(),
                });
            }
            let status = engine.iter_mut().find(|s| s.device == device).unwrap();
            change(&mut status.status);
        }

        /// What a part of a device runs from now on.
        pub(in crate::mcp) fn lights(
            &self,
            device: DeviceRef,
            region: Option<&str>,
            effect: Option<&str>,
        ) {
            self.runs(device, |status| match region {
                None => {
                    status.running = effect.is_some() || !status.layers.is_empty();
                    status.effect_id = effect.map(str::to_owned);
                }
                Some(region) => {
                    let regions = status.regions.get_or_insert_default();
                    regions.retain(|r| r.region != region);
                    regions.push(crate::runtime::RegionEngineStatus {
                        region: region.to_owned(),
                        running: effect.is_some(),
                        effect_id: effect.map(str::to_owned),
                        error: None,
                        reads_private: false,
                        layers: Vec::new(),
                    });
                    status.running = true;
                }
            });
        }
    }

    impl Candeo for Fixture {
        fn store(&self) -> Result<Store, Failure> {
            Ok(self.library())
        }
        fn opened(&self, device: DeviceRef) -> Option<&'static Layout> {
            let open = self.open.lock().unwrap();
            open.iter().copied().find(|l| DeviceRef::of(l) == device)
        }
        fn engine(&self) -> Vec<DeviceEngineStatus> {
            let engine = self.engine.lock().unwrap();
            let copy = |s: &DeviceEngineStatus| DeviceEngineStatus {
                device: s.device,
                status: EngineStatus {
                    running: s.status.running,
                    effect_id: s.status.effect_id.clone(),
                    regions: s.status.regions.clone(),
                    layers: s.status.layers.clone(),
                    interruption: s.status.interruption.clone(),
                    ..EngineStatus::default()
                },
            };
            engine.iter().map(copy).collect()
        }
        fn start(&self, device: DeviceRef, part: Scope, start: EffectStart) -> Result<(), Failure> {
            let fails = *self.fails.lock().unwrap();
            if let Some(fails) = fails {
                if fails == Fails::After {
                    self.lights(device, part.region(), None);
                }
                return Err(Failure::new("effectNotStarted")
                    .with("name", &start.effect_id)
                    .with("error", "marked text"));
            }
            self.lights(device, part.region(), Some(&start.effect_id));
            self.tell(Told::Started {
                device,
                region: part.region().map(str::to_owned),
                effect: start.effect_id,
                js: start.js,
                params: serde_json::from_str(&start.params).unwrap(),
                bindings: start.bindings,
            });
            Ok(())
        }
        fn end_rules(&self, device: DeviceRef) {
            self.runs(device, |status| status.interruption = None);
            self.tell(Told::RulesEnded(device));
        }
        fn go_dark(&self, device: DeviceRef, part: Scope, ruled: bool) -> Result<(), Failure> {
            self.lights(device, part.region(), None);
            let region = part.region().map(str::to_owned);
            self.tell(Told::Dark(device, region, ruled));
            Ok(())
        }
        fn stop_everywhere(&self, effect: &str) -> Vec<DeviceRef> {
            self.tell(Told::StoppedEverywhere(effect.to_owned()));
            let mut stopped = Vec::new();
            for status in self.engine.lock().unwrap().iter_mut() {
                if status.status.effect_id.as_deref() == Some(effect) {
                    status.status = EngineStatus::default();
                    stopped.push(status.device);
                }
            }
            stopped
        }
        fn reveal(&self) -> Result<(), Failure> {
            self.tell(Told::Revealed);
            Ok(())
        }
        fn changed(&self, what: Changed<'_>) {
            self.tell(Told::Changed(format!("{what:?}")));
        }
        fn record(
            &self,
            device: DeviceRef,
            region: Option<&str>,
            change: activity::Change,
            cause: activity::Cause,
        ) {
            let region = region.map(str::to_owned);
            self.tell(Told::Line(device, region, change, cause));
        }
    }

    fn effect(id: &str, kind: KindView) -> EffectView {
        EffectView {
            id: id.into(),
            name: id.split_once(':').unwrap().1.into(),
            kind,
            state: EffectStateView::Ready,
            error: None,
            description: Value::String("Drops falling".into()),
            params: serde_json::Map::new(),
            api_version: 1,
            inputs: Vec::new(),
            kinds: vec!["keys".into()],
            requires: Vec::new(),
            game: None,
            swatch: vec!["#0044ff".into()],
        }
    }

    impl Domain for Fixture {
        fn devices(&self) -> Result<DevicesView, Failure> {
            let open = self.open.lock().unwrap();
            let others = open
                .iter()
                .map(|l| DeviceRef::of(l))
                .filter(|d| *d != KEYBOARD);
            let devices = std::iter::once(KEYBOARD).chain(others);
            Ok(DevicesView {
                devices: devices
                    .map(|device| DeviceView {
                        device,
                        name: "DeathStalker V2 Pro".into(),
                        present: true,
                        state: DecisionView::Adopted,
                        open: true,
                        unverified: false,
                        firmware: Some("v1.5".into()),
                        lights: "keys".into(),
                        light_count: 106,
                        capabilities: vec!["matrix".into(), "geometry".into()],
                        split: false,
                        regions: Vec::new(),
                        runs: None,
                        layers: Vec::new(),
                        region_runs: Vec::new(),
                        interruption: None,
                        overlays: Vec::new(),
                        reaching_keyboard: false,
                        open_error: None,
                        warnings: Vec::new(),
                    })
                    .collect(),
                automations_paused: false,
            })
        }
        fn layout(&self, device: Option<DeviceRef>) -> Result<LayoutView, Failure> {
            match device {
                Some(d) if d != KEYBOARD => Err(Failure::new("noLayout").with("device", d)),
                asked => Ok(LayoutView {
                    name: asked.map_or("Default", |_| "Fixture").into(),
                    rows: 1,
                    cols: 2,
                    frame_len: 2,
                    lights: "keys".into(),
                    capabilities: vec!["geometry".into()],
                    keys: Vec::new(),
                    regions: Vec::new(),
                    outline: Vec::new(),
                }),
            }
        }
        fn effects(&self) -> Result<EffectsView, Failure> {
            let mut effects = vec![
                effect("shipped:Rain", KindView::Builtin),
                effect("user:Starry night", KindView::User),
            ];
            effects.extend(self.library().list_effects()?.into_iter().map(Into::into));
            Ok(EffectsView { effects })
        }
        fn effect(&self, id: &str) -> Result<EffectSourceView, Failure> {
            let effect = self
                .effects()?
                .effects
                .into_iter()
                .find(|e| e.id == id)
                .ok_or_else(|| Failure::new("effectNotFound").with("name", id))?;
            Ok(EffectSourceView {
                source: self
                    .file(&effect.name)
                    .unwrap_or_else(|| format!("// {}", effect.name)),
                effect,
            })
        }
        fn presets(&self, effect: Option<&str>) -> Result<PresetsView, Failure> {
            Ok(super::super::views::presets_view(
                &self.library().read_settings()?,
                effect,
            ))
        }
        fn automations(&self) -> Result<AutomationsView, Failure> {
            Ok(AutomationsView {
                paused: true,
                rules: Vec::new(),
            })
        }
        fn check_automation(&self, rule: &Value) -> Result<CheckView, Failure> {
            Ok(super::super::views::check_view(
                rule,
                &[KEYBOARD],
                &chrono::Utc::now(),
            ))
        }
        fn signals(&self) -> Result<SignalsView, Failure> {
            Ok(SignalsView {
                receiving: false,
                signals: Vec::new(),
            })
        }
        fn target(
            &self,
            device: DeviceRef,
            region: Option<&str>,
        ) -> Result<&'static Layout, Failure> {
            let layout = super::super::domain::known(device)?;
            super::super::domain::lights(layout, region)
        }
        fn save_effect(&self, name: &str, source: &str) -> Result<SavedEffectView, Failure> {
            let (entry, hash) = self.library().add_effect(name, source)?;
            Ok(super::super::domain::saved(entry, hash))
        }
        fn save_preset(
            &self,
            effect: &str,
            name: &str,
            values: &Map<String, Value>,
            bindings: Bindings,
        ) -> Result<PresetsView, Failure> {
            let manifest = super::super::domain::entry(&self.library(), effect)?.manifest;
            let values = authoring::settings_of(&manifest, values, &bindings)?;
            let mut settings = self.library().read_settings()?;
            settings.save_preset(effect, name, values, bindings)?;
            self.library().write_settings(&settings)?;
            self.presets(Some(effect))
        }
        fn rename_preset(
            &self,
            effect: &str,
            from: &str,
            to: &str,
        ) -> Result<PresetsView, Failure> {
            let mut settings = self.library().read_settings()?;
            settings.rename_preset(effect, from, to)?;
            self.library().write_settings(&settings)?;
            self.presets(Some(effect))
        }
    }

    /// The stand-in for the main thread's queue: what is sent there runs, in
    /// order, whatever became of the call that sent it.
    struct Queue(Arc<Fixture>);

    impl Host for Queue {
        type Domain = Fixture;
        async fn with<T, F>(&self, call: F) -> Result<T, Failure>
        where
            T: Send + 'static,
            F: FnOnce(&Self::Domain) -> Result<T, Failure> + Send + 'static,
        {
            use std::sync::atomic::Ordering;
            let fixture = Arc::clone(&self.0);
            fixture.arrived.fetch_add(1, Ordering::SeqCst);
            tokio::spawn(async move {
                fixture.gate.acquire().await.unwrap().forget();
                call(&fixture)
            })
            .await
            .unwrap()
        }
    }

    #[derive(Clone)]
    pub(in crate::mcp) struct Assistant {
        version: ProtocolVersion,
        name: &'static str,
    }

    impl ClientHandler for Assistant {
        fn get_info(&self) -> ClientConfig {
            let mut info = ClientConfig::new(
                ClientCapabilities::default(),
                Implementation::new(self.name, "1.0"),
            );
            info.protocol_version = self.version.clone();
            info
        }
    }

    /// A server on one end of an in-memory stream, and a client on the other,
    /// speaking `version`.
    async fn connect(
        version: ProtocolVersion,
    ) -> (
        rmcp::service::RunningService<rmcp::RoleClient, Assistant>,
        Arc<Connections>,
    ) {
        connect_to(Fixture::new(), version).await
    }

    pub(in crate::mcp) async fn connect_to(
        fixture: Arc<Fixture>,
        version: ProtocolVersion,
    ) -> (
        rmcp::service::RunningService<rmcp::RoleClient, Assistant>,
        Arc<Connections>,
    ) {
        connect_as("test-assistant\u{7}", fixture, version).await
    }

    pub(in crate::mcp) async fn connect_as(
        name: &'static str,
        fixture: Arc<Fixture>,
        version: ProtocolVersion,
    ) -> (
        rmcp::service::RunningService<rmcp::RoleClient, Assistant>,
        Arc<Connections>,
    ) {
        let connections = Arc::new(Connections::default());
        let client_end = serve(&fixture, &connections);
        let lifecycle = if version.as_str() >= ProtocolVersion::V_2026_07_28.as_str() {
            ClientLifecycleMode::Discover {
                preferred_versions: vec![version.clone()],
            }
        } else {
            ClientLifecycleMode::Initialize
        };
        let client = Assistant { version, name }
            .serve_with_lifecycle(client_end, lifecycle)
            .await
            .expect("the client connects");
        (client, connections)
    }

    /// A connection to a server on `fixture`: the assistant's end.
    pub(in crate::mcp) fn serve(
        fixture: &Arc<Fixture>,
        connections: &Arc<Connections>,
    ) -> tokio::io::DuplexStream {
        let server = Server::new(
            Arc::new(Queue(Arc::clone(fixture))),
            Arc::clone(connections),
            connections.open(),
            Arc::clone(&fixture.asking),
        );
        let stop = fixture.activation.lock().unwrap().child_token();
        let (server_end, client_end) = tokio::io::duplex(64 * 1024);
        tokio::spawn(async move {
            if let Ok(running) = server.serve_with_ct(server_end, stop).await {
                let _ = running.waiting().await;
            }
        });
        client_end
    }

    pub(in crate::mcp) fn call(name: &'static str, arguments: Value) -> CallToolRequestParams {
        let mut params = CallToolRequestParams::new(name);
        params.arguments = arguments.as_object().cloned();
        params
    }

    fn text(result: &CallToolResult) -> String {
        match &result.content[0] {
            ContentBlock::Text(t) => t.text.clone(),
            other => panic!("not text: {other:?}"),
        }
    }

    /// The device a preview names is taken back by the tools: one built in for
    /// another machine too, which `layouts()` leaves out there.
    #[test]
    fn every_built_in_device_is_known() {
        for layout in candeo_device::definition::builtin() {
            let found = super::super::domain::known(DeviceRef::of(layout)).unwrap();
            assert_eq!(found.name, layout.name);
        }
        let nobody = DeviceRef { vid: 1, pid: 1 };
        assert!(super::super::domain::known(nobody).is_err());
    }

    /// A disk that fails names a file, and a path stays on the computer.
    #[test]
    fn an_internal_failure_names_no_file() {
        let written = Failure::unexpected("cannot write “C:/secret/place/Tide.ts”: full");
        let read = Failure::new("settingsUnreadable")
            .with("path", "~/secret/settings.json")
            .with("detail", "invalid type: string “secret”");
        for failure in [written, read] {
            let told = ToolError::from(&failure);
            assert_eq!(told.code, failure.code);
            let told = serde_json::to_string(&told).unwrap();
            assert!(!told.contains("secret"), "{told}");
            let read = format!("{:?}", resource_error("candeo://state", &failure));
            assert!(!read.contains("secret"), "{read}");
        }
    }

    /// The error a refused call carries.
    pub(in crate::mcp) fn refused(result: &CallToolResult) -> Value {
        assert_eq!(result.is_error, Some(true), "{result:?}");
        serde_json::from_str(&text(result)).unwrap()
    }

    #[test]
    fn every_tool_says_what_it_does_and_has_both_schemas() {
        let tools = tools();
        assert_eq!(tools.len(), 18);
        annotated(&tools);
        for tool in &tools {
            assert_eq!(tool.input_schema["type"], "object", "{}", tool.name);
            assert!(tool.output_schema.is_some(), "{}", tool.name);
            // Names as the specification allows them, and as §4.1 writes them.
            assert!(tool
                .name
                .chars()
                .all(|c| c.is_ascii_lowercase() || c == '_'));
        }
    }

    /// What each tool says it does to what the person has.
    fn annotated(tools: &[Tool]) {
        // Each of the six replaces or erases something, once the person agrees.
        let destructive = [
            "apply_effect",
            "stop_effect",
            "save_effect",
            "delete_effect",
            "save_preset",
            "delete_preset",
        ];
        for tool in tools {
            let destroys = destructive.contains(&&*tool.name);
            let writes = destroys || tool.name == "rename_preset";
            let again = !writes || tool.name == "stop_effect";
            let annotations = tool.annotations.as_ref().unwrap();
            assert_eq!(annotations.read_only_hint, Some(!writes), "{}", tool.name);
            assert_eq!(annotations.idempotent_hint, Some(again), "{}", tool.name);
            assert_eq!(annotations.destructive_hint, Some(destroys));
            assert_eq!(annotations.open_world_hint, Some(false));
        }
    }

    /// `check_automation`'s schema asks for one of `show` and `layer`, as the
    /// check does. Which effects, groups and keys exist is for the check alone.
    #[test]
    fn the_schema_of_a_rule_takes_one_branch_as_its_check_does() {
        let tools = tools();
        let check = tools.iter().find(|t| t.name == "check_automation").unwrap();
        let schema = serde_json::Value::Object((*check.input_schema).clone());
        let schema = jsonschema::validator_for(&schema).expect("a schema");
        let effect = serde_json::json!({ "effect": "shipped:Clock" });
        for (branches, accepted) in [
            (serde_json::json!({ "show": effect }), true),
            (serde_json::json!({ "layer": effect }), true),
            (serde_json::json!({ "layer": effect, "show": null }), true),
            (
                serde_json::json!({ "layer": effect, "show": effect }),
                false,
            ),
            (serde_json::json!({}), false),
        ] {
            let mut rule = serde_json::json!({
                "id": "x", "enabled": true, "devices": [KEYBOARD],
                "when": { "kind": "idle", "minutes": 10 }
            });
            for (branch, value) in branches.as_object().unwrap() {
                rule[branch] = value.clone();
            }
            let input = serde_json::json!({ "rule": rule });
            assert_eq!(schema.is_valid(&input), accepted, "{branches}");
            let checked =
                crate::automations::resolver::parse(std::slice::from_ref(&rule)).remove(0);
            assert_eq!(checked.is_ok(), accepted, "{branches}: {checked:?}");
        }

        // How long is described too; where it can be so is for the check alone.
        for (until, described) in [
            (serde_json::json!(true), true),
            (serde_json::json!("key"), false),
        ] {
            let rule = serde_json::json!({
                "id": "x", "enabled": true, "devices": [KEYBOARD], "layer": effect,
                "when": { "kind": "idle", "minutes": 10 },
                "for": { "seconds": 10, "untilPressed": until }
            });
            assert_eq!(
                schema.is_valid(&serde_json::json!({ "rule": rule })),
                described
            );
            assert!(crate::automations::resolver::parse(&[rule])
                .remove(0)
                .is_err());
        }
        let written = serde_json::to_string(&check.input_schema).unwrap();
        assert!(written.contains("untilPressed"), "{written}");

        // An application is described with the name the check needs.
        for (when, accepted) in [
            (
                serde_json::json!({ "kind": "app", "name": "Code.exe" }),
                true,
            ),
            (serde_json::json!({ "kind": "app" }), false),
        ] {
            let rule = serde_json::json!({
                "id": "x", "enabled": true, "devices": [KEYBOARD], "layer": effect, "when": when
            });
            assert_eq!(
                schema.is_valid(&serde_json::json!({ "rule": rule })),
                accepted
            );
            let checked = crate::automations::resolver::parse(&[rule]).remove(0);
            assert_eq!(checked.is_ok(), accepted);
        }
    }

    /// Both revisions reach the same tools over the same stream, and each tool
    /// answers on the fixtures.
    #[tokio::test]
    async fn each_tool_answers_in_both_revisions() {
        for version in [ProtocolVersion::V_2026_07_28, ProtocolVersion::V_2025_11_25] {
            let (client, connections) = connect(version.clone()).await;
            let listed = client.list_all_tools().await.unwrap();
            assert_eq!(listed.len(), 18, "{version}");
            // What an assistant receives, annotations included.
            annotated(&listed);
            assert_eq!(
                serde_json::to_value(&listed).unwrap(),
                serde_json::to_value(tools()).unwrap()
            );

            let devices = client
                .call_tool(call("list_devices", serde_json::json!({})))
                .await
                .unwrap();
            assert_eq!(devices.is_error, Some(false));
            let structured = devices.structured_content.clone().unwrap();
            assert_eq!(structured["devices"][0]["device"]["vid"], 0x1532);
            // Also as text, for clients that read no structured content.
            assert_eq!(
                serde_json::from_str::<Value>(&text(&devices)).unwrap(),
                structured
            );

            let layout = client
                .call_tool(call(
                    "get_layout",
                    serde_json::json!({ "device": { "vid": 0x1532, "pid": 0x0292 } }),
                ))
                .await
                .unwrap();
            assert_eq!(layout.structured_content.unwrap()["cols"], 2);

            let users = client
                .call_tool(call("list_effects", serde_json::json!({ "kind": "user" })))
                .await
                .unwrap();
            let users = users.structured_content.unwrap();
            assert_eq!(users["effects"].as_array().unwrap().len(), 1);
            assert_eq!(users["effects"][0]["id"], "user:Starry night");

            let rain = client
                .call_tool(call(
                    "get_effect",
                    serde_json::json!({ "id": "shipped:Rain" }),
                ))
                .await
                .unwrap();
            assert_eq!(rain.structured_content.unwrap()["source"], "// Rain");

            for name in ["list_presets", "list_automations", "list_signals"] {
                let result = client
                    .call_tool(call(name, serde_json::json!({})))
                    .await
                    .unwrap();
                assert_eq!(result.is_error, Some(false), "{name}");
            }

            let check = client
                .call_tool(call(
                    "check_automation",
                    serde_json::json!({ "rule": { "id": "x", "when": { "kind": "idle", "minutes": 0 } } }),
                ))
                .await
                .unwrap();
            assert_eq!(check.structured_content.unwrap()["ok"], false);

            // The assistant's name, cleaned of what cannot be shown.
            assert_eq!(connections.names(), ["test-assistant"]);
            client.cancel().await.unwrap();
        }
    }

    #[tokio::test]
    async fn the_api_comes_embedded_with_its_versions() {
        let (client, _) = connect(ProtocolVersion::V_2026_07_28).await;
        let api = client
            .call_tool(call("get_effects_api", serde_json::json!({})))
            .await
            .unwrap();
        let structured = api.structured_content.clone().unwrap();
        assert_eq!(structured["apiVersion"], 1);
        assert_eq!(structured["candeoVersion"], env!("CARGO_PKG_VERSION"));
        let embedded: Vec<&str> = api
            .content
            .iter()
            .filter_map(|c| match c {
                ContentBlock::Resource(r) => match &r.resource {
                    ResourceContents::TextResourceContents { uri, .. } => Some(uri.as_str()),
                    _ => None,
                },
                _ => None,
            })
            .collect();
        assert_eq!(embedded, [API_URI, GUIDE_URI]);
        client.cancel().await.unwrap();
    }

    /// A refusal is a tool result the model reads: its code, its parameters, its
    /// English text. Only an unknown tool is a protocol error.
    #[tokio::test]
    async fn refusals_are_tool_errors_with_their_code() {
        let (client, _) = connect(ProtocolVersion::V_2026_07_28).await;
        let missing = client
            .call_tool(call(
                "get_effect",
                serde_json::json!({ "id": "user:Nothing" }),
            ))
            .await
            .unwrap();
        assert_eq!(missing.is_error, Some(true));
        assert!(missing.structured_content.is_none());
        let error: Value = serde_json::from_str(&text(&missing)).unwrap();
        assert_eq!(error["code"], "effectNotFound");
        assert_eq!(error["params"]["name"], "user:Nothing");
        assert_eq!(error["message"], "No effect is named “user:Nothing”.");

        let wrong = client
            .call_tool(call(
                "get_layout",
                serde_json::json!({ "device": "the keyboard" }),
            ))
            .await
            .unwrap();
        assert_eq!(wrong.is_error, Some(true));
        let error: Value = serde_json::from_str(&text(&wrong)).unwrap();
        assert_eq!(error["code"], "mcpInvalidArguments");

        let unknown = client
            .call_tool(call("light_everything", serde_json::json!({})))
            .await;
        assert!(unknown.is_err());
        client.cancel().await.unwrap();
    }

    #[tokio::test]
    async fn every_resource_reads() {
        let (client, _) = connect(ProtocolVersion::V_2026_07_28).await;
        let listed = client.list_all_resources().await.unwrap();
        let uris: Vec<&str> = listed.iter().map(|r| r.uri.as_str()).collect();
        for uri in [
            API_URI,
            GUIDE_URI,
            EXAMPLE_URI,
            STATE_URI,
            DEFAULT_LAYOUT_URI,
            "candeo://effects/shipped/Rain",
            "candeo://effects/user/Starry%20night",
            "candeo://devices/1532-0292/layout",
        ] {
            assert!(uris.contains(&uri), "{uri} not in {uris:?}");
            let read = client
                .read_resource(ReadResourceRequestParams::new(uri))
                .await
                .unwrap_or_else(|e| panic!("{uri}: {e}"));
            assert_eq!(read.cache_scope, Some(CacheScope::Private), "{uri}");
            assert!(!read.contents.is_empty(), "{uri}");
        }
        let example = client
            .read_resource(ReadResourceRequestParams::new(EXAMPLE_URI))
            .await
            .unwrap();
        let ResourceContents::TextResourceContents { text, meta, .. } = &example.contents[0] else {
            panic!("not text");
        };
        assert!(text.contains("from '@candeo/effects-api'"));
        assert_eq!(meta.as_ref().unwrap().0["apiVersion"], 1);

        let templates = client.list_all_resource_templates().await.unwrap();
        assert_eq!(templates.len(), 2);

        for uri in [
            "candeo://effects/user/Nothing",
            "candeo://devices/0001-0002/layout",
            "candeo://nothing",
        ] {
            assert!(
                client
                    .read_resource(ReadResourceRequestParams::new(uri))
                    .await
                    .is_err(),
                "{uri}"
            );
        }
        client.cancel().await.unwrap();
    }

    #[test]
    fn uris_read_back_what_they_name() {
        assert_eq!(
            Uri::parse("candeo://devices/1532-0292/layout"),
            Some(Uri::Layout(Some(KEYBOARD)))
        );
        assert_eq!(layout_uri(KEYBOARD), "candeo://devices/1532-0292/layout");
        let uri = effect_uri("user:Pluie d'été").unwrap();
        assert_eq!(
            Uri::parse(&uri),
            Some(Uri::Effect("user:Pluie d'été".into()))
        );
        assert_eq!(Uri::parse("candeo://effects/elsewhere/Rain"), None);
        assert_eq!(Uri::parse("candeo://devices/1532-292/layout"), None);
        assert_eq!(Uri::parse("candeo://effects/user/%zz"), None);
    }

    #[tokio::test]
    async fn calls_beyond_twenty_a_second_are_refused() {
        let (client, _) = connect(ProtocolVersion::V_2026_07_28).await;
        let mut refused = 0;
        for _ in 0..(CALLS_PER_SECOND + 5) {
            let result = client
                .call_tool(call("list_signals", serde_json::json!({})))
                .await
                .unwrap();
            if result.is_error == Some(true) {
                let error: Value = serde_json::from_str(&text(&result)).unwrap();
                assert_eq!(error["code"], "mcpTooManyCalls");
                refused += 1;
            }
        }
        assert!(refused >= 5, "{refused}");
        client.cancel().await.unwrap();
    }

    #[test]
    fn the_rate_limit_is_a_sliding_second() {
        let mut limit = RateLimit::default();
        let start = Instant::now();
        for _ in 0..CALLS_PER_SECOND {
            assert!(limit.allow(start));
        }
        assert!(!limit.allow(start + Duration::from_millis(999)));
        assert!(limit.allow(start + Duration::from_secs(1)));
    }

    /// What the log keeps of a session, at the most verbose level and with the
    /// MCP library held as the application holds it: the connection, the
    /// assistant and the tool, never a source, an argument or a value.
    #[tokio::test]
    async fn the_log_holds_no_source_argument_or_value() {
        let capture = crate::journal::tests::captured();
        // Its own name: other tests run meanwhile, and log too.
        let version = ProtocolVersion::V_2026_07_28;
        let (client, _) = connect_as("log reader", Fixture::new(), version).await;
        client
            .call_tool(call(
                "get_effect",
                serde_json::json!({ "id": "shipped:Rain" }),
            ))
            .await
            .unwrap();
        client
            .call_tool(call(
                "check_automation",
                serde_json::json!({ "rule": { "id": "x", "when": { "kind": "signal", "name": "door", "equals": "open-sesame" } } }),
            ))
            .await
            .unwrap();
        client
            .read_resource(ReadResourceRequestParams::new(
                "candeo://effects/user/Starry%20night",
            ))
            .await
            .unwrap();
        client
            .call_tool(call(
                "get_layout",
                serde_json::json!({ "device": "a secret device" }),
            ))
            .await
            .unwrap();
        client
            .call_tool(call(
                "save_effect",
                serde_json::json!({ "name": "Ebb", "source": TIDE }),
            ))
            .await
            .unwrap();
        client
            .call_tool(call(
                "save_effect",
                serde_json::json!({ "name": "Ebb broken", "source": "throw 'a secret source'" }),
            ))
            .await
            .unwrap();
        client
            .call_tool(call(
                "save_preset",
                serde_json::json!({ "effect": "user:Ebb", "name": "Ebb slow", "values": { "speed": 0.0415 } }),
            ))
            .await
            .unwrap();
        client.cancel().await.unwrap();

        // What MCP and its library wrote.
        let log: String = capture
            .text()
            .lines()
            .filter(|line| line.contains("candeo_desktop_lib::mcp") || line.contains("rmcp"))
            .map(|line| format!("{line}\n"))
            .collect();
        assert!(log.contains("assistant read"), "{log}");
        assert!(log.contains("tool=get_effect"), "{log}");
        // One line at `info` for each call that writes, done or refused.
        let wrote: Vec<&str> = log
            .lines()
            .filter(|line| line.contains("assistant wrote") && line.contains("\"log reader\""))
            .collect();
        assert_eq!(wrote.len(), 3, "{log}");
        for (line, says) in wrote.iter().zip([
            [
                "tool=\"save_effect\"",
                "effect=\"user:Ebb\"",
                "outcome=\"done\"",
            ],
            [
                "tool=\"save_effect\"",
                "confirmed=\"not needed\"",
                "outcome=\"effectInvalid\"",
            ],
            [
                "tool=\"save_preset\"",
                "effect=\"user:Ebb\"",
                "outcome=\"done\"",
            ],
        ]) {
            assert!(line.contains("INFO"), "{line}");
            assert!(line.contains("confirmed=\"not needed\""), "{line}");
            for says in says {
                assert!(line.contains(says), "{says} not in {line}");
            }
        }
        // A name not recognised, and a preset's title, are what someone typed.
        assert!(!wrote.concat().contains("Ebb broken"), "{log}");
        assert!(!wrote.concat().contains("Ebb slow"), "{log}");
        for secret in [
            "// Rain",
            "// Starry night",
            "open-sesame",
            "a secret device",
            "Starry",
            "a secret source",
            "hsv(",
            // Nothing a line's time could hold.
            "0.0415",
        ] {
            assert!(!log.contains(secret), "{secret} logged:\n{log}");
        }
    }

    #[test]
    fn an_assistant_name_is_shown_safely() {
        assert_eq!(assistant_name("  Claude Code\n"), "Claude Code");
        assert_eq!(assistant_name(&"x".repeat(200)).len(), MAX_NAME);
    }

    /// The guide names every tool it tells the model to use, and they exist.
    #[test]
    fn the_guide_names_existing_tools() {
        let names: Vec<String> = tools().iter().map(|t| t.name.to_string()).collect();
        for tool in [
            "get_effects_api",
            "get_layout",
            "list_effects",
            "get_effect",
            "validate_effect",
            "preview_effect",
            "save_effect",
        ] {
            assert!(names.iter().any(|n| n == tool));
            assert!(API_GUIDE.contains(tool), "{tool} not in the guide");
            assert!(
                tool.starts_with("get_") || tool == "list_effects" || {
                    create_effect_text("", None).contains(tool)
                },
                "{tool} not in the prompt"
            );
        }
    }

    /// An assistant copies the guide's examples: each must work as it is.
    #[test]
    fn every_example_of_the_guide_works() {
        let examples: Vec<&str> = API_GUIDE
            .split("```ts\n")
            .skip(1)
            .map(|rest| rest.split("```").next().unwrap())
            .collect();
        assert!(!examples.is_empty());
        for source in examples.into_iter().chain([example().as_str()]) {
            let checked = authoring::validate(source, None);
            assert!(checked.ok, "{:?}\n{source}", checked.diagnostics);
        }
    }

    /// An effect moving across the keyboard.
    const TIDE: &str = "import { defineEffect, hsv } from '@candeo/effects-api'

export default defineEffect({
  description: { en: 'A tide of blues', fr: 'Une marée de bleus' },
  params: { speed: { kind: 'number', label: 'Speed', min: 0, max: 100, default: 60 } },
  render({ layout, time, frame, params }) {
    for (const key of layout.keys) {
      frame.set(key, hsv(200 + 40 * Math.sin(time * params.speed / 20 + key.col), 1, 1))
    }
  },
})
";

    /// What this phase is for, through the protocol and with no device: a
    /// malformed effect, what is wrong with it, its correction, a look at it and
    /// a save; then nothing it can call writes over what exists.
    #[tokio::test]
    async fn an_effect_is_corrected_looked_at_and_saved() {
        let fixture = Fixture::new();
        let (client, _) = connect_to(Arc::clone(&fixture), ProtocolVersion::V_2026_07_28).await;
        let ask = |name: &'static str, arguments: Value| {
            let client = &client;
            async move { client.call_tool(call(name, arguments)).await.unwrap() }
        };

        let broken = TIDE.replace("key.col), 1, 1))", "key.col), 1, 1)");
        let checked = ask("validate_effect", serde_json::json!({ "source": broken })).await;
        let checked = checked.structured_content.unwrap();
        assert_eq!(checked["ok"], false);
        assert_eq!(checked["diagnostics"][0]["step"], "syntax");
        assert_eq!(checked["diagnostics"][0]["line"], 9);

        let refusal = ask(
            "save_effect",
            serde_json::json!({ "name": "Tide", "source": broken }),
        )
        .await;
        let refusal = refused(&refusal);
        assert_eq!(refusal["code"], "effectInvalid");
        assert_eq!(refusal["diagnostics"], checked["diagnostics"]);
        assert_eq!(fixture.file("Tide"), None);

        let checked = ask("validate_effect", serde_json::json!({ "source": TIDE })).await;
        let checked = checked.structured_content.unwrap();
        assert_eq!(checked["ok"], true, "{checked}");
        assert_eq!(
            checked["declares"]["description"]["fr"],
            "Une marée de bleus"
        );
        assert_eq!(checked["declares"]["params"]["speed"]["default"], 60);
        assert_eq!(fixture.file("Tide"), None, "checking writes nothing");

        let seen = ask("preview_effect", serde_json::json!({ "source": TIDE })).await;
        let shown = seen.structured_content.clone().unwrap();
        let times: Vec<u64> = shown["frames"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| f["time"].as_u64().unwrap())
            .collect();
        assert_eq!(times, [0, 250, 500, 1000, 2000]);
        assert_eq!(shown["summary"]["lit"], 1.0);
        assert!(shown["summary"]["changing"].as_f64().unwrap() > 0.9);
        let ContentBlock::Image(image) = seen.content.last().unwrap() else {
            panic!("no picture");
        };
        assert_eq!(image.mime_type, "image/png");
        let png = base64::engine::general_purpose::STANDARD
            .decode(&image.data)
            .unwrap();
        assert!(png.starts_with(b"\x89PNG"));

        let saved = ask(
            "save_effect",
            serde_json::json!({ "name": "Tide", "source": TIDE }),
        )
        .await;
        let saved = saved.structured_content.unwrap();
        assert_eq!(saved["id"], "user:Tide");
        assert_eq!(saved["state"], "ready");
        assert_eq!(saved["diagnostics"], serde_json::json!([]));
        assert_eq!(fixture.file("Tide").as_deref(), Some(TIDE));
        let listed = ask("list_effects", serde_json::json!({ "kind": "user" })).await;
        let listed = listed.structured_content.unwrap().to_string();
        assert!(listed.contains("user:Tide"), "{listed}");

        // Its name is taken from here on, in any case.
        let other = TIDE.replace("200", "20");
        let taken = serde_json::json!({ "name": "tide", "source": other });
        assert_eq!(
            refused(&ask("save_effect", taken).await)["code"],
            "effectExists"
        );
        assert_eq!(fixture.file("Tide").as_deref(), Some(TIDE));

        let preset = |name: &str, speed: u32| serde_json::json!({ "effect": "user:Tide", "name": name, "values": { "speed": speed } });
        let presets = ask("save_preset", preset("Slow", 10)).await;
        assert_eq!(
            presets.structured_content.unwrap()["presets"][0]["name"],
            "Slow"
        );
        let again = preset("slow", 90);
        assert_eq!(
            refused(&ask("save_preset", again).await)["code"],
            "presetExists"
        );
        let renamed = ask(
            "rename_preset",
            serde_json::json!({ "effect": "user:Tide", "from": "Slow", "to": "Calm" }),
        )
        .await;
        let renamed = renamed.structured_content.unwrap();
        assert_eq!(renamed["presets"][0]["name"], "Calm");
        assert_eq!(renamed["presets"][0]["values"]["speed"], 10);
        client.cancel().await.unwrap();
    }

    #[tokio::test]
    async fn a_preview_takes_a_source_or_an_effect_and_a_region_its_device() {
        let (client, _) = connect(ProtocolVersion::V_2026_07_28).await;
        for arguments in [
            serde_json::json!({}),
            serde_json::json!({ "source": TIDE, "effect": "shipped:Rain" }),
            serde_json::json!({ "source": TIDE, "region": "lid" }),
            serde_json::json!({ "source": TIDE, "device": KEYBOARD, "region": "nowhere" }),
        ] {
            let result = client
                .call_tool(call("preview_effect", arguments.clone()))
                .await
                .unwrap();
            assert_eq!(
                refused(&result)["code"],
                "mcpInvalidArguments",
                "{arguments}"
            );
        }
        client.cancel().await.unwrap();
    }

    /// Everything a preview is given reaches the effect: an effect of the
    /// library, on the lights of one region, with a setting, a setting followed,
    /// a key pressed, a date and the instants asked for.
    #[tokio::test]
    async fn a_preview_is_given_all_that_the_call_says() {
        const SHOWS: &str = "export default {
  kinds: 'all', inputs: ['clock'],
  params: {
    given: { kind: 'number', label: 'G', min: 0, max: 255, default: 1 },
    followed: { kind: 'number', label: 'F', min: 0, max: 255, default: 1 },
  },
  render({ frame, params, clock }: any) {
    frame.fill({ r: params.given, g: params.followed, b: clock.seconds })
  },
}
";
        const PRESSED: &str = "export default { inputs: ['keys'], render({ frame, presses }: any) {
  for (const p of presses) frame.set(p.key, { r: 255, g: 255, b: 255 }) } }
";
        let (client, _) = connect(ProtocolVersion::V_2026_07_28).await;
        let ask = |name: &'static str, arguments: Value| {
            let client = &client;
            async move { client.call_tool(call(name, arguments)).await.unwrap() }
        };
        let saved = serde_json::json!({ "name": "Shows", "source": SHOWS });
        ask("save_effect", saved).await;
        let (device, region) = candeo_device::definition::builtin()
            .iter()
            .find_map(|l| Some((DeviceRef::of(l), l.regions.first()?)))
            .unwrap();
        let shown = ask(
            "preview_effect",
            serde_json::json!({
                "effect": "user:Shows", "device": device, "region": region.id,
                "params": { "given": 16 }, "bindings": { "followed": "signal:build" },
                "inputs": { "signals": { "build": 32 }, "clock": "2026-01-01T12:00:03" },
                "times": [2000, 0], "image": "none",
            }),
        )
        .await;
        assert_eq!(shown.content.len(), 1, "no picture asked for");
        let as_text: Value = serde_json::from_str(&text(&shown)).unwrap();
        let shown = shown.structured_content.unwrap();
        assert_eq!(as_text, shown);
        assert_eq!(shown["device"], serde_json::json!(device));
        let all = |colour: &str| vec![colour.to_owned(); region.positions.len()];
        assert_eq!(
            shown["frames"],
            serde_json::json!([
                { "time": 0, "lights": all("#102003") },
                { "time": 2000, "lights": all("#102005") },
            ])
        );

        let light = crate::default_layout().keys[0].index;
        let pressed = ask(
            "preview_effect",
            serde_json::json!({
                "source": PRESSED, "times": [0, 500],
                "inputs": { "presses": [{ "light": light, "time": 400 }] },
            }),
        )
        .await;
        let frames = &pressed.structured_content.unwrap()["frames"];
        let lit = |frame: &Value| frame.to_string().matches("#ffffff").count();
        assert_eq!([lit(&frames[0]), lit(&frames[1])], [0, 1]);
        assert_eq!(
            frames[1]["lights"][0], "#ffffff",
            "the key pressed, no other"
        );
        client.cancel().await.unwrap();
    }

    /// What is saved or refused past the syntax: a source failing as it loads,
    /// one tripping at some instant, a preset's settings.
    #[tokio::test]
    async fn what_is_saved_is_what_works() {
        let fixture = Fixture::new();
        let (client, _) = connect_to(Arc::clone(&fixture), ProtocolVersion::V_2025_11_25).await;
        let ask = |name: &'static str, arguments: Value| {
            let client = &client;
            async move { client.call_tool(call(name, arguments)).await.unwrap() }
        };
        let fails = serde_json::json!({ "name": "Fails", "source": "\nthrow new Error('no')" });
        let refusal = refused(&ask("save_effect", fails).await);
        assert_eq!(refusal["code"], "effectInvalid");
        assert_eq!(refusal["diagnostics"][0]["step"], "load");
        assert_eq!(refusal["diagnostics"][0]["line"], 2);
        assert_eq!(fixture.file("Fails"), None);

        let trips = "export default { render({ time, frame }: any) {
  if (time > 2) null!.x
  frame.fill({ r: 9, g: 9, b: 9 }) } }";
        let saved = ask(
            "save_effect",
            serde_json::json!({ "name": "Trips", "source": trips }),
        )
        .await;
        let saved = saved.structured_content.unwrap();
        assert_eq!(saved["diagnostics"][0]["step"], "render");
        assert_eq!(saved["diagnostics"][0]["line"], 2);
        assert_eq!(fixture.file("Trips").as_deref(), Some(trips));

        ask(
            "save_effect",
            serde_json::json!({ "name": "Tide", "source": TIDE }),
        )
        .await;
        for (preset, code) in [
            (
                serde_json::json!({ "effect": "user:Gone", "name": "A" }),
                "effectNotFound",
            ),
            (
                serde_json::json!({ "effect": "user:Tide", "name": "A", "values": { "hue": 1 } }),
                "mcpInvalidArguments",
            ),
            (
                serde_json::json!({ "effect": "user:Tide", "name": "A", "values": { "speed": 500 } }),
                "mcpInvalidArguments",
            ),
        ] {
            assert_eq!(refused(&ask("save_preset", preset).await)["code"], code);
        }
        // Nothing given: the effect's own settings. What a setting follows stays
        // with the preset, renamed too.
        let follows = serde_json::json!({
            "effect": "user:Tide", "name": "Loud", "bindings": { "speed": "sound:volume" },
        });
        ask("save_preset", follows).await;
        let renamed = ask(
            "rename_preset",
            serde_json::json!({ "effect": "user:Tide", "from": "Loud", "to": "Heard" }),
        )
        .await;
        let presets = renamed.structured_content.unwrap()["presets"].clone();
        assert_eq!(presets.as_array().unwrap().len(), 1);
        assert_eq!(presets[0]["name"], "Heard");
        assert_eq!(presets[0]["values"], serde_json::json!({ "speed": 60 }));
        assert_eq!(
            presets[0]["bindings"],
            serde_json::json!({ "speed": "sound:volume" })
        );
        client.cancel().await.unwrap();
    }

    /// One run at a time on a connection, the next one after it; a call
    /// cancelled while it waits never runs.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_connection_runs_one_effect_at_a_time() {
        use std::sync::atomic::{AtomicU32, Ordering};
        let connections = Arc::new(Connections::default());
        let server = Arc::new(Server::new(
            Arc::new(Queue(Fixture::new())),
            connections,
            1,
            Arc::default(),
        ));
        let (now, most) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicU32::new(0)));
        let runs: Vec<_> = (0..3)
            .map(|_| {
                let (server, now, most) = (server.clone(), now.clone(), most.clone());
                tokio::spawn(async move {
                    let run = move |_: &CancellationToken| {
                        most.fetch_max(now.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                        std::thread::sleep(Duration::from_millis(40));
                        now.fetch_sub(1, Ordering::SeqCst);
                    };
                    server.apart(&CancellationToken::new(), run).await.unwrap();
                })
            })
            .collect();
        for run in runs {
            run.await.unwrap();
        }
        assert_eq!(most.load(Ordering::SeqCst), 1);

        let cancelled = CancellationToken::new();
        cancelled.cancel();
        let held = Arc::clone(&server.engine).lock_owned().await;
        assert!(server.apart(&cancelled, |_| ()).await.is_err());
        drop(held);
    }

    #[tokio::test]
    async fn the_prompt_brings_the_guide_the_api_and_the_layout() {
        let (client, _) = connect(ProtocolVersion::V_2026_07_28).await;
        let listed = client.list_all_prompts().await.unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].name, "create_effect");
        let get = |arguments: Value| {
            let mut request = GetPromptRequestParams::new("create_effect");
            request.arguments = arguments.as_object().cloned();
            client.get_prompt(request)
        };
        for (arguments, layout) in [
            (
                serde_json::json!({ "description": "A lighthouse sweeping" }),
                DEFAULT_LAYOUT_URI,
            ),
            (
                serde_json::json!({ "description": "A lighthouse sweeping", "device": "0x1532:0x0292" }),
                "candeo://devices/1532-0292/layout",
            ),
        ] {
            let prompt = get(arguments).await.unwrap();
            let ContentBlock::Text(asked) = &prompt.messages[0].content else {
                panic!("not text");
            };
            assert!(asked.text.contains("A lighthouse sweeping"));
            let whole = serde_json::to_string(&prompt).unwrap();
            let name = if layout == DEFAULT_LAYOUT_URI {
                "Default"
            } else {
                "Fixture"
            };
            for held in [name, "Check, look, save", "export function mix"] {
                assert!(whole.contains(held), "{held} not attached");
            }
            let attached: Vec<&str> = prompt.messages[1..]
                .iter()
                .map(|m| match &m.content {
                    ContentBlock::Resource(r) => match &r.resource {
                        ResourceContents::TextResourceContents { uri, .. } => uri.as_str(),
                        other => panic!("{other:?}"),
                    },
                    other => panic!("{other:?}"),
                })
                .collect();
            assert_eq!(attached, [GUIDE_URI, API_URI, layout]);
        }
        assert!(get(serde_json::json!({})).await.is_err());
        let nowhere = serde_json::json!({ "description": "x", "device": "keyboard" });
        assert!(get(nowhere).await.is_err());
        client.cancel().await.unwrap();
    }
}
