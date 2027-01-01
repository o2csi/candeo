//! What an assistant changes, from its call to the files: the server through
//! rmcp's client, on the real settings and library, the lights, the window and
//! the main thread's queue standing in ([`Fixture`], in `server.rs`).

use std::sync::Arc;
use std::time::Duration;

use candeo_device::Layout;
use rmcp::model::{CallToolResult, ProtocolVersion};
use rmcp::service::RunningService;
use rmcp::RoleClient;
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
use tokio::task::JoinHandle;

use super::changes::Candeo;
use super::request::Answer;
use super::server::tests::{
    call, connect_as, connect_to, refused, serve, Assistant, Fails, Fixture, Told, KEYBOARD,
};
use crate::activity::{Cause, Change};
use crate::automations::InterruptionStatus;
use crate::runtime::LayerEngineStatus;
use crate::storage::Settings;
use crate::DeviceRef;

/// Lights everything in red, as bright as `speed`: a frame says which value it
/// was drawn with.
const GLOW: &str = "export default {
  kinds: 'all',
  params: {
    speed: { kind: 'number', label: 'Speed', min: 0, max: 100, default: 60 },
    word: { kind: 'text', label: 'Word', default: 'calm' },
  },
  render({ frame, params }: any) { frame.fill({ r: params.speed, g: 0, b: 0 }) },
}
";

/// A device split into regions: `keyboard`, `lid`, `base` and `power`.
const ZONES: DeviceRef = DeviceRef {
    vid: 0x187c,
    pid: 0x0550,
};

fn zones() -> &'static Layout {
    super::domain::known(ZONES).unwrap()
}

/// A connected assistant, and what it reaches.
struct Bench {
    f: Arc<Fixture>,
    client: RunningService<RoleClient, Assistant>,
}

type Calling = JoinHandle<Option<CallToolResult>>;

/// Waits until a request shows, on the real clock: a test may hold the other.
async fn asked(f: &Fixture) {
    let since = std::time::Instant::now();
    while f.asking.shown().is_none() {
        assert!(since.elapsed() < Duration::from_secs(20), "nothing asked");
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
}

impl Bench {
    /// The person has the effect *Glow* and its preset *Calm*; it runs on the
    /// keyboard, with a speed of 30 there.
    async fn new() -> Self {
        let f = Fixture::new();
        let store = f.library();
        store.add_effect("Glow", GLOW).unwrap();
        patch(
            &f,
            json!({
                "activeEffects": [{ "vid": 0x1532, "pid": 0x0292, "effect": "user:Glow" }],
                "effectParams": [{
                    "vid": 0x1532, "pid": 0x0292, "effect": "user:Glow", "values": { "speed": 30 },
                }],
                "presets": [{
                    "effect": "user:Glow", "name": "Calm",
                    "values": { "speed": 10, "word": "calm" }, "bindings": {},
                }],
            }),
        );
        f.lights(KEYBOARD, None, Some("user:Glow"));
        let (client, _) = connect_to(Arc::clone(&f), ProtocolVersion::V_2025_11_25).await;
        Self { f, client }
    }

    fn start(&self, tool: &'static str, arguments: Value) -> Calling {
        let peer = self.client.peer().clone();
        tokio::spawn(async move { peer.call_tool(call(tool, arguments)).await.ok() })
    }

    /// Calls, and waits for the window to show its request.
    async fn ask(&self, tool: &'static str, arguments: Value) -> (Calling, Value) {
        let before = shown_id(&self.f);
        let calling = self.start(tool, arguments);
        for _ in 0..5000 {
            if shown_id(&self.f) != before {
                if let Some(request) = self.f.asking.shown() {
                    // Its window comes forward too: the call only waits now.
                    let came = self.f.came();
                    tokio::time::sleep(Duration::from_millis(5)).await;
                    if came == self.f.came() {
                        return (calling, request);
                    }
                }
            }
            if calling.is_finished() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        panic!("{tool} asked nothing: {:?}", calling.await);
    }

    /// Calls what asks nobody, and says how it went.
    async fn done(&self, tool: &'static str, arguments: Value) -> CallToolResult {
        let calling = self.start(tool, arguments);
        let result = tokio::time::timeout(Duration::from_secs(20), calling).await;
        assert_eq!(self.f.asking.shown(), None, "{tool} asked");
        result.unwrap().unwrap().unwrap()
    }

    fn answer(&self, answer: Answer) {
        let id = shown_id(&self.f);
        assert!(self.f.asking.answer("main", id, answer).unwrap());
    }

    fn state(&self) -> State {
        state(&self.f)
    }
}

const YES: Answer = Answer::Agreed { always: false };
const ALWAYS: Answer = Answer::Agreed { always: true };

async fn ended(calling: Calling) -> CallToolResult {
    calling.await.unwrap().expect("the call is answered")
}

/// The code of a call that was refused.
async fn code(calling: Calling) -> String {
    refused(&ended(calling).await)["code"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn succeeded(result: &CallToolResult) -> Value {
    assert_eq!(result.is_error, Some(false), "{result:?}");
    result.structured_content.clone().unwrap()
}

fn shown_id(f: &Fixture) -> u64 {
    f.asking
        .shown()
        .map_or(0, |request| request["id"].as_u64().unwrap())
}

/// Sets keys of `settings.json`, the others left as they are.
fn patch(f: &Fixture, keys: Value) {
    f.change(|settings| {
        let mut whole = serde_json::to_value(&*settings).unwrap();
        for (key, value) in keys.as_object().unwrap() {
            whole[key] = value.clone();
        }
        *settings = serde_json::from_value::<Settings>(whole).unwrap();
    });
}

/// Everything a change could touch.
#[derive(Debug, PartialEq)]
struct State {
    settings: String,
    files: Vec<(String, String)>,
    lights: Vec<Told>,
}

fn state(f: &Fixture) -> State {
    let effects = f.folder.path().join("effects");
    let mut files: Vec<(String, String)> = std::fs::read_dir(effects)
        .unwrap()
        .map(|file| file.unwrap())
        .filter(|file| file.file_type().unwrap().is_file())
        .map(|file| {
            let name = file.file_name().to_string_lossy().into_owned();
            (name, std::fs::read_to_string(file.path()).unwrap())
        })
        .collect();
    files.sort();
    State {
        settings: std::fs::read_to_string(settings_file(f)).unwrap_or_default(),
        files,
        lights: lights(f),
    }
}

/// What the lights and the window were told, showing the window apart.
fn lights(f: &Fixture) -> Vec<Told> {
    let told = f.told.lock().unwrap();
    told.iter()
        .filter(|t| **t != Told::Revealed)
        .cloned()
        .collect()
}

fn settings_file(f: &Fixture) -> std::path::PathBuf {
    f.folder.path().join("config").join("settings.json")
}

/// Has every write of the settings fail from now on, their reading going on.
fn unwritable(f: &Fixture) {
    std::fs::create_dir_all(settings_file(f).with_extension("json.tmp")).unwrap();
}

fn unreadable(f: &Fixture) {
    std::fs::write(settings_file(f), "{ not json").unwrap();
}

fn glow() -> String {
    GLOW.replace("g: 0", "g: 9")
}

fn write(f: &Fixture, name: &str, source: &str) {
    let path = f.folder.path().join("effects").join(name);
    std::fs::write(path.with_extension("ts"), source).unwrap();
}

/// An effect Candeo brings, and its file.
fn ship(f: &Fixture, name: &str) -> std::path::PathBuf {
    let folder = f.folder.path().join("data").join("effects");
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join(name).with_extension("ts");
    std::fs::write(&file, GLOW).unwrap();
    patch(f, json!({ "shippedEffects": { name: "a hash" } }));
    file
}

fn rule(f: &Fixture, effect: &str) {
    f.runs(KEYBOARD, |status| {
        status.effect_id = Some(effect.to_owned())
    });
    rule_on(f, KEYBOARD, effect);
}

/// A rule shows its effect on the whole of a device.
fn rule_on(f: &Fixture, device: DeviceRef, effect: &str) {
    f.runs(device, |status| {
        status.running = true;
        status.interruption = Some(InterruptionStatus {
            rule: "r1".into(),
            name: "Noon".into(),
            effect: effect.to_owned(),
            until: None,
        });
    });
}

fn apply(more: Value) -> Value {
    with(json!({ "device": KEYBOARD, "effect": "user:Glow" }), more)
}

fn with(mut base: Value, more: Value) -> Value {
    for (key, value) in more.as_object().unwrap() {
        base[key] = value.clone();
    }
    base
}

/// The six calls that ask, each about something the bench has.
fn six() -> [(&'static str, Value); 6] {
    [
        ("apply_effect", apply(json!({ "params": { "speed": 5 } }))),
        ("stop_effect", json!({ "device": KEYBOARD })),
        (
            "save_effect",
            json!({ "name": "Glow", "source": glow(), "replace": true }),
        ),
        ("delete_effect", json!({ "id": "user:Glow" })),
        (
            "save_preset",
            json!({
                "effect": "user:Glow", "name": "Calm", "values": { "speed": 77 },
                "bindings": { "word": "signal:door" }, "replace": true,
            }),
        ),
        (
            "delete_preset",
            json!({ "effect": "user:Glow", "name": "Calm" }),
        ),
    ]
}

fn started(f: &Fixture) -> Vec<(Value, crate::runtime::Bindings)> {
    lights(f)
        .into_iter()
        .filter_map(|told| match told {
            Told::Started {
                params, bindings, ..
            } => Some((params, bindings)),
            _ => None,
        })
        .collect()
}

/// The keyboard, as the bench's library of devices says it.
fn keyboard_view() -> Value {
    json!({
        "device": KEYBOARD, "name": "DeathStalker V2 Pro", "present": true,
        "state": "adopted", "open": true, "unverified": false, "firmware": "v1.5",
        "lights": "keys", "lightCount": 106, "capabilities": ["matrix", "geometry"],
        "split": false, "regions": [], "reachingKeyboard": false,
    })
}

fn asks_first(f: &Fixture) -> bool {
    !f.settings().mcp.lighting_without_asking
}

fn without_asking(f: &Fixture) {
    f.change(|s| s.mcp.lighting_without_asking = true);
}

// ---------------------------------------------------------------- asking

#[tokio::test]
async fn each_change_waits_for_the_window_then_is_made_once() {
    for (tool, arguments) in six() {
        let bench = Bench::new().await;
        if tool == "delete_preset" {
            // Another one, which stays.
            let calm = json!({ "effect": "user:Glow", "name": "Calm", "values": {} });
            let loud = json!({
                "effect": "user:Glow", "name": "Loud",
                "values": { "speed": 90 }, "bindings": { "word": "signal:door" },
            });
            patch(&bench.f, json!({ "presets": [calm, loud] }));
        }
        let before = bench.state();
        let (calling, request) = bench.ask(tool, arguments).await;
        assert_eq!(request["assistant"], "test-assistant", "{tool}");
        assert_eq!(bench.state(), before, "{tool} acted before the answer");
        // The window came forward for it, once.
        assert_eq!(*bench.f.told.lock().unwrap(), [Told::Revealed], "{tool}");
        bench.answer(YES);
        let result = succeeded(&ended(calling).await);
        let f = &bench.f;
        match tool {
            "apply_effect" => {
                assert_eq!(result, keyboard_view());
                assert_eq!(started(f).len(), 1);
                assert_eq!(started(f)[0].0, json!({ "speed": 5, "word": "calm" }));
            }
            "stop_effect" => {
                assert_eq!(result, keyboard_view());
                let dark = Told::Dark(KEYBOARD, None, false);
                assert_eq!(lights(f).iter().filter(|t| **t == dark).count(), 1);
                assert_eq!(f.settings().active_effect(0x1532, 0x0292), None);
            }
            "save_effect" => {
                assert_eq!(result["id"], "user:Glow");
                assert_eq!(result["state"], "ready");
                assert_eq!(result["diagnostics"], json!([]));
                assert_eq!(f.file("Glow"), Some(glow()));
            }
            "delete_effect" => {
                assert_eq!(result, json!({ "deleted": "user:Glow" }));
                assert_eq!(f.file("Glow"), None);
                // Wherever it runs, the gallery's preview included.
                let stopped = Told::StoppedEverywhere("user:Glow".into());
                assert_eq!(lights(f).iter().filter(|t| **t == stopped).count(), 1);
                assert!(lights(f).contains(&Told::Changed("Deleted(\"user:Glow\")".into())));
                assert_eq!(f.settings().presets, []);
                assert_eq!(f.settings().active_effect(0x1532, 0x0292), None);
            }
            "save_preset" => {
                let bindings = json!({ "word": "signal:door" });
                let said = &result["presets"][0];
                assert_eq!(said["effect"], "user:Glow");
                assert_eq!(said["name"], "Calm");
                assert_eq!(said["values"]["speed"], 77);
                assert_eq!(said["bindings"], bindings);
                assert_eq!(f.settings().presets.len(), 1);
                assert_eq!(f.settings().presets[0].values["speed"], 77);
                assert_eq!(json!(f.settings().presets[0].bindings), bindings);
            }
            "delete_preset" => {
                assert_eq!(result["presets"].as_array().unwrap().len(), 1);
                let left = &result["presets"][0];
                assert_eq!(left["effect"], "user:Glow");
                assert_eq!(left["name"], "Loud");
                assert_eq!(left["values"], json!({ "speed": 90 }));
                assert_eq!(left["bindings"], json!({ "word": "signal:door" }));
                assert_eq!(f.settings().presets.len(), 1);
                assert_eq!(f.settings().presets[0].name, "Loud");
            }
            other => panic!("{other}"),
        }
        // The window hears of it once.
        let heard = lights(f);
        let heard = heard.iter().filter(|t| matches!(t, Told::Changed(_)));
        assert_eq!(heard.count(), 1, "{tool}");
        assert_eq!(f.asking.shown(), None, "{tool}");
    }
}

#[tokio::test]
async fn a_refusal_changes_nothing() {
    for (tool, arguments) in six() {
        let bench = Bench::new().await;
        let before = bench.state();
        let (calling, _) = bench.ask(tool, arguments).await;
        bench.answer(Answer::Refused);
        assert_eq!(code(calling).await, "mcpDeclined", "{tool}");
        assert_eq!(bench.state(), before, "{tool}");
        assert_eq!(bench.f.asking.shown(), None);
    }
}

#[tokio::test(start_paused = true)]
async fn nobody_answering_for_two_minutes_changes_nothing() {
    for (tool, arguments) in six() {
        let bench = Bench::new().await;
        let before = bench.state();
        let since = tokio::time::Instant::now();
        let (calling, _) = bench.ask(tool, arguments).await;
        assert_eq!(code(calling).await, "mcpNotConfirmed", "{tool}");
        let waited = since.elapsed();
        assert!(waited >= Duration::from_secs(120), "{waited:?}");
        assert!(waited < Duration::from_secs(122), "{waited:?}");
        assert_eq!(bench.state(), before, "{tool}");
        assert_eq!(bench.f.asking.shown(), None);
    }
}

/// The two minutes bound the answer, not the change it allows.
#[tokio::test(start_paused = true)]
async fn an_agreement_given_in_time_is_carried_out_after_it() {
    let bench = Bench::new().await;
    let (calling, _) = bench
        .ask("stop_effect", json!({ "device": KEYBOARD }))
        .await;
    bench.f.let_through(0);
    let came = bench.f.came();
    tokio::time::sleep(Duration::from_secs(119)).await;
    bench.answer(YES);
    bench.f.arrived(came + 1).await;
    tokio::time::sleep(Duration::from_secs(10)).await;
    bench.f.let_through(100);
    succeeded(&ended(calling).await);
    assert!(lights(&bench.f).contains(&Told::Dark(KEYBOARD, None, false)));
}

#[tokio::test]
async fn an_answer_goes_to_its_own_request_once_and_from_the_main_window() {
    let bench = Bench::new().await;
    let stop = || json!({ "device": KEYBOARD });
    let (first, _) = bench.ask("stop_effect", stop()).await;
    let earlier = shown_id(&bench.f);
    bench.answer(Answer::Refused);
    assert_eq!(code(first).await, "mcpDeclined");

    let before = bench.state();
    let (calling, _) = bench.ask("stop_effect", stop()).await;
    let asking = &bench.f.asking;
    assert!(!asking.answer("main", earlier, YES).unwrap());
    // The right number, from another window.
    let present = shown_id(&bench.f);
    assert!(asking.answer("other", present, YES).is_err());
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(bench.state(), before);
    assert_eq!(shown_id(&bench.f), present);

    assert!(asking.answer("main", present, YES).unwrap());
    assert!(!asking.answer("main", present, YES).unwrap());
    succeeded(&ended(calling).await);
    let dark = Told::Dark(KEYBOARD, None, false);
    let times = lights(&bench.f).iter().filter(|t| **t == dark).count();
    assert_eq!(times, 1);
}

#[tokio::test]
async fn one_request_waits_at_a_time_and_reading_goes_on() {
    let bench = Bench::new().await;
    let (calling, request) = bench
        .ask("stop_effect", json!({ "device": KEYBOARD }))
        .await;
    // The place is asked for before anything is drawn: this one would not render.
    let trips = "export default { render() { null!.x } }";
    bench.f.library().add_effect("Trips", trips).unwrap();
    let trips = json!({ "device": KEYBOARD, "effect": "user:Trips" });
    let second = bench.client.call_tool(call("apply_effect", trips)).await;
    assert_eq!(refused(&second.unwrap())["code"], "mcpConfirmationPending");
    let (other, _) = connect_to(Arc::clone(&bench.f), ProtocolVersion::V_2026_07_28).await;
    let delete = || {
        call(
            "delete_preset",
            json!({ "effect": "user:Glow", "name": "Calm" }),
        )
    };
    for client in [&bench.client, &other] {
        let second = client.call_tool(delete()).await.unwrap();
        assert_eq!(refused(&second)["code"], "mcpConfirmationPending");
        let read = client.call_tool(call("list_devices", json!({}))).await;
        succeeded(&read.unwrap());
        let preview = json!({ "effect": "user:Glow", "times": [0], "image": "none" });
        let seen = client.call_tool(call("preview_effect", preview)).await;
        succeeded(&seen.unwrap());
    }
    assert_eq!(bench.f.asking.shown(), Some(request));
    bench.answer(YES);
    succeeded(&ended(calling).await);
    // The place is free again.
    let (calling, _) = bench
        .ask(
            "delete_preset",
            json!({ "effect": "user:Glow", "name": "Calm" }),
        )
        .await;
    bench.answer(YES);
    succeeded(&ended(calling).await);
}

/// Q1: a drawing that fails or is cancelled frees the place.
#[tokio::test]
async fn a_drawing_that_fails_frees_the_place() {
    let bench = Bench::new().await;
    let store = bench.f.library();
    store
        .add_effect("Trips", "export default { render() { null!.x } }")
        .unwrap();
    let trips = json!({ "device": KEYBOARD, "effect": "user:Trips" });
    let refusal = refused(&bench.done("apply_effect", trips).await);
    assert_eq!(refusal["code"], "mcpEffectFails");
    assert_eq!(refusal["diagnostics"][0]["step"], "render");
    // Every frame trips the same way: said once.
    assert_eq!(refusal["diagnostics"].as_array().unwrap().len(), 1);
    let (calling, _) = bench
        .ask("stop_effect", json!({ "device": KEYBOARD }))
        .await;
    bench.answer(YES);
    succeeded(&ended(calling).await);
}

// ---------------------------------------------------------------- withdrawn

/// A call its client can cancel.
async fn cancellable(
    bench: &Bench,
    tool: &'static str,
    arguments: Value,
) -> rmcp::service::RequestHandle<RoleClient> {
    use rmcp::model::{CallToolRequest, ClientRequest};
    use rmcp::service::PeerRequestOptions;
    let request = ClientRequest::CallToolRequest(CallToolRequest::new(call(tool, arguments)));
    let options = PeerRequestOptions::no_options();
    let sent = bench.client.send_cancellable_request(request, options);
    sent.await.unwrap()
}

/// Agreed to, or needing no agreement, and cancelled before its closure runs.
#[tokio::test]
async fn a_call_cancelled_before_its_change_is_made_changes_nothing() {
    for asks in [true, false] {
        let bench = Bench::new().await;
        let f = &bench.f;
        let stop = json!({ "device": KEYBOARD });
        if !asks {
            without_asking(f);
            f.let_through(1);
        }
        let before = bench.state();
        let handle = cancellable(&bench, "stop_effect", stop).await;
        if asks {
            asked(f).await;
            f.arrived(2).await;
            f.let_through(0);
            bench.answer(YES);
            f.arrived(3).await;
        } else {
            f.arrived(2).await;
        }
        handle.cancel(None).await.unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
        f.let_through(100);
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(bench.state(), before, "asks: {asks}");
    }
}

/// Cancelled while its effect is drawn: the window is told of nothing.
#[tokio::test]
async fn a_call_cancelled_while_it_is_drawn_shows_nothing() {
    let bench = Bench::new().await;
    let f = &bench.f;
    let slow = "export default { render() { for (let i = 0; i < 2e5; i++); } }";
    f.library().add_effect("Slow", slow).unwrap();
    let told = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let tell = Arc::clone(&told);
    f.asking.on_change(move || {
        tell.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    });
    let slow = json!({ "device": KEYBOARD, "effect": "user:Slow" });
    let handle = cancellable(&bench, "apply_effect", slow).await;
    // Its place is taken before the drawing begins.
    while f.asking.reserve().is_ok() {
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    handle.cancel(None).await.unwrap();
    while f.asking.reserve().is_err() {
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    assert_eq!(told.load(std::sync::atomic::Ordering::SeqCst), 0);
}

#[tokio::test]
async fn a_cancelled_call_withdraws_its_request() {
    let bench = Bench::new().await;
    let before = bench.state();
    let glow = json!({ "id": "user:Glow" });
    let handle = cancellable(&bench, "delete_effect", glow).await;
    asked(&bench.f).await;
    let id = shown_id(&bench.f);
    handle.cancel(None).await.unwrap();
    while bench.f.asking.shown().is_some() {
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    assert!(!bench.f.asking.answer("main", id, YES).unwrap());
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(bench.state(), before);
}

#[tokio::test(start_paused = true)]
async fn an_assistant_gone_withdraws_its_request() {
    let bench = Bench::new().await;
    let before = bench.state();
    let (calling, _) = bench
        .ask("stop_effect", json!({ "device": KEYBOARD }))
        .await;
    let Bench { f, client } = bench;
    client.cancel().await.unwrap();
    // rmcp gives the calls under way a few seconds to finish.
    let since = tokio::time::Instant::now();
    while f.asking.shown().is_some() {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(since.elapsed() < Duration::from_secs(30));
    assert_eq!(state(&f), before);
    assert_eq!(calling.await.unwrap(), None);
}

/// Until its end is noticed, what someone agrees to is made.
#[tokio::test(start_paused = true)]
async fn an_agreement_counts_until_the_assistant_is_noticed_gone() {
    let bench = Bench::new().await;
    let (_calling, _) = bench
        .ask("stop_effect", json!({ "device": KEYBOARD }))
        .await;
    let id = shown_id(&bench.f);
    let Bench { f, client } = bench;
    client.cancel().await.unwrap();
    assert!(f.asking.answer("main", id, YES).unwrap());
    let dark = Told::Dark(KEYBOARD, None, false);
    for _ in 0..100 {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(lights(&f).contains(&dark));
}

#[tokio::test]
async fn turning_mcp_off_withdraws_the_request() {
    for (tool, arguments) in six() {
        let bench = Bench::new().await;
        let before = bench.state();
        let (_calling, _) = bench.ask(tool, arguments).await;
        let id = shown_id(&bench.f);
        bench.f.activation.lock().unwrap().cancel();
        while bench.f.asking.shown().is_some() {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        assert!(!bench.f.asking.answer("main", id, YES).unwrap());
        assert_eq!(bench.state(), before, "{tool}");
    }
}

/// MCP turned off, then on again: what came before stays ended.
fn off_then_on(f: &Fixture) {
    std::mem::take(&mut *f.activation.lock().unwrap()).cancel();
}

/// The closure that acts is queued, and MCP goes off, and on again, before it
/// runs: nothing is done. For what asks, what does not, and what adds.
#[tokio::test]
async fn a_change_queued_when_mcp_goes_off_is_not_made() {
    let mut calls: Vec<_> = six().map(|(t, a)| (t, a, true, true)).into();
    calls.push(("stop_effect", json!({ "device": KEYBOARD }), true, false));
    calls.push(("apply_effect", apply(json!({})), true, false));
    let new = json!({ "name": "New", "source": GLOW });
    calls.push(("save_effect", new, false, false));
    let renamed = json!({ "effect": "user:Glow", "from": "Calm", "to": "Quiet" });
    calls.push(("rename_preset", renamed, false, false));
    let preset = json!({ "effect": "user:Glow", "name": "New" });
    calls.push(("save_preset", preset, false, false));
    for (tool, arguments, prepared, asked) in calls {
        let bench = Bench::new().await;
        let f = &bench.f;
        if prepared && !asked {
            without_asking(f);
        }
        let before = bench.state();
        if asked {
            let (_calling, _) = bench.ask(tool, arguments).await;
            f.let_through(0);
            let came = f.came();
            bench.answer(YES);
            f.arrived(came + 1).await;
        } else {
            f.let_through(usize::from(prepared));
            bench.start(tool, arguments);
            f.arrived(1 + usize::from(prepared)).await;
        }
        off_then_on(f);
        f.let_through(100);
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(bench.state(), before, "{tool}, asked: {asked}");
        assert_eq!(f.asking.shown(), None);
    }
}

/// Being prepared, too: nothing shows once MCP is back on.
#[tokio::test]
async fn a_change_being_prepared_when_mcp_goes_off_asks_nothing() {
    let six = six();
    let [apply, stop, ..] = six.clone();
    let calls = six.map(|(t, a)| (t, a, true)).into_iter();
    let unasked = [apply, stop].map(|(t, a)| (t, a, false));
    for (tool, arguments, asks) in calls.chain(unasked) {
        let bench = Bench::new().await;
        if !asks {
            without_asking(&bench.f);
        }
        let before = bench.state();
        bench.f.let_through(0);
        bench.start(tool, arguments);
        bench.f.arrived(1).await;
        off_then_on(&bench.f);
        bench.f.let_through(100);
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(bench.f.asking.shown(), None, "{tool}");
        assert_eq!(bench.state(), before, "{tool}, asks: {asks}");
    }
}

// ---------------------------------------------------------------- not asking

#[tokio::test]
async fn asking_turned_off_covers_applying_and_stopping_alone() {
    for (tool, arguments) in six() {
        let bench = Bench::new().await;
        without_asking(&bench.f);
        let f = &bench.f;
        match tool {
            "apply_effect" => {
                patch(f, json!({ "activeEffects": [] }));
                f.lights(KEYBOARD, None, None);
                let bindings = json!({ "word": "signal:door" });
                let arguments = with(arguments, json!({ "bindings": bindings }));
                succeeded(&bench.done(tool, arguments).await);
                assert_eq!(started(f)[0].0["speed"], 5);
                assert_eq!(kept(f).1, bindings);
                let applied = f.settings();
                let applied = applied.active_effect(0x1532, 0x0292);
                assert_eq!(applied, Some("user:Glow"));
                let kept = f.settings();
                let kept = kept.effect_params(0x1532, 0x0292, "user:Glow").unwrap();
                assert_eq!(json!(kept), json!({ "speed": 5 }));
            }
            "stop_effect" => {
                succeeded(&bench.done(tool, arguments).await);
                assert_eq!(f.settings().active_effect(0x1532, 0x0292), None);
                assert!(lights(f).contains(&Told::Dark(KEYBOARD, None, false)));
            }
            _ => {
                let before = bench.state();
                let (_calling, _) = bench.ask(tool, arguments).await;
                assert_eq!(bench.state(), before, "{tool}");
            }
        }
        // The window comes forward to ask, and for nothing else.
        let came = f.told.lock().unwrap().contains(&Told::Revealed);
        let lights_only = ["apply_effect", "stop_effect"].contains(&tool);
        assert_eq!(came, !lights_only, "{tool}");
    }
}

#[tokio::test]
async fn an_effect_that_fails_is_refused_asking_or_not() {
    for off in [false, true] {
        let bench = Bench::new().await;
        let source = "export default { render({ time }: any) { if (time > 3) null!.x } }";
        bench.f.library().add_effect("Later", source).unwrap();
        if off {
            without_asking(&bench.f);
        }
        let before = bench.state();
        let later = json!({ "device": KEYBOARD, "effect": "user:Later" });
        let refusal = refused(&bench.done("apply_effect", later).await);
        assert_eq!(refusal["code"], "mcpEffectFails");
        assert_eq!(bench.state(), before);
    }
}

#[tokio::test]
async fn asking_turned_on_again_before_the_change_asks() {
    let bench = Bench::new().await;
    without_asking(&bench.f);
    bench.f.let_through(1);
    let calling = bench.start("apply_effect", apply(json!({})));
    bench.f.arrived(2).await;
    bench.f.change(|s| s.mcp.lighting_without_asking = false);
    bench.f.let_through(100);
    asked(&bench.f).await;
    assert_eq!(started(&bench.f), []);
    bench.answer(YES);
    succeeded(&ended(calling).await);
    assert_eq!(started(&bench.f).len(), 1);
}

#[tokio::test]
async fn the_box_is_kept_once_the_change_it_came_with_is_made() {
    // Made: applying, then stopping.
    for (tool, arguments) in six() {
        let bench = Bench::new().await;
        let (calling, _) = bench.ask(tool, arguments.clone()).await;
        bench.answer(ALWAYS);
        succeeded(&ended(calling).await);
        let lights_only = ["apply_effect", "stop_effect"].contains(&tool);
        assert_eq!(asks_first(&bench.f), !lights_only, "{tool}");
        if lights_only {
            assert!(lights(&bench.f).contains(&Told::Changed("Asking".into())));
        }
    }
    // Agreed, and no longer what was shown.
    let bench = Bench::new().await;
    let (calling, _) = bench.ask("apply_effect", apply(json!({}))).await;
    write(&bench.f, "Glow", &glow());
    bench.answer(ALWAYS);
    assert_eq!(code(calling).await, "mcpChangedMeanwhile");
    assert!(asks_first(&bench.f));
    // Agreed, then withdrawn.
    let bench = Bench::new().await;
    let (_calling, _) = bench.ask("apply_effect", apply(json!({}))).await;
    bench.f.let_through(0);
    let came = bench.f.came();
    bench.answer(ALWAYS);
    bench.f.arrived(came + 1).await;
    bench.f.activation.lock().unwrap().cancel();
    bench.f.let_through(100);
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(asks_first(&bench.f));
    // Lit, and the settings cannot be written.
    let bench = Bench::new().await;
    let given = apply(json!({ "params": { "speed": 5 } }));
    let (calling, _) = bench.ask("apply_effect", given).await;
    unwritable(&bench.f);
    bench.answer(ALWAYS);
    assert_eq!(code(calling).await, "mcpPartlyDone");
    assert_eq!(started(&bench.f).len(), 1);
    assert!(asks_first(&bench.f));
    // Lit with what is applied already, so that the box alone is to be written,
    // and cannot be: the change is made, and Candeo goes on asking.
    let bench = Bench::new().await;
    let (calling, _) = bench.ask("apply_effect", apply(json!({}))).await;
    unwritable(&bench.f);
    bench.answer(ALWAYS);
    succeeded(&ended(calling).await);
    assert_eq!(started(&bench.f).len(), 1);
    assert!(asks_first(&bench.f));
    assert!(!lights(&bench.f).contains(&Told::Changed("Asking".into())));
}

// ---------------------------------------------------------------- nothing to do

#[tokio::test]
async fn stopping_asks_only_when_something_stops() {
    // Nothing applied, nothing running; then layers alone, which a stop leaves.
    for layers in [false, true] {
        let bench = Bench::new().await;
        patch(&bench.f, json!({ "activeEffects": [] }));
        bench.f.runs(KEYBOARD, |status| {
            status.effect_id = None;
            status.running = layers;
            if layers {
                status.layers = vec![LayerEngineStatus {
                    layer: "a".into(),
                    running: true,
                    effect_id: Some("user:Glow".into()),
                    error: None,
                    reads_private: false,
                }];
            }
        });
        let before = bench.state();
        // A write, of the same content even, would fail.
        unwritable(&bench.f);
        succeeded(
            &bench
                .done("stop_effect", json!({ "device": KEYBOARD }))
                .await,
        );
        assert_eq!(bench.state(), before);
    }
    // Remembered and not running; running and not remembered; its file gone; a
    // rule showing an effect of the device's own.
    for case in ["remembered", "running", "gone", "rule"] {
        let bench = Bench::new().await;
        let f = &bench.f;
        let stops = match case {
            "remembered" => {
                f.lights(KEYBOARD, None, None);
                "user:Glow"
            }
            "running" => {
                patch(f, json!({ "activeEffects": [] }));
                "user:Glow"
            }
            "gone" => {
                std::fs::remove_file(f.folder.path().join("effects/Glow.ts")).unwrap();
                "user:Glow"
            }
            _ => {
                patch(f, json!({ "activeEffects": [] }));
                rule(f, "hardware:wave");
                "hardware:wave"
            }
        };
        let (calling, request) = bench
            .ask("stop_effect", json!({ "device": KEYBOARD }))
            .await;
        assert_eq!(request["change"]["effect"], stops, "{case}");
        assert_eq!(request["drawing"], Value::Null);
        bench.answer(YES);
        succeeded(&ended(calling).await);
        assert_eq!(f.settings().active_effect(0x1532, 0x0292), None);
        let ran = Told::Line(
            KEYBOARD,
            None,
            Change::Stopped {
                effect: stops.into(),
            },
            Cause::Assistant {
                name: "test-assistant".into(),
            },
        );
        assert!(lights(f).contains(&ran), "{case}: {:?}", lights(f));
        let dark = Told::Dark(KEYBOARD, None, case == "rule");
        assert!(lights(f).contains(&dark), "{case}");
    }
    // A region's own effect, whatever its neighbour runs; no rule held the
    // device, so nothing comes back to the others.
    let bench = Bench::new().await;
    split(&bench.f);
    bench
        .f
        .lights(ZONES, Some("keyboard"), Some("user:Neighbour"));
    let lid = json!({ "device": ZONES, "region": "lid" });
    let (_calling, request) = bench.ask("stop_effect", lid).await;
    assert_eq!(request["change"]["effect"], "user:Glow");
    assert_eq!(request["change"]["forgets"], Value::Null);
    assert_eq!(request["change"]["othersReturn"], false);
}

#[tokio::test]
async fn replacing_with_the_same_content_asks_nothing() {
    let bench = Bench::new().await;
    // One that fails to render, too: it is what the file already holds.
    let trips = "export default { render() { null!.x } }";
    write(&bench.f, "Trips", trips);
    let before = bench.state();
    // A write, of the same content even, would fail.
    unwritable(&bench.f);
    for name in ["Glow.ts.tmp", "Trips.ts.tmp"] {
        std::fs::create_dir(bench.f.folder.path().join("effects").join(name)).unwrap();
    }
    let same = json!({ "name": "glow", "source": GLOW, "replace": true });
    let saved = succeeded(&bench.done("save_effect", same).await);
    assert_eq!(saved["id"], "user:Glow");
    let same = json!({ "name": "Trips", "source": trips, "replace": true });
    let saved = succeeded(&bench.done("save_effect", same).await);
    assert_eq!(saved["diagnostics"][0]["step"], "render");
    let same = json!({
        "effect": "user:Glow", "name": " calm ", "values": { "speed": 10.0 }, "replace": true,
    });
    let presets = succeeded(&bench.done("save_preset", same).await);
    assert_eq!(presets["presets"][0]["name"], "Calm");
    assert_eq!(bench.state(), before);
}

#[tokio::test]
async fn replacing_what_nothing_holds_adds_as_without_replace() {
    let bench = Bench::new().await;
    let f = &bench.f;
    let new = json!({ "name": "New", "source": GLOW, "replace": true });
    assert_eq!(
        succeeded(&bench.done("save_effect", new).await)["id"],
        "user:New"
    );
    let preset = json!({ "effect": "user:Glow", "name": "Loud", "replace": true });
    let presets = succeeded(&bench.done("save_preset", preset).await);
    assert_eq!(presets["presets"].as_array().unwrap().len(), 2);
    assert_eq!(f.file("New").as_deref(), Some(GLOW));
    assert!(f.settings().preset("user:Glow", "Loud").is_some());

    // A shipped effect's name is free for one of theirs, and its file stays.
    let file = ship(f, "Rain");
    let rain = json!({ "name": "Rain", "source": glow(), "replace": true });
    assert_eq!(
        succeeded(&bench.done("save_effect", rain).await)["id"],
        "user:Rain"
    );
    assert_eq!(std::fs::read_to_string(&file).unwrap(), GLOW);
    assert_eq!(f.file("Rain"), Some(glow()));

    // A name no file has and that something still lights with: refused, as when
    // adding.
    let device = json!({ "vid": 0x1532, "pid": 0x0292 });
    for used in [
        json!({ "activeEffects": [with(device.clone(), json!({ "effect": "user:Gone" }))] }),
        json!({ "splitDevices": [with(device.clone(), json!({
            "regions": [{ "region": "lid", "effect": "user:Gone" }],
        }))] }),
        json!({ "layers": [with(device.clone(), json!({
            "stack": [{ "id": "a", "effect": "user:Gone" }],
        }))] }),
        json!({ "rules": [{ "id": "r", "show": { "effect": "user:Gone" } }] }),
    ] {
        let bench = Bench::new().await;
        patch(&bench.f, used);
        let before = bench.state();
        let gone = json!({ "name": "Gone", "source": GLOW, "replace": true });
        let refusal = refused(&bench.done("save_effect", gone).await);
        assert_eq!(refusal["code"], "effectNameInUse");
        assert_eq!(bench.state(), before);
    }
}

#[tokio::test]
async fn another_case_names_what_exists() {
    let bench = Bench::new().await;
    let replaced = json!({ "name": "GLOW", "source": glow(), "replace": true });
    let (calling, _) = bench.ask("save_effect", replaced).await;
    bench.answer(YES);
    assert_eq!(succeeded(&ended(calling).await)["id"], "user:Glow");
    assert_eq!(bench.state().files, [("Glow.ts".to_owned(), glow())]);
    let preset = json!({
        "effect": "user:Glow", "name": "CALM", "values": { "speed": 1 }, "replace": true,
    });
    let (calling, _) = bench.ask("save_preset", preset).await;
    bench.answer(YES);
    let presets = succeeded(&ended(calling).await)["presets"].clone();
    assert_eq!(presets.as_array().unwrap().len(), 1);
    assert_eq!(presets[0]["name"], "Calm");
    assert_eq!(presets[0]["values"]["speed"], 1);
    assert_eq!(bench.f.settings().presets[0].name, "Calm");
}

// ---------------------------------------------------------------- progress

/// The messages an assistant receives, each with the second it came at.
async fn received(token: Option<&str>, f: &Arc<Fixture>, answered_at: u64) -> Vec<(u64, Value)> {
    let connections = Arc::default();
    let (read, mut write) = tokio::io::split(serve(f, &connections));
    let mut lines = tokio::io::BufReader::new(read).lines();
    let mut meta = json!({ "name": "stop_effect", "arguments": { "device": KEYBOARD } });
    if let Some(token) = token {
        meta["_meta"] = json!({ "progressToken": token });
    }
    for message in [
        json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
            "protocolVersion": "2025-11-25", "capabilities": {},
            "clientInfo": { "name": "raw", "version": "1" },
        } }),
        json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
        json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": meta }),
    ] {
        write
            .write_all(format!("{message}\n").as_bytes())
            .await
            .unwrap();
    }
    asked(f).await;
    let since = tokio::time::Instant::now();
    let answer = tokio::time::sleep(Duration::from_secs(answered_at));
    // A minute after the answer, whatever still comes.
    let over = tokio::time::sleep(Duration::from_secs(answered_at + 60));
    tokio::pin!(answer, over);
    let (mut messages, mut answered) = (Vec::new(), false);
    loop {
        tokio::select! {
            () = &mut answer, if !answered => {
                answered = true;
                assert!(f.asking.answer("main", shown_id(f), YES).unwrap());
            }
            line = lines.next_line() => {
                let message: Value = serde_json::from_str(&line.unwrap().unwrap()).unwrap();
                messages.push((since.elapsed().as_secs_f64().round() as u64, message));
            }
            () = &mut over => return messages,
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_call_that_waits_says_so_every_five_seconds() {
    let bench = Bench::new().await;
    let messages = received(Some("a token"), &bench.f, 12).await;
    let progress: Vec<(u64, &Value)> = messages
        .iter()
        .filter(|(_, m)| m["method"] == "notifications/progress")
        .map(|(at, m)| (*at, &m["params"]))
        .collect();
    assert_eq!(progress.len(), 2, "{messages:?}");
    assert_eq!((progress[0].0, progress[1].0), (5, 10));
    for (_, params) in &progress {
        assert_eq!(params["progressToken"], "a token");
    }
    // The result came last: nothing in the minute after it.
    let (at, last) = messages.last().unwrap();
    assert_eq!((*at, &last["id"]), (12, &json!(2)));

    let bench = Bench::new().await;
    let messages = received(None, &bench.f, 12).await;
    assert!(messages.iter().all(|(_, m)| m["method"].is_null()));
    let (at, last) = messages.last().unwrap();
    assert_eq!((*at, &last["id"]), (12, &json!(2)));
    assert_eq!(last["result"]["isError"], false, "{last}");
}

// ---------------------------------------------------------------- the settings applied

fn kept(f: &Fixture) -> (Value, Value) {
    let settings = f.settings();
    let values = settings.effect_params(0x1532, 0x0292, "user:Glow");
    (
        json!(values),
        json!(settings.effect_bindings(0x1532, 0x0292, "user:Glow")),
    )
}

/// The default is 60, what was kept there 30, the preset's 10, what is given 5.
#[tokio::test]
async fn what_starts_is_the_preset_what_is_given_or_what_was_kept() {
    let bound = json!([{
        "effect": "user:Glow", "name": "Calm",
        "values": { "speed": 10, "word": "calm" }, "bindings": { "speed": "sound:bass" },
    }]);
    let nothing = json!({});
    for (arguments, speed, bindings, remembered) in [
        (
            json!({ "preset": "calm" }),
            10,
            json!({ "speed": "sound:bass" }),
            json!({ "speed": 10 }),
        ),
        (
            json!({ "params": { "speed": 5 }, "bindings": { "word": "signal:door" } }),
            5,
            json!({ "word": "signal:door" }),
            json!({ "speed": 5 }),
        ),
        (
            json!({}),
            30,
            json!({ "word": "signal:old" }),
            json!({ "speed": 30 }),
        ),
        // Empty maps are given ones: the defaults, not what was kept.
        (json!({ "params": {} }), 60, nothing.clone(), Value::Null),
        (json!({ "bindings": {} }), 60, nothing.clone(), Value::Null),
    ] {
        let bench = Bench::new().await;
        patch(
            &bench.f,
            json!({ "presets": bound, "effectParams": [{
                "vid": 0x1532, "pid": 0x0292, "effect": "user:Glow",
                "values": { "speed": 30 }, "bindings": { "word": "signal:old" },
            }] }),
        );
        let (calling, request) = bench.ask("apply_effect", apply(arguments.clone())).await;
        let red = request["drawing"]["frames"][0]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_u64)
            .max();
        // The bass a check plays is no setting: the frame shows the level.
        if bindings["speed"].is_null() {
            assert_eq!(red, Some(speed), "{arguments}");
        }
        bench.answer(YES);
        succeeded(&ended(calling).await);
        let (values, bound) = started(&bench.f).remove(0);
        assert_eq!(values["speed"], speed, "{arguments}");
        assert_eq!(json!(bound), bindings, "{arguments}");
        let (values, bound) = kept(&bench.f);
        assert_eq!(bound, bindings, "{arguments}");
        if remembered.is_null() {
            assert!(values.is_null() || values == json!({}), "{values}");
        } else {
            assert_eq!(values, remembered, "{arguments}");
        }
        assert_eq!(
            bench.f.settings().active_effect(0x1532, 0x0292),
            Some("user:Glow")
        );
    }
}

/// What was kept before the effect changed gives way where it no longer fits.
#[tokio::test]
async fn what_no_longer_fits_gives_way_to_the_default() {
    let values = json!({ "speed": 300, "word": 7 });
    let bindings = json!({ "word": "sound:bass", "speed": "sound:beat", "old": "signal:x" });
    for arguments in [json!({}), json!({ "preset": "Calm" })] {
        let bench = Bench::new().await;
        patch(
            &bench.f,
            json!({
                "effectParams": [{
                    "vid": 0x1532, "pid": 0x0292, "effect": "user:Glow",
                    "values": values, "bindings": bindings,
                }],
                "presets": [{
                    "effect": "user:Glow", "name": "Calm",
                    "values": values, "bindings": bindings,
                }],
            }),
        );
        let (calling, _) = bench.ask("apply_effect", apply(arguments)).await;
        bench.answer(YES);
        succeeded(&ended(calling).await);
        // The number is out of the bounds, and still a number.
        let (values, bound) = started(&bench.f).remove(0);
        assert_eq!(values, json!({ "speed": 300, "word": "calm" }));
        assert_eq!(json!(bound), json!({ "speed": "sound:beat" }));
        let remembered = (json!({ "speed": 300 }), json!({ "speed": "sound:beat" }));
        assert_eq!(kept(&bench.f), remembered);
    }
    // Drawn as it will start: as bright as a light can be, not at the default.
    let bench = Bench::new().await;
    patch(
        &bench.f,
        json!({ "effectParams": [{
            "vid": 0x1532, "pid": 0x0292, "effect": "user:Glow", "values": { "speed": 300 },
        }] }),
    );
    let (_calling, request) = bench.ask("apply_effect", apply(json!({}))).await;
    assert_eq!(request["drawing"]["frames"][0][0], 255);
}

/// Applied on the defaults, an effect follows the ones its author changes.
#[tokio::test]
async fn a_default_changed_later_is_the_one_that_starts() {
    let bench = Bench::new().await;
    without_asking(&bench.f);
    succeeded(
        &bench
            .done("apply_effect", apply(json!({ "params": {} })))
            .await,
    );
    let later = GLOW.replace("default: 60", "default: 80");
    write(&bench.f, "Glow", &later);
    let store = bench.f.library();
    let key = crate::storage::EffectKey::user("Glow");
    let hash = super::domain::entry(&store, "user:Glow").unwrap().hash;
    store.compile_effect(&key, &hash.unwrap()).unwrap();
    succeeded(&bench.done("apply_effect", apply(json!({}))).await);
    let speeds: Vec<Value> = started(&bench.f)
        .iter()
        .map(|(values, _)| values["speed"].clone())
        .collect();
    assert_eq!(speeds, [60, 80]);
}

/// The device split into regions, *Glow* on the lid and on the keyboard, each
/// with settings of its own.
fn split(f: &Fixture) {
    f.open.lock().unwrap().push(zones());
    let kept = |region: &str, speed: u32| {
        json!({
            "region": region, "effect": "user:Glow", "values": { "speed": speed },
            "bindings": { "word": "signal:door" },
        })
    };
    patch(
        f,
        json!({ "splitDevices": [with(json!(ZONES), json!({
            "regions": [
                { "region": "lid", "effect": "user:Glow" },
                { "region": "keyboard", "effect": "user:Glow" },
            ],
            "effectParams": [kept("lid", 21), kept("keyboard", 22)],
        }))] }),
    );
    f.lights(ZONES, Some("lid"), Some("user:Glow"));
    f.lights(ZONES, Some("keyboard"), Some("user:Glow"));
}

#[tokio::test]
async fn a_region_is_lit_alone() {
    let bench = Bench::new().await;
    let f = &bench.f;
    split(f);
    let lid = json!({
        "device": ZONES, "region": "lid", "effect": "user:Glow", "params": { "speed": 9 },
    });
    let (calling, request) = bench.ask("apply_effect", lid).await;
    // The whole device is drawn, the region alone lit.
    let frame = request["drawing"]["frames"][0].as_array().unwrap();
    let lit: Vec<usize> = (0..frame.len() / 3)
        .filter(|&light| frame[light * 3] != 0)
        .collect();
    let region = zones().region("lid").unwrap();
    let expected: Vec<usize> = region.positions.iter().map(|&p| p.into()).collect();
    assert_eq!(lit, expected);
    let keys = request["drawing"]["layout"]["keys"].as_array().unwrap();
    assert_eq!(keys.len(), zones().keys.len());
    bench.answer(YES);
    succeeded(&ended(calling).await);
    let settings = f.settings();
    let kept =
        |region| json!(settings.region_effect_params(ZONES.vid, ZONES.pid, region, "user:Glow"));
    assert_eq!(kept("lid"), json!({ "speed": 9 }));
    assert_eq!(kept("keyboard"), json!({ "speed": 22 }));
    let bound = settings.region_effect_bindings(ZONES.vid, ZONES.pid, "keyboard", "user:Glow");
    assert_eq!(json!(bound), json!({ "word": "signal:door" }));

    let stop = json!({ "device": ZONES, "region": "lid" });
    let (calling, _) = bench.ask("stop_effect", stop).await;
    bench.answer(YES);
    succeeded(&ended(calling).await);
    let settings = f.settings();
    let on = |region| settings.region_effect(ZONES.vid, ZONES.pid, region);
    assert_eq!((on("lid"), on("keyboard")), (None, Some("user:Glow")));
    assert!(lights(f).contains(&Told::Dark(ZONES, Some("lid".into()), false)));
}

/// What a request says of what it replaces, ends and gives back.
#[tokio::test]
async fn a_request_says_what_its_change_ends() {
    let bench = Bench::new().await;
    let f = &bench.f;
    f.library().add_effect("Other", GLOW).unwrap();
    patch(
        f,
        json!({ "activeEffects": [{ "vid": 0x1532, "pid": 0x0292, "effect": "user:Other" }] }),
    );
    rule(f, "user:Glow");
    let (calling, request) = bench
        .ask("apply_effect", apply(json!({ "preset": "calm" })))
        .await;
    let change = &request["change"];
    assert_eq!(change["replaces"], "user:Other");
    assert_eq!(
        change["rule"],
        json!({ "name": "Noon", "effect": "user:Glow" })
    );
    assert_eq!(change["othersReturn"], false);
    assert_eq!(change["preset"], "Calm");
    // What departs from the defaults alone: the word is the effect's own.
    let settings = change["settings"].as_array().unwrap();
    assert_eq!(settings.len(), 1);
    assert_eq!(settings[0]["name"], "speed");
    assert_eq!(settings[0]["value"], 10);
    assert_eq!(settings[0]["follows"], Value::Null);
    bench.answer(Answer::Refused);
    code(calling).await;

    let (calling, request) = bench
        .ask("stop_effect", json!({ "device": KEYBOARD }))
        .await;
    assert_eq!(request["change"]["effect"], "user:Glow");
    assert_eq!(request["change"]["forgets"], "user:Other");
    bench.answer(Answer::Refused);
    code(calling).await;

    split(f);
    f.runs(ZONES, |status| {
        status.interruption = Some(InterruptionStatus {
            rule: "r1".into(),
            name: String::new(),
            effect: "user:Other".into(),
            until: None,
        });
    });
    let stop = json!({ "device": ZONES, "region": "lid" });
    let (_calling, request) = bench.ask("stop_effect", stop).await;
    assert_eq!(request["change"]["othersReturn"], true);
    assert_eq!(
        request["change"]["region"],
        json!(zones().region("lid").unwrap().name)
    );
}

// ---------------------------------------------------------------- deleting

/// Everything that uses *Glow*, and everything that goes with it.
fn used_everywhere(f: &Fixture) {
    split(f);
    let keyboard = json!({ "vid": 0x1532, "pid": 0x0292 });
    patch(
        f,
        json!({
            "layers": [with(keyboard, json!({ "stack": [
                { "id": "a", "effect": "user:Glow" }, { "id": "b", "effect": "user:Glow" },
            ] }))],
            "savedLayers": [{ "name": "Halo", "effect": "user:Glow" }],
            "rules": [
                { "id": "r1", "name": "Noon", "show": { "effect": "user:Glow" } },
                { "id": "r2", "name": "Dusk", "layer": { "effect": "user:Glow" } },
                // Another rule of the same name.
                { "id": "r3", "name": "Noon", "show": { "effect": "user:Glow" } },
            ],
            // Kept for a device it is not applied to.
            "effectParams": [{
                "vid": 1, "pid": 2, "effect": "user:Glow", "values": { "speed": 1 },
            }],
        }),
    );
    f.lights(ZONES, Some("base"), Some("user:Glow"));
}

#[tokio::test]
async fn a_deletion_says_where_the_effect_is_used_and_what_goes_with_it() {
    let bench = Bench::new().await;
    used_everywhere(&bench.f);
    let (calling, request) = bench
        .ask("delete_effect", json!({ "id": "user:Glow" }))
        .await;
    let change = &request["change"];
    let keyboard = super::domain::known(KEYBOARD).unwrap().name;
    let region = |id: &str| json!(zones().region(id).unwrap().name);
    let place = |kind: &str, device: &str, region: Value| json!({ "kind": kind, "device": device, "region": region });
    assert_eq!(
        change["uses"],
        json!([
            place("applied", keyboard, Value::Null),
            place("applied", zones().name, region("lid")),
            place("applied", zones().name, region("keyboard")),
            place("layer", keyboard, Value::Null),
            { "kind": "rule", "name": "Noon" },
            { "kind": "ruleLayer", "name": "Dusk" },
            { "kind": "rule", "name": "Noon" },
            place("runs", zones().name, region("base")),
        ])
    );
    assert_eq!(change["presets"], json!(["Calm"]));
    assert_eq!(change["savedLayers"], json!(["Halo"]));
    assert_eq!(change["keptSettings"], true);
    bench.answer(YES);
    succeeded(&ended(calling).await);
    // The rules keep the name, and nothing else does.
    let left = std::fs::read_to_string(settings_file(&bench.f)).unwrap();
    assert_eq!(left.matches("user:Glow").count(), 3, "{left}");

    // Used nowhere: nothing said.
    let bench = Bench::new().await;
    bench.f.library().add_effect("Alone", GLOW).unwrap();
    let (_calling, request) = bench
        .ask("delete_effect", json!({ "id": "user:Alone" }))
        .await;
    let change = &request["change"];
    assert_eq!(change["uses"], json!([]));
    assert_eq!(change["presets"], json!([]));
    assert_eq!(change["keptSettings"], false);

    // Used nowhere, and settings are kept for it.
    let bench = Bench::new().await;
    bench.f.library().add_effect("Alone", GLOW).unwrap();
    patch(
        &bench.f,
        json!({ "effectParams": [{
            "vid": 0x1532, "pid": 0x0292, "effect": "user:Alone", "values": { "speed": 1 },
        }] }),
    );
    let (_calling, request) = bench
        .ask("delete_effect", json!({ "id": "user:Alone" }))
        .await;
    assert_eq!(request["change"]["uses"], json!([]));
    assert_eq!(request["change"]["keptSettings"], true);
}

#[tokio::test]
async fn an_assistant_s_change_is_told_as_its_own() {
    let bench = Bench::new().await;
    patch(&bench.f, json!({ "activeEffects": [] }));
    let (calling, _) = bench
        .ask("delete_effect", json!({ "id": "user:Glow" }))
        .await;
    bench.answer(YES);
    succeeded(&ended(calling).await);
    let line = Told::Line(
        KEYBOARD,
        None,
        Change::Deleted {
            effect: "user:Glow".into(),
        },
        Cause::Assistant {
            name: "test-assistant".into(),
        },
    );
    assert!(lights(&bench.f).contains(&line));

    let bench = Bench::new().await;
    let (calling, _) = bench.ask("apply_effect", apply(json!({}))).await;
    bench.answer(YES);
    succeeded(&ended(calling).await);
    let line = Told::Line(
        KEYBOARD,
        None,
        Change::Effect {
            effect: "user:Glow".into(),
        },
        Cause::Assistant {
            name: "test-assistant".into(),
        },
    );
    assert!(lights(&bench.f).contains(&line));
}

// ---------------------------------------------------------------- changed meanwhile

type Meanwhile = fn(&Fixture);

/// A copy of a device's definition: another one, with the same regions.
fn redefined(layout: &'static Layout) -> &'static Layout {
    Box::leak(Box::new(Layout { ..*layout }))
}

#[tokio::test]
async fn what_is_destroyed_is_what_was_shown() {
    let six = six();
    let call = |tool: &str| six.iter().find(|(t, _)| *t == tool).unwrap().1.clone();
    let cases: &[(&'static str, &str, Meanwhile)] = &[
        ("save_effect", "file", |f| write(f, "Glow", "// theirs")),
        ("delete_effect", "file", |f| write(f, "Glow", "// theirs")),
        ("delete_effect", "file gone", |f| {
            std::fs::remove_file(f.folder.path().join("effects/Glow.ts")).unwrap();
        }),
        ("delete_effect", "use added", |f| {
            patch(
                f,
                json!({ "rules": [{ "id": "r", "show": { "effect": "user:Glow" } }] }),
            );
        }),
        ("delete_effect", "preset added", |f| {
            f.change(|s| {
                s.save_preset("user:Glow", "Loud", Default::default(), Default::default())
                    .unwrap();
            });
        }),
        ("delete_effect", "preset changed", |f| {
            f.change(|s| {
                let values = json!({ "speed": 99 }).as_object().cloned().unwrap();
                s.update_preset("user:Glow", "Calm", values, Default::default())
                    .unwrap();
            });
        }),
        ("delete_effect", "kept setting changed", |f| {
            f.change(|s| {
                let values = json!({ "speed": 31 }).as_object().cloned().unwrap();
                s.set_effect_params(0x1532, 0x0292, "user:Glow", values);
            });
        }),
        ("save_preset", "changed", |f| {
            f.change(|s| {
                s.update_preset("user:Glow", "Calm", Default::default(), Default::default())
                    .unwrap();
            });
        }),
        ("save_preset", "renamed", |f| {
            f.change(|s| {
                s.rename_preset("user:Glow", "Calm", "Quiet").unwrap();
            });
        }),
        ("save_preset", "deleted", |f| {
            f.change(|s| {
                s.delete_preset("user:Glow", "Calm");
            });
        }),
        ("save_preset", "effect's file", |f| {
            write(f, "Glow", "// theirs")
        }),
        ("delete_preset", "changed", |f| {
            f.change(|s| {
                s.update_preset("user:Glow", "Calm", Default::default(), Default::default())
                    .unwrap();
            });
        }),
        ("delete_preset", "renamed", |f| {
            f.change(|s| {
                s.rename_preset("user:Glow", "Calm", "Quiet").unwrap();
            });
        }),
        ("delete_preset", "deleted", |f| {
            f.change(|s| {
                s.delete_preset("user:Glow", "Calm");
            });
        }),
        ("apply_effect", "file", |f| write(f, "Glow", "// theirs")),
        ("apply_effect", "closed", |f| f.open.lock().unwrap().clear()),
        ("apply_effect", "other definition", |f| {
            let mut open = f.open.lock().unwrap();
            open[0] = redefined(open[0]);
        }),
        ("stop_effect", "closed", |f| f.open.lock().unwrap().clear()),
    ];
    for (tool, what, meanwhile) in cases {
        let bench = Bench::new().await;
        let (calling, _) = bench.ask(tool, call(tool)).await;
        meanwhile(&bench.f);
        let before = bench.state();
        bench.answer(YES);
        assert_eq!(code(calling).await, "mcpChangedMeanwhile", "{tool}: {what}");
        assert_eq!(bench.state(), before, "{tool}: {what}");
    }

    // A layer in use, then a region's own settings: used where it was, with
    // other values.
    let layer: Meanwhile = |f| {
        let stack = json!([{ "id": "a", "effect": "user:Glow", "values": { "speed": 3 } }]);
        patch(
            f,
            json!({ "layers": [{ "vid": 0x1532, "pid": 0x0292, "stack": stack }] }),
        );
    };
    let region: Meanwhile = |f| {
        f.change(|s| {
            let values = json!({ "speed": 3 }).as_object().cloned().unwrap();
            s.set_region_effect_params(ZONES.vid, ZONES.pid, "lid", "user:Glow", values);
        });
    };
    for meanwhile in [layer, region] {
        let bench = Bench::new().await;
        used_everywhere(&bench.f);
        let (calling, _) = bench.ask("delete_effect", call("delete_effect")).await;
        let shown = bench.state();
        meanwhile(&bench.f);
        let before = bench.state();
        assert_ne!(before, shown);
        bench.answer(YES);
        assert_eq!(code(calling).await, "mcpChangedMeanwhile");
        assert_eq!(bench.state(), before);
    }
}

/// Split, made whole, or drawn otherwise under the same region's name.
#[tokio::test]
async fn a_region_that_is_no_longer_the_one_shown_refuses() {
    let whole: Meanwhile = |f| patch(f, json!({ "splitDevices": [] }));
    let redefine: Meanwhile = |f| {
        let mut open = f.open.lock().unwrap();
        let last = open.len() - 1;
        open[last] = redefined(open[last]);
    };
    let lid = json!({ "device": ZONES, "region": "lid" });
    for tool in ["apply_effect", "stop_effect"] {
        for meanwhile in [whole, redefine] {
            let bench = Bench::new().await;
            split(&bench.f);
            let mut arguments = lid.clone();
            if tool == "apply_effect" {
                arguments["effect"] = "user:Glow".into();
            }
            let (calling, _) = bench.ask(tool, arguments).await;
            meanwhile(&bench.f);
            let before = bench.state();
            bench.answer(YES);
            assert_eq!(code(calling).await, "mcpChangedMeanwhile", "{tool}");
            assert_eq!(bench.state(), before, "{tool}");
        }
        // Whole when shown, split since.
        let bench = Bench::new().await;
        bench.f.open.lock().unwrap().push(zones());
        bench.f.lights(ZONES, None, Some("user:Glow"));
        let mut arguments = json!({ "device": ZONES });
        if tool == "apply_effect" {
            arguments["effect"] = "user:Glow".into();
        }
        let (calling, _) = bench.ask(tool, arguments).await;
        patch(
            &bench.f,
            json!({ "splitDevices": [{ "vid": ZONES.vid, "pid": ZONES.pid }] }),
        );
        let before = bench.state();
        bench.answer(YES);
        assert_eq!(code(calling).await, "mcpChangedMeanwhile", "{tool}");
        assert_eq!(bench.state(), before, "{tool}");
    }
}

/// An agreement to light holds whatever runs there by then, and lights with what
/// it showed.
#[tokio::test]
async fn an_agreement_to_light_holds_when_the_lighting_changed() {
    let other: Meanwhile = |f| {
        f.library().add_effect("Other", GLOW).unwrap();
        f.lights(KEYBOARD, None, Some("user:Other"));
        f.change(|s| {
            s.set_active_effect(0x1532, 0x0292, Some("user:Other"));
        });
    };
    let begins: Meanwhile = |f| rule(f, "shipped:Clock");
    let settings: Meanwhile = |f| {
        let (values, bindings) = (json!({ "speed": 1 }), json!({ "word": "signal:door" }));
        patch(
            f,
            json!({
                "effectParams": [{
                    "vid": 0x1532, "pid": 0x0292, "effect": "user:Glow",
                    "values": values, "bindings": bindings,
                }],
                "presets": [{
                    "effect": "user:Glow", "name": "Calm",
                    "values": values, "bindings": bindings,
                }],
            }),
        );
    };
    for (meanwhile, ruled) in [(other, false), (begins, true), (settings, false)] {
        for arguments in [json!({}), json!({ "preset": "Calm" })] {
            let bench = Bench::new().await;
            let speed = if arguments["preset"].is_null() {
                30
            } else {
                10
            };
            let (calling, _) = bench.ask("apply_effect", apply(arguments)).await;
            meanwhile(&bench.f);
            bench.answer(YES);
            succeeded(&ended(calling).await);
            let (values, bindings) = started(&bench.f).remove(0);
            assert_eq!(values["speed"], speed);
            assert_eq!(json!(bindings), json!({}));
            assert!(lights(&bench.f).contains(&Told::RulesEnded(KEYBOARD)));
            assert_eq!(kept(&bench.f), (json!({ "speed": speed }), json!({})));
        }
        let bench = Bench::new().await;
        let (calling, _) = bench
            .ask("stop_effect", json!({ "device": KEYBOARD }))
            .await;
        meanwhile(&bench.f);
        bench.answer(YES);
        succeeded(&ended(calling).await);
        assert_eq!(bench.f.settings().active_effect(0x1532, 0x0292), None);
        assert!(lights(&bench.f).contains(&Told::Dark(KEYBOARD, None, ruled)));
        assert!(bench.f.engine()[0].status.interruption.is_none());
    }
}

// ---------------------------------------------------------------- replacing an effect

#[tokio::test]
async fn a_replacement_starts_nothing_and_can_be_applied_at_once() {
    // Running, then applied and waiting for its file.
    for running in [true, false] {
        let bench = Bench::new().await;
        if !running {
            bench.f.lights(KEYBOARD, None, None);
        }
        let new = json!({ "name": "Glow", "source": glow(), "replace": true });
        let (calling, request) = bench.ask("save_effect", new).await;
        assert_eq!(request["change"]["source"], glow());
        assert_eq!(request["change"]["uses"][0]["kind"], "applied");
        bench.answer(YES);
        succeeded(&ended(calling).await);
        assert_eq!(lights(&bench.f), [Told::Changed("Effects".into())]);
        without_asking(&bench.f);
        succeeded(&bench.done("apply_effect", apply(json!({}))).await);
        let ran = lights(&bench.f).into_iter().find_map(|told| match told {
            Told::Started { js, .. } => Some(js),
            _ => None,
        });
        assert!(ran.unwrap().contains("g: 9"));
    }
}

#[tokio::test]
async fn a_correction_known_to_fail_replaces_nothing() {
    let bench = Bench::new().await;
    let before = bench.state();
    for (source, step) in [
        ("export default { render() { null!.x } }", "render"),
        ("throw new Error('no')", "load"),
        // At an instant the check looks at and the drawing does not.
        (
            "export default { render({ time }: any) { if (time === 1.25) null!.x } }",
            "render",
        ),
    ] {
        let fails = json!({ "name": "Glow", "source": source, "replace": true });
        let refusal = refused(&bench.done("save_effect", fails).await);
        assert_eq!(refusal["code"], "effectInvalid");
        assert_eq!(refusal["diagnostics"][0]["step"], step);
        assert_eq!(bench.state(), before);
    }
}

/// A preset is replaced without a drawing when its effect does not render.
#[tokio::test]
async fn a_preset_of_an_effect_that_does_not_render_is_replaced_without_a_drawing() {
    let bench = Bench::new().await;
    let trips = GLOW.replace("frame.fill(", "null!.x; frame.fill(");
    bench.f.library().add_effect("Trips", &trips).unwrap();
    bench.f.change(|s| {
        // One setting the effect no longer declares.
        let values = json!({ "speed": 60, "old": 4 });
        let values = values.as_object().cloned().unwrap();
        s.save_preset("user:Trips", "A", values, Default::default())
            .unwrap();
    });
    let new = json!({
        "effect": "user:Trips", "name": "A", "values": { "speed": 2 },
        "bindings": { "word": "signal:door" }, "replace": true,
    });
    let (calling, request) = bench.ask("save_preset", new).await;
    assert_eq!(request["drawing"], Value::Null);
    let changes = request["change"]["changes"].as_array().unwrap();
    assert_eq!(changes.len(), 3);
    assert_eq!(changes[2]["before"]["name"], "old");
    assert_eq!(changes[2]["before"]["value"], 4);
    assert_eq!(changes[2]["after"]["value"], Value::Null);
    assert_eq!(changes[0]["before"]["value"], 60);
    assert_eq!(changes[0]["after"]["value"], 2);
    assert_eq!(changes[1]["before"]["follows"], Value::Null);
    assert_eq!(changes[1]["after"]["follows"], "signal:door");
    bench.answer(YES);
    succeeded(&ended(calling).await);
    assert_eq!(bench.f.settings().presets[1].values["speed"], 2);
}

// ---------------------------------------------------------------- failures

#[tokio::test]
async fn a_change_that_stops_halfway_says_so() {
    let bench = Bench::new().await;
    let (calling, _) = bench
        .ask("delete_effect", json!({ "id": "user:Glow" }))
        .await;
    unwritable(&bench.f);
    bench.answer(YES);
    assert_eq!(code(calling).await, "mcpPartlyDone");
    assert_eq!(bench.f.file("Glow"), None);

    let bench = Bench::new().await;
    let (calling, _) = bench
        .ask("stop_effect", json!({ "device": KEYBOARD }))
        .await;
    unwritable(&bench.f);
    bench.answer(ALWAYS);
    assert_eq!(code(calling).await, "mcpPartlyDone");
    assert!(lights(&bench.f).contains(&Told::Dark(KEYBOARD, None, false)));

    // On one region of a device a rule held.
    for tool in ["stop_effect", "apply_effect"] {
        let bench = Bench::new().await;
        let f = &bench.f;
        split(f);
        rule_on(f, ZONES, "shipped:Clock");
        let mut lid = json!({ "device": ZONES, "region": "lid" });
        if tool == "apply_effect" {
            lid["effect"] = "user:Glow".into();
            lid["params"] = json!({ "speed": 9 });
        }
        let (calling, _) = bench.ask(tool, lid).await;
        unwritable(f);
        bench.answer(YES);
        assert_eq!(code(calling).await, "mcpPartlyDone", "{tool}");
        let acted = lights(f).iter().any(|told| match told {
            Told::Dark(ZONES, region, true) => region.as_deref() == Some("lid"),
            Told::Started { device, region, .. } => {
                tool == "apply_effect" && *device == ZONES && region.as_deref() == Some("lid")
            }
            _ => false,
        });
        assert!(acted, "{tool}: {:?}", lights(f));
    }
}

#[tokio::test]
async fn what_cannot_be_read_stops_nothing() {
    for (tool, arguments) in six() {
        let bench = Bench::new().await;
        rule(&bench.f, "shipped:Clock");
        let (calling, _) = bench.ask(tool, arguments).await;
        unreadable(&bench.f);
        let before = bench.state();
        bench.answer(YES);
        let answer = ended(calling).await;
        assert_eq!(answer.is_error, Some(true), "{tool}");
        assert_eq!(bench.state(), before, "{tool}");
        assert!(bench.f.engine()[0].status.interruption.is_some(), "{tool}");
    }
    // The effect's file, a folder in its place.
    for (tool, arguments) in six() {
        if !["save_effect", "delete_effect"].contains(&tool) {
            continue;
        }
        let bench = Bench::new().await;
        let (calling, _) = bench.ask(tool, arguments).await;
        let file = bench.f.folder.path().join("effects/Glow.ts");
        std::fs::remove_file(&file).unwrap();
        std::fs::create_dir(&file).unwrap();
        let before = bench.state();
        bench.answer(YES);
        // Refused before the writing, which would fail on a folder too.
        assert_eq!(code(calling).await, "mcpChangedMeanwhile", "{tool}");
        assert_eq!(bench.state(), before, "{tool}");
    }
}

/// An effect's own text may hold what it read: none is told, whatever failed.
#[tokio::test]
async fn an_effect_that_does_not_start_says_nothing_of_its_text() {
    let private = GLOW.replace("kinds: 'all',", "kinds: 'all', inputs: ['keys'],");
    for source in [GLOW, &private] {
        for (fails, says) in [
            (Fails::Before, "mcpEffectNotStarted"),
            (Fails::After, "mcpPartlyDone"),
        ] {
            let bench = Bench::new().await;
            bench.f.library().add_effect("Next", source).unwrap();
            let next = json!({ "device": KEYBOARD, "effect": "user:Next" });
            let (calling, _) = bench.ask("apply_effect", next).await;
            *bench.f.fails.lock().unwrap() = Some(fails);
            bench.answer(ALWAYS);
            let result = ended(calling).await;
            assert_eq!(refused(&result)["code"], says);
            assert!(!format!("{result:?}").contains("marked text"));
            assert!(asks_first(&bench.f));
            assert_eq!(
                bench.f.settings().active_effect(0x1532, 0x0292),
                Some("user:Glow")
            );
        }
    }

    // A rule's effect stops before the other loads, whatever the engine still
    // says of the rule.
    let bench = Bench::new().await;
    rule(&bench.f, "shipped:Clock");
    let (calling, _) = bench.ask("apply_effect", apply(json!({}))).await;
    *bench.f.fails.lock().unwrap() = Some(Fails::Before);
    bench.answer(YES);
    assert_eq!(code(calling).await, "mcpPartlyDone");
}

// ---------------------------------------------------------------- hostile arguments

#[tokio::test]
async fn a_hostile_argument_is_refused_before_anyone_is_asked() {
    let bench = Bench::new().await;
    let f = &bench.f;
    split(f);
    write(f, "Broken", "export default {{{");
    let typed = "export default { kinds: ['keys'], render() {} }";
    f.library().add_effect("Typed", typed).unwrap();
    let on = |more: Value| apply(more);
    let zones = json!({ "device": ZONES, "region": "lid", "effect": "user:Typed" });
    let absent = json!({ "vid": 0x187c, "pid": 0x0551 });
    f.change(|s| {
        s.save_preset("user:Gone", "Old", Default::default(), Default::default())
            .unwrap();
    });
    let cases = [
        (
            "delete_effect",
            json!({ "id": "../../secret" }),
            "effectNotFound",
        ),
        (
            "apply_effect",
            on(json!({ "device": { "vid": 1, "pid": 1 } })),
            "noLayout",
        ),
        (
            "apply_effect",
            on(json!({ "device": absent })),
            "deviceNotOpen",
        ),
        ("stop_effect", json!({ "device": absent }), "deviceNotOpen"),
        (
            "apply_effect",
            on(json!({ "region": "lid" })),
            "mcpInvalidArguments",
        ),
        (
            "apply_effect",
            with(zones.clone(), json!({ "region": "../lid" })),
            "mcpInvalidArguments",
        ),
        (
            "stop_effect",
            json!({ "device": ZONES }),
            "mcpInvalidArguments",
        ),
        (
            "apply_effect",
            on(json!({ "effect": "user:Nothing" })),
            "effectNotFound",
        ),
        (
            "apply_effect",
            on(json!({ "effect": "hardware:wave" })),
            "effectNotFound",
        ),
        (
            "apply_effect",
            on(json!({ "effect": "user:Broken" })),
            "mcpEffectNotReady",
        ),
        ("apply_effect", zones, "mcpEffectFails"),
        (
            "apply_effect",
            on(json!({ "params": { "speed": 101 } })),
            "mcpInvalidArguments",
        ),
        (
            "apply_effect",
            on(json!({ "params": { "hue": 1 } })),
            "mcpInvalidArguments",
        ),
        (
            "apply_effect",
            on(json!({ "bindings": { "speed": "door" } })),
            "bindingInvalid",
        ),
        (
            "apply_effect",
            on(json!({ "bindings": { "word": "sound:bass" } })),
            "mcpInvalidArguments",
        ),
        (
            "apply_effect",
            on(json!({ "preset": "Calm", "params": {} })),
            "mcpInvalidArguments",
        ),
        (
            "apply_effect",
            on(json!({ "preset": "Calm", "bindings": {} })),
            "mcpInvalidArguments",
        ),
        (
            "apply_effect",
            on(json!({ "preset": "Nothing" })),
            "presetNotFound",
        ),
        (
            "delete_preset",
            json!({ "effect": "user:Glow", "name": "Nothing" }),
            "presetNotFound",
        ),
        (
            "save_preset",
            json!({ "effect": "user:Gone", "name": "Old", "replace": true }),
            "effectNotFound",
        ),
    ];
    let before = bench.state();
    for (i, (tool, arguments, says)) in cases.into_iter().enumerate() {
        // Twenty calls a second for one connection.
        let (client, _) = connect_to(Arc::clone(f), ProtocolVersion::V_2025_11_25).await;
        // One taken would wait for the window's answer.
        let calling = client.call_tool(call(tool, arguments.clone()));
        let result = tokio::time::timeout(Duration::from_secs(20), calling).await;
        let result = result.unwrap_or_else(|_| panic!("{i}: asks for {arguments}"));
        assert_eq!(refused(&result.unwrap())["code"], says, "{i}: {arguments}");
        assert_eq!(f.asking.shown(), None);
    }
    assert_eq!(bench.state(), before);
}

#[tokio::test]
async fn a_shipped_effect_is_not_deleted() {
    let bench = Bench::new().await;
    ship(&bench.f, "Rain");
    let refusal = refused(
        &bench
            .done("delete_effect", json!({ "id": "shipped:Rain" }))
            .await,
    );
    assert_eq!(refusal["code"], "builtinNotDeleted");
}

/// A preset that outlived its effect can still go.
#[tokio::test]
async fn a_preset_whose_effect_is_gone_is_deleted() {
    let bench = Bench::new().await;
    std::fs::remove_file(bench.f.folder.path().join("effects/Glow.ts")).unwrap();
    let calm = json!({ "effect": "user:Glow", "name": "calm" });
    let (calling, _) = bench.ask("delete_preset", calm).await;
    bench.answer(YES);
    assert_eq!(succeeded(&ended(calling).await), json!({ "presets": [] }));
}

// ---------------------------------------------------------------- the log

#[tokio::test]
async fn the_log_says_how_each_change_was_allowed_and_quotes_nothing() {
    let capture = crate::journal::tests::captured();
    let bench = Bench::new().await;
    let f = &bench.f;
    let version = ProtocolVersion::V_2025_11_25;
    let (client, _) = connect_as("audited", Arc::clone(f), version).await;
    let bench = Bench {
        f: Arc::clone(f),
        client,
    };
    let given = || apply(json!({ "params": { "speed": 43, "word": "a secret word" } }));
    let (calling, _) = bench.ask("apply_effect", given()).await;
    bench.answer(Answer::Refused);
    code(calling).await;
    let (calling, _) = bench.ask("apply_effect", given()).await;
    bench.answer(YES);
    succeeded(&ended(calling).await);
    let (calling, _) = bench.ask("apply_effect", given()).await;
    write(f, "Glow", &glow());
    bench.answer(YES);
    code(calling).await;
    write(f, "Glow", GLOW);
    // A rule begins while the dialog names Glow: its effect is what stops.
    let keyboard = || json!({ "device": KEYBOARD });
    let (calling, _) = bench.ask("stop_effect", keyboard()).await;
    rule(f, "shipped:Clock");
    bench.answer(YES);
    succeeded(&ended(calling).await);
    without_asking(f);
    succeeded(&bench.done("apply_effect", given()).await);
    f.lights(KEYBOARD, None, None);
    patch(f, json!({ "activeEffects": [] }));
    succeeded(
        &bench
            .done("stop_effect", json!({ "device": KEYBOARD }))
            .await,
    );
    // Paths given for a device, a region, an effect, a preset's title and a preset's effect.
    let path = "C:/Users/someone/secret";
    split(f);
    for (tool, arguments) in [
        ("stop_effect", json!({ "device": path })),
        ("stop_effect", json!({ "device": ZONES, "region": path })),
        (
            "apply_effect",
            json!({ "device": ZONES, "region": "lid", "effect": path }),
        ),
        ("apply_effect", apply(json!({ "effect": path }))),
        ("delete_effect", json!({ "id": format!("user:{path}") })),
        (
            "delete_preset",
            json!({ "effect": "user:Glow", "name": path }),
        ),
        (
            "rename_preset",
            json!({ "effect": path, "from": "Calm", "to": "Quiet" }),
        ),
    ] {
        refused(&bench.done(tool, arguments).await);
    }
    // Recognised, and refused for what it is: an effect not compiled, a device
    // that is not open.
    write(f, "Glow", "// theirs");
    refused(&bench.done("apply_effect", given()).await);
    f.open.lock().unwrap().clear();
    refused(&bench.done("stop_effect", keyboard()).await);

    let log = capture.text();
    let lines: Vec<&str> = log
        .lines()
        .filter(|l| l.contains("assistant wrote") && l.contains("\"audited\""))
        .collect();
    let says = [
        ("no", "mcpDeclined", true, true),
        ("window", "done", true, true),
        ("window", "mcpChangedMeanwhile", true, true),
        ("window", "done", false, true),
        ("not asked", "done", true, true),
        ("not needed", "done", false, true),
        ("not needed", "mcpInvalidArguments", false, false),
        ("not needed", "mcpInvalidArguments", false, false),
        ("not needed", "effectNotFound", false, false),
        ("not needed", "effectNotFound", false, true),
        ("not needed", "nameForbiddenCharacter", false, false),
        ("not needed", "presetNotFound", false, false),
        ("not needed", "presetNotFound", false, false),
        ("not needed", "mcpEffectNotReady", true, true),
        ("not needed", "deviceNotOpen", false, true),
    ];
    assert_eq!(lines.len(), says.len(), "{lines:#?}");
    for (line, (confirmed, outcome, effect, keyboard)) in lines.iter().zip(says) {
        assert!(
            line.contains(&format!("confirmed=\"{confirmed}\"")),
            "{line}"
        );
        assert!(line.contains(&format!("outcome=\"{outcome}\"")), "{line}");
        assert_eq!(line.contains("effect=\"user:Glow\""), effect, "{line}");
        assert_eq!(line.contains("0x1532:0x0292"), keyboard, "{line}");
    }
    // A region is said once it is recognised, on its device.
    assert!(!lines[7].contains("region="), "{}", lines[7]);
    assert!(
        lines[8].contains("0x187c:0x0550 region=\"lid\""),
        "{}",
        lines[8]
    );
    for secret in ["a secret word", "marked text", "someone"] {
        assert!(!log.contains(secret), "{secret} logged");
    }
}
