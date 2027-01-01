# Inputs and automations

Lighting that reacts to more than key presses — the time, the music playing,
signals sent by other software — and rules that interrupt the configured effect
for a while. Status: implemented. Every step of §4 has shipped (#102, #105,
#106, #107, #108, #179), sound in #236 and #237, released in 0.13.0; the
computer's activity (§2.4, #242) followed in 0.20.0. Network rates (#241) and
the idle trigger on Linux (#183) wait. Each part landed in its own pull request,
in the order at the end.

## Why this needs a design

Two different things are asked, and they must not be confused:

- **Inputs** feed an effect while it runs: a spectrum drawn from the music, the
  hour drawn on the number row. The effect stays the one applied; it only sees
  more than `time`.
- **Automations** change *which* effect runs: at every full hour, show the clock
  for ten seconds; when the doorbell rings, flash the keyboard. They interrupt
  the configured effect and give it back.

Both would otherwise grow one feature at a time, each with its own capture, its
own settings and its own idea of what the device is doing. This document fixes
the shared shapes first.

## 1. Inputs: the shape key presses already set

`docs/design/key-input.md` settled the pattern, and every input reuses it:

| Rule | For every input |
|---|---|
| Declared | an effect lists what it reads: `inputs: ['keys', 'clock', 'audio']` |
| Captured only when needed | a source runs while at least one loop — a device's or the preview — runs an effect declaring it; the last guard dropped stops it |
| Compact, per frame | the effect receives a small snapshot with each frame, next to `time`, never a stream it has to buffer |
| Same in the preview | the preview loop receives the same snapshot, so the simulator shows what the keyboard shows |
| Nothing kept, nothing written | only what the next frame needs stays in memory; values never reach the log or the diagnostic, only when a source starts and stops |
| Visible | the gallery marks an effect by what it reads ("reacts to key presses", "reacts to sound"…) |
| Testable without hardware | each source sits behind a channel, so engine tests inject values |

An effect that does not declare an input receives an empty or neutral value, and
nothing is captured on its behalf. The swatch is sampled with neutral inputs, so
a reactive effect draws something at rest.

The effect API version stays 1 until the first release (`key-input.md` §1).

## 2. Sources

### 2.1 Clock

**Shipped** (#105): the input and the *Clock* effect are in the application; the
rules that show it on the hour are §3.

```ts
render({ clock }) // { year, month, day, weekday, hours, minutes, seconds, ms }
```

The local wall-clock time, read once per frame. `time` stays the seconds since
the effect started; `clock` is what a clock face needs. Nothing to capture and
nothing private, so no guard: every effect declaring `clock` gets it.

**How it is handed over.** The host reads the instant — milliseconds since the
epoch, `std::time::SystemTime` and no date crate — and passes it with the frame;
the split into fields happens in the bootstrap, where `Date` already knows the
machine's time zone. So a test renders any instant it likes, the device loop and
the preview see the same one, and an effect declaring nothing is given zeros —
which is also how a swatch is sampled.

**Showing the hour** takes two pieces:

- **The effect** draws the time. It is an ordinary effect with
  `inputs: ['clock']`: applied by hand, it shows the time all along. The shipped
  *Clock* reads the keyboard as a small display — each key a pixel, digits in a
  3×5 font on the five top rows, function keys included, the space bar's row
  left dark — and scrolls the hour across it, in physical key units so a digit
  keeps its width over the staggered rows.
- **When and for how long** is an **automation** (§3): `0 * * * *` *for 10
  seconds* shows the clock on the hour and gives the keyboard back; `* * * * * *`
  *for 1 second* never gives it back, which is the continuous display again, on
  top of whatever is applied.

Later, if asked: sunrise and sunset, which need a location.

### 2.2 Sound playing

```ts
render({ audio }) // { level, peak, bands: number[16], beat }
```

- **Source**: what the computer plays, not the microphone.
  - On Windows, WASAPI loopback on the default output device, through `cpal`
    (or the `wasapi` crate if loopback turns out incomplete there).
  - On Linux, the monitor source of the default sink, through PipeWire or
    PulseAudio.
- **Analysis in Rust, once per frame**, whatever the number of effects reading it:
  - an FFT (`rustfft`) over the latest window of about 40 ms;
  - `level` and `peak` in 0..1;
  - 16 logarithmically spaced `bands`, normalized in 0..1 with a short decay so
    bars do not flicker;
  - `beat`, true on the frame an onset is detected (spectral flux over a moving
    threshold).
- **Privacy**: samples never leave the analysis; only these numbers reach the
  effect. Nothing is recorded, and the log says only when capture starts and
  stops.
- **Silence** is `level: 0` and flat bands, the same as no capture: an effect
  cannot tell "nothing plays" from "capture unavailable", and does not need to.
  The gallery says when capture failed.
- **Shipped effects**: a spectrum across the columns, and a pulse on the beat.
- **Every other effect, without code**: once bindings exist (§2.3.1), `level`
  and `beat` bind to a parameter the way a signal does — *Ripples*, its speed
  from the sound level. What is sound's own is the capture and the analysis;
  the path to a parameter is shared.

The microphone is the same pipeline on an input device; it comes only if an
effect needs it (a "microphone muted" light is better served by signals, §2.3).

#### 2.2.1 Decided for #107

- **Two parts**, as signals were. The first: capture, analysis, the `audio`
  input, two shipped effects (*Equalizer*, *Beat pulse*) and the gallery's
  mark. The second: any setting follows the sound, a third position beside
  *Value* and *Signal*.
- **Windows first.** WASAPI loopback on the default output, through the
  `windows` crate already in the tree rather than `cpal`, which would bring a
  second copy of it. Linux (the default sink's monitor) is an issue of its own;
  until then the gallery says the sound cannot be read there.
- **One capture, leased.** It starts when the first loop running an effect that
  declares `audio` starts, preview included, and stops when the last one ends.
  It follows the default output when it changes.
- **Analysis on the capture thread**, 60 times a second, whatever the number of
  loops reading it; a loop takes the latest result at each frame. A 2048-point
  FFT at 48 kHz is about 43 ms, the window §2.2 asks for; it is written here
  rather than taken from a crate, a hundred lines covered by tests.
- **Loopback gives nothing while nothing plays**: the missing time is counted as
  silence, so levels fall back to zero instead of freezing.
- **Settings follow six sources** in the second part, each 0..1: *volume*,
  *beat* (a short pulse), *bass* (below 250 Hz), *mids* (250 Hz to 4 kHz),
  *highs*, and *tone*, how high the sound sits (its spectral centroid, low to
  high). No pitch nor tempo: on music several notes sound at once, and a tempo
  takes seconds of listening and stays approximate.
- **How a setting takes a source:** a number across its whole range, silence at
  its minimum; a flag on when the source passes half; a colour by its hue,
  turned around the wheel from the colour set, so *tone* makes low sounds and
  high ones different colours.
- **Choosing it:** *Sound* is a third position beside *Value* and *Signal*, with
  a list of the six sources where *Signal* has a name field.
- **One calibration, in Settings › Sound:** a gain and a beat sensitivity,
  applied in the analysis, so every effect and every setting following the
  sound hears alike. How loud the computer plays and what kind of music it is
  are the listener's, not an effect's: no effect carries its own. A live meter
  of the six sources sits beside them, the capture running while it is shown.

#### 2.2.2 A device's brightness follows too (#239)

A setting following the sound makes one effect react; making every effect
react that way would mean a setting in each. The device's brightness is the
one value every effect shares, so it follows instead.

- **Per device, beside the Brightness slider**, with the same *Value* /
  *Signal* / *Sound* switch. It belongs to the device, not the effect: it holds
  when the effect changes, when a rule takes over and when the app restarts.
- **The slider stays the ceiling**, written to the hardware as before. What
  follows is a factor from a floor to 1 on the colours of each frame, applied by
  the engine before the frame goes to the device and to the simulator. Writing
  the hardware brightness instead would be one more HID report per frame, three
  on the Alienware, for a value the firmware may keep; scaling the frame costs
  nothing on the bus, and the simulator still shows what the device is sent.
- **No slider without a brightness command** (#334). A definition without
  `brightness` reports, the Alienware 17 R5 or the m18 R1's zones, gets the
  switch alone, scaling from 100 %; a level saved for it is never written.
- **The sound:** the six sources of §2.2.1, from the floor in silence to 1.
  *Beat* is already a pulse dying down, so the light jumps and settles.
- **A signal:** a number is a percent, held between the floor and 100, as a
  number setting takes a signal; anything else leaves the factor at 1.
- **The floor**, 20 % unless moved, keeps an effect visible between two beats.
- **The preview** borrows the device's factor with its layout: it shows what
  applying the effect would give.
- **Firmware effects** send no frame, so nothing scales them: the switch is
  disabled while one is applied.

### 2.3 External signals

Named values that other software sends to Candeo:

```text
POST http://127.0.0.1:<port>/signals   { "doorbell": "ring", "ci": "failed", "volume": 0.4 }
```

They reach an effect **through its parameters**, not as a bag of names it has to
read (§2.3.1):

```text
Fixed gradient · colour ← signal "status"   ·   Ripples · speed ← signal "volume"
```

**Why it matters most**: once other software can push values, every integration
Candeo does not write becomes a script — Home Assistant, a mute state, a
recording state, a machine joining the network.

**The sender says *what*, Candeo says *where*.** A request names values and
nothing else: no device, no zone, no effect, no colour. Five reasons, and they
all point the same way.

- A signal is **a fact about the world**, not a lighting instruction. The sender
  knows the fact; it knows nothing of which keyboard is plugged in, which effect
  is running or which zone is free. Home Assistant has no idea what `1532:658`
  is, and must not have to learn.
- **The mapping from fact to light already exists**: it is the rule (§3), which
  names the devices, the effect, its settings, the duration and the priority. A
  sender choosing the device would put the decision in two places, and the rule
  list would stop being the single readable answer to "why is my keyboard red".
- It **survives the hardware**. Unplug one keyboard, buy another: the sender is
  unchanged. A rule naming a device that is not there simply does not fire.
- The **blast radius of the token** is not the same. A token that protects
  "set a named value" is not a token that protects "drive my hardware from the
  network" — which would also mean validating effect names, parameters and
  geometry over HTTP, the whole gallery exposed.
- A signal naming a device would **bypass the resolver**, and with it the
  priority between rules that §3.1 exists to keep.

Whoever wants direct control is served by §2.3.1, without giving any of this up:
a parameter of the running effect reads the value, and the person chose which
effect and which device. The sender supplies the value, the person supplies the
place.

- **What a request may carry**:
  - Strings, numbers and booleans, **flat**. No objects, no arrays: a rule
    compares one equality and an effect reads one scalar; nested, both would
    need a path language nobody asked for.
  - Bounds, so a broken sender cannot grow the process: at most 64 signals, a
    name of at most 64 characters, a string value of at most 256.
  - **Nothing is whitelisted.** A signal no rule and no effect mentions lights
    nothing — and still shows in the panel below. That is the discovery loop:
    send it, see it, then write the rule.
- **A signal's lifetime**: 60 s by default, set per request (`?ttl=`), `0`
  meaning "until erased"; an empty string erases it. The default protects
  against a sender that dies, which is right for a watcher that re-sends in a
  loop anyway, and wrong on its own for a state pushed once — `build=failed` must
  not go out by itself while the build is still broken: that sender says
  `?ttl=0`. The time left is shown beside each signal in Settings, so an expiry
  is never a surprise.
- **The API is the only way in, and HTTP is enough for every sender.** `curl`
  ships with Windows, PowerShell has `Invoke-RestMethod`, Home Assistant has
  `rest_command`. An earlier version of this section put a command line first,
  `candeo signal name=value`, relayed through the single-instance channel so
  that no port would open. Writing it showed what it would cost: the release
  binary is a Windows GUI program, which PowerShell does not wait for — the
  command would return at once, with no exit code a script can read and no
  message — so it needed a second, console binary, put on `PATH` by every
  installer and aliased in the MSIX; and that channel joins arguments with `|`,
  so a value holding one would be cut. HTTP answers with a status a script can
  test, from any machine, with no binary to ship. A command line can come back
  later as a thin client of this API, if anyone asks.
- **The request**: `POST /signals`, a flat JSON object, `?ttl=` optional.
  - `200` with each accepted name and when it expires; `400` for a value or a
    name out of bounds, with the reason; `401` without the right token; `413`
    beyond the bounds.
  - `GET /signals` answers what is held, for a script that wants to check.
  - No path names a device.
- **Off by default**, enabled in Settings. The port is 7317, editable there
  should something else hold it.
- **A token on every request**, `Authorization: Bearer …`, shown in Settings
  with Copy and a button to make a new one — **loopback included**. A port is
  no barrier: a web page can send a request to any port of `127.0.0.1`, the
  default one is documented, and a page can try many in seconds. For the same
  reason a request carrying an `Origin` header — a browser's — is refused, and
  the API answers no CORS preflight. It does not check `Host`: Home Assistant
  may call this machine by its name, and the token already covers what that
  check would add.
- **Where it listens is chosen by interface, not by address.** Settings lists
  the interfaces that are up, each with its name and its current address —
  *Wi-Fi — 192.0.2.23*, *Ethernet*, *vEthernet (WSL)* — and loopback, always
  ticked. Ticking another one says, once, that other machines on that network
  can send signals, with the token. The choice is kept **by name**: an address
  changes with DHCP, another Wi-Fi or a dock, and the listeners follow the
  addresses of the ticked interfaces when they change. Home Assistant on
  another machine is the main reason this exists, not an afterthought.
- **The firewall**: listening on loopback only, Windows asks nothing. The first
  time another interface is ticked, Windows asks once whether to allow Candeo,
  on private networks by default; nothing in the installers changes.
- **Seeing what arrived**: Settings lists the signals held right now — name,
  value, time left — and sends a test one, so a rule can be tried before any
  sender exists. Without it, a rule names a signal nobody can see, and nothing
  is debuggable.
- **Home Assistant**: its `rest_command` is enough, and the documentation gives
  the example. MQTT, with Candeo as a client of the broker Home Assistant
  already runs, needs no inbound port and could expose Candeo as an entity. It
  is a later step, if HTTP proves awkward there.
- Signals are also **automation triggers** (§3.2): "when `build` equals
  `failed`", held while it does or flashed for a few seconds at each send.

**Two pull requests, in this order.**

1. **Signals and their API**: the store, the HTTP API with its token and its
   interfaces, the `signal` trigger in the Automations tab, the Signals block in
   Settings, and the Home Assistant example. After it, any sender on this
   machine or the local network lights a device through a rule.
2. **Signals in effects**: the parameter bindings of §2.3.1, and the bag for
   effect authors that closes it.

#### 2.3.1 How a signal reaches an effect: it binds to a parameter

**Through a binding, signals do not follow §1**, and this is why: an effect
declares nothing, reads nothing and is not marked in the gallery. (The bag for
effect authors, at the end of this section, does.)

**The arrow points from the effect to the signal.** A signal does not find an
effect to drive; a **parameter of an effect names the signal it reads**. Instead
of a fixed value, a parameter is bound: *Fixed gradient*, whose colour reads
`status`; *Ripples*, whose speed reads `volume`.

A first version of this section gave the effect the whole bag —
`inputs: ['signals']`, `render({ signals })` — and it was wrong in three ways:

- **The effect's author chose the names.** Someone would have to send `status`
  because it is written in that effect's source. The coupling is invisible and
  it points the wrong way.
- **Every effect would parse strings.** What is `"red"`? Each one would carry
  its own vocabulary, its own conversion and its own handling of nonsense.
- **Nothing would be typed**, so the gallery could show nothing and the preview
  could draw nothing.

Binding a parameter puts the conversion **in one place, once, typed**, against
the four `ParamSpec` kinds that already exist: `color` takes `#rrggbb`, `number`
takes a number and is clamped to its declared `min`/`max`, `boolean` takes true
or false, `choice` takes one of its options. **A value that is missing or does
not convert leaves the configured value in place** — so nothing goes dark,
nothing needs a special case, and the preview and the swatch draw at rest.

**That conversion belongs to the bootstrap, not to Rust**, and the storage
module says why: `EffectParamsRecord.values` is a raw JSON map on purpose,
because typing parameters there "would create a second source of truth, which
would diverge at the first parameter type added". Rust therefore cannot turn
`"#ff0000"` into a colour. The bootstrap can: `__candeo_manifest` already
carries `effect.params`, so the specs are there, next to where presses and the
clock are already decoded.

So the host **never touches `params`**. It passes the bound values that exist
alongside it, raw — `{ "colour": "#ff0000" }` — and a signal that is absent or
expired is simply not in it. The bootstrap converts each against its spec: it
replaces the value on success, and on failure or absence the configured value is
still there, never having been overwritten. The fallback above falls out of that
rather than being written.

And every shipped effect becomes signal-driven without a line of code. There is
no *Status* effect to write.

**Words belong to rules, values belong to bindings.** `{"status": "red"}` where
red is a state someone chose is a rule — *when `status` is `red`, show a red
Fixed gradient on the ring* — where the word is written by the person who reads
it, and where priority between rules applies. A colour the sender computed is a
value, and travels as `#ff0000` into a bound parameter. **No mapping table in a
binding** (`failed → red`): that would be a small language, and a second place
where lighting is decided — the very thing this section refuses of the API.

**Where a binding is written: in the parameter's own row, nowhere new.**
`EffectParamsForm` is already the gallery's form *and* a rule's, so the
affordance appears in both by existing once. The control is the pattern §3.2
already settled for cron: **one of the two holds the parameter at a time**, a
value or a signal, the other shown disabled. The name is picked from the signals
held right now — the same list as the Settings panel — or typed, since a
parameter is often bound before its sender ever runs; a name never received is
shown as such and not as an error, as a rule naming a deleted effect stays and
does nothing (§3.4).

**A binding is not a rule, and must not grow into one.**

| | A rule | A binding |
|---|---|---|
| Decides | **which** effect runs | **one value** of the effect already running |
| Carries | a trigger, devices, a duration, a priority, an order | none of these |
| Reads as | a sentence | a field |

Giving bindings an ordered list with priorities would rebuild the scheduler to
fill in a box. A binding **follows the effect, not the device**:
`EffectParamsRecord` is already keyed on (vid, pid, effect), so bindings live in
that same record beside `values`, created and erased with it. A rule carries its
own in `show`, exactly as it already carries its own `params` (§3.2).

**Where it costs.** Parameters are already read afresh on every frame, inside
the render loop, so the bound values are gathered in that one place — the loop
holds the signal store the API writes to, as it holds key presses, and touches
it only when something is bound or declared. **Two arguments** are added to the
host's render entry point, next to presses and the clock: the raw values bound
to parameters, and the bag below. An earlier draft of this section said none,
and was wrong: the conversion needs the specs, which are in the bootstrap. For
bindings nothing else moves: no manifest flag, no gallery badge. The work is in
the settings form.

**What converts**, as implemented: `color` takes `#rrggbb` or `#rgb`, the `#`
optional; `number` takes a number or its text, clamped to `min`/`max`;
`boolean` takes `true`/`false`, `1`/`0`, or their text; `choice` takes one of
its options' values; `text` takes any value as its text, cut at `maxLength`
(#217). Anything else — and a parameter the effect does not
declare — leaves the configured value. Restoring an effect's declared settings
unbinds its parameters too: it starts again from the effect as written.

**A binding names its source, not only a signal.** It is written `signal:status`
rather than `status`, so another per-frame value binds the same way: the sound
level and the beat of §2.2 need no second mechanism to drive a shipped effect.

**The bag, for effect authors.** `inputs: ['signals']` gives an effect every
held value, as it already receives key presses and the clock — and that part
does follow §1. It is the way out for an effect drawing many values at once,
not the main mechanism: an effect reading `signals.build` works only for whoever
sends exactly `build`, cannot be shared as it is, and draws nothing at rest in
the gallery. It is not a safety question: the effect runs in the QuickJS
sandbox, the values are flat and bounded, and nothing lets a sender choose a
device or an effect. The effects API documents it as an author's tool. The bag
is frozen, like presses; an effect declaring it gets its error text kept out of
the log, as one reading key presses does, since a value can end up in it.

### 2.4 The computer's own activity (#241, #242)

```ts
render({ system }) // { cpu, memory, gpu, cpuTemp, gpuTemp, cpuPower, … }
```

What the computer is doing reaches effects and settings the way the sound does:
an input for effects, a fourth position for settings and a device's brightness.
Temperatures are what people ask for most, as a colour from cool to hot, a bar
along the function row or a warning when something overheats; load comes next.

**Read without a driver and without administrator rights**, or not at all.
Every tool that reads a CPU temperature on Windows either installs a kernel
driver (WinRing0, flagged by Windows Defender since March 2025; PawnIO; each
vendor's own) or runs elevated to reach the vendor's WMI (Dell's AWCC, Intel's
ESIF, `MSAcpi_ThermalZoneTemperature`). Candeo does neither: an application
that lights a keyboard has no business in the kernel, and a Store package does
not run elevated. What that leaves, measured on the Alienware m18 R1 (Windows
11, not elevated, 2026-09-29):

| Source | 0..1 | Windows | Linux | On the m18 R1 |
|---|---|---|---|---|
| `cpu`, CPU load | the percentage | PDH `Processor Information(_Total)\% Processor Utility`, as Task Manager | `/proc/stat` | read |
| `memory`, memory in use | the share in use | `GlobalMemoryStatusEx` | `/proc/meminfo` | read |
| `gpu`, GPU load | the busiest engine | PDH `GPU Engine(*)\Utilization Percentage`, summed per adapter and engine as Task Manager does | amdgpu's `gpu_busy_percent` | read |
| `gpuTemp`, GPU temperature | 30 → 85 °C | `D3DKMTQueryAdapterInfo`, `KMTQAITYPE_ADAPTERPERFDATA`, in tenths of a degree: what Task Manager shows, any vendor, WDDM 2.4 | amdgpu's `hwmon` | read, 50.9 °C where `nvidia-smi` said 51 |
| `cpuTemp`, CPU temperature | 40 → 95 °C | the ACPI thermal zones, PDH `Thermal Zone Information(*)\High Precision Temperature` | `hwmon`: `coretemp`, `k10temp` | **not readable**: the firmware declares no thermal zone |
| `cpuPower`, CPU package power | against the highest seen, 45 W at least | PDH `Energy Meter(RAPL_Package0_PKG)\Power`, in milliwatts | not readable: RAPL is root only | read, 60 W under load |

- **CPU power stands in for its temperature** where the temperature cannot be
  read: it follows load and heat within a second, and it is read on every recent
  Intel and AMD processor. It has no natural maximum, so it is scaled against the
  highest value seen since Candeo started, never less than 45 W, so an idle
  computer is not at the top of its range.
- **Counter names are localised** (*Informations de zone thermique* on a French
  Windows): they are opened by their English names, `PdhAddEnglishCounterW`.
- **A source that cannot be read is `null`** for an effect, which draws what it
  draws without it. A setting following it keeps the value set, as one following
  an absent signal does, and a brightness following it stays at the ceiling.
- **Temperatures map to 0..1 over a fixed range**, from a cool computer to one
  close to throttling. Effects also receive the degrees and the watts, for an
  author who wants their own range: `cpuCelsius`, `gpuCelsius`, `cpuWatts`.
- **Not read, and why:** the vendor WMI and `MSAcpi_ThermalZoneTemperature`
  need administrator rights; the drivers are what this section refuses; the
  monitors people run beside (LibreHardwareMonitor's web server, HWiNFO's shared
  memory, which its free version turns off after twelve hours) would make Candeo
  depend on another program being set up. Any of them can come back if people
  ask, as another source of the same values.
- **Network rates** (#241) wait: a rate has no natural maximum, and scaling it
  against the highest seen makes a download look the same on any connection.

#### 2.4.1 How it runs

- **One sampler, leased**, like the sound capture (§2.2.1): a thread of its own
  starts when the first reader appears — a loop running an effect that declares
  `system`, a setting or a brightness following a system source, the readout in
  Settings — and stops after the last one. Nothing is read while nobody looks.
- **Once a second.** PDH needs two samples a second apart for a rate, and a
  temperature or a load moves no faster. Between two samples a loop eases each
  value over the second, so a setting following it does not step.
- **A sleeping GPU:** a hybrid laptop turns its dedicated GPU off when nothing
  uses it, and waking it to read a temperature would cost battery for a value
  nobody needs then. The query is the one Task Manager makes every second for
  its own display, and an adapter that does not answer is `null`. Whether it
  keeps a dedicated GPU awake is not measured yet: the m18 R1 drives its screen
  from its dedicated GPU, which never sleeps.
- **Choosing it:** *System* is a fourth position beside *Value*, *Signal* and
  *Sound*, for a setting, a rule's setting and a device's brightness, with a list
  of the six sources. A source this computer cannot read is listed disabled.
  A setting takes a source as it takes the sound: a number across its range, a
  flag past half, a colour turned around the wheel.
- **Settings › System** shows each source's value live, or *not readable on this
  computer*: the one place that says what this computer offers, and why a
  setting following a source there does nothing.
- **Privacy:** numbers only, read on this computer and sent nowhere: no process
  names, no adapter names, no serial.

### 2.5 Later, if asked

| Source | What an effect would see | Why later |
|---|---|---|
| Screen colors | average colors along the screen's edges | screen capture (Windows Graphics Capture, a PipeWire portal): costly, and the most sensitive input there is |
| Games | health, ammunition, round state | per-game integrations (CS2 and Dota "Game State Integration" post JSON locally): signals (§2.3) can carry them first. Shipped that way for both games: [`game-state-integration.md`](game-state-integration.md) |

## 3. Automations

**Shipped with the `cron` trigger** (#106): the resolver and the scheduler in
`src-tauri/src/automations/`, `rules` in `settings.json`, the Automations tab,
interruptions on the device card and in the tray. What the implementation had to
decide beyond this section is written at the end of it, in §3.6.

### 3.1 The principle: one effect per device, interrupted

A device still runs **exactly one effect** at a time. What changes is where that
effect comes from:

- the **applied effect** — the one chosen in the gallery, remembered in
  `activeEffects` — is the device's resting state;
- an **interruption** replaces it for a while, then gives it back.

At any moment the engine runs the interruption with the highest priority that is
active for the device, or else the applied effect. An interruption never
rewrites `activeEffects`: when it ends, the device goes back to what someone
chose, with its settings.

A rule may also interrupt nothing and draw a layer over what runs:
[`composition.md`](composition.md) §3.6.

### 3.2 Rules

A rule is one sentence someone can read back:

> **Every hour** · **on** *DeathStalker V2 Pro* · **show** *Clock* · **for**
> *10 seconds*

```json
"rules": [{
  "id": "…", "name": "Hourly clock", "enabled": true,
  "devices": [{ "vid": 5426, "pid": 658 }],
  "when": { "kind": "cron", "expr": "0 * * * *" },
  "show": { "effect": "shipped:Clock", "params": {} },
  "for": { "seconds": 10 }
}]
```

- **When: a cron expression**, read against the local clock, and a duration. An
  occurrence starts each time the expression matches and lasts `for` seconds
  (10 unless said):

  | Rule | Expression | For |
  |---|---|---|
  | The hour | `0 * * * *` | 10 s |
  | Every quarter of an hour | `*/15 * * * *` | 10 s |
  | The night | `0 22 * * *` | 9 h |
  | Office hours, weekdays | `0 9-18 * * 1-5` | 10 s |
  | A flash every thirty seconds | `*/30 * * * * *` | 5 s |

  Five fields, or six with seconds first. **A first version had a trigger of its
  own** — `every` N seconds, `aligned` on the clock, `between` two times — and it
  was replaced before release: it said less than cron (no days, no fixed times)
  with more to explain and maintain. Cron's only loss is "every 7 seconds from when
  the rule was switched on", which nobody asked for.

  - **Back-to-back occurrences are one run.** When an occurrence starts before the
    last one ended — every second for a second — the interruption continues and the
    effect is not restarted: a steady display, not a flicker.
  - **A time window is a start and a duration**: at 22:00 for nine hours, show Off,
    turns the keyboard off at night.

- **The interface writes the common expressions as chips** — every minute, every
  quarter of an hour, every hour, at a time; every day, weekdays, weekend, chosen
  days — and an **advanced** field takes any expression, with its format explained
  beside it. One of the two holds a rule at a time; the other is shown disabled.

- **Other triggers, with their own pull requests**:

  | Trigger | Examples |
  |---|---|
  | `signal` | `build` equals `failed`, while it does; `doorbell` equals `ring`, for 5 seconds at each ring |
  | `idle` | nobody has used the computer for 10 minutes — shipped (#179), see §3.6 |
  | `app` | Code is in front — shipped (#476), see §3.7 |

- **Duration for these triggers**: `for: { seconds }` ends the interruption
  after a time (a flash), for a time or a signal that asks for one; `idle`, `app`
  and a signal that holds last as long as they do, and only *Try* uses it.
  **There is no second duration.** A first version of this section announced a `while`, and the implementation of `idle` (#179)
  found it was not needed: "as long as the trigger holds" is a property of the
  occurrence, not of the rule — the resolver answers with an **open**
  occurrence, known to last only until the next look, and the scheduler reads a
  string of them as one run (§3.6). A `signal` trigger says "while `build` is
  `failed`" exactly that way, and adds no field to a rule.

  **A `signal` rule takes either.** With `hold`, the default, its occurrence is
  open and lasts while the value holds, since the value was first set. With
  `hold: false`, it starts at **each receipt** of the value and lasts for `for`: a doorbell rung
  again flashes again, and rung during the flash lengthens it — one run, as
  back-to-back occurrences always are (§3.6). **There is no "becomes"**: the sender already chooses when to send,
  and the rule chooses how long it shows. The only comparison is equality;
  thresholds on numbers belong to bindings (§2.3.1).

  **A rule that adds a layer may also last until one of its keys is pressed**:
  `for: { seconds, untilPressed: true }`, for a schedule or a signal that does not
  hold. Presses are compared and not kept. See
  [`composition.md`](composition.md) §3.6.
- **Action**: any effect of the library or a hardware effect, including *Off*,
  with its own settings. A rule does not borrow the device's saved settings for
  that effect: the hourly clock and the clock applied by hand need not look the
  same.
- **Priority**: the order of the list. When two rules are active on one device,
  the higher one runs; when it ends, the next active one, or the applied effect.
  A rule hidden by a higher one is not postponed: its occurrence goes by unseen.
  The hourly clock placed under the night never shows at night.
  One that waits for a key press still waits, and shows once nothing hides it.

### 3.3 What someone does during an interruption

- **Applying an effect by hand** makes it the new applied effect, and ends the
  current interruption: a gesture always wins over a rule. It ends every rule
  under way on the device, not only the one on screen: otherwise the night the
  hourly clock was hiding would take the keyboard back a second later. Each rule
  triggers again at its next occurrence.
- **Resume** on the device card and in the tray ends the interruption now, the
  same way.
- **Pause automations**, in the tray and in Settings, suspends every rule until
  it is turned back on: a "do not disturb" for a meeting or a game.

### 3.4 Engine (Rust)

Rules must work with the window closed, so they live in Rust, next to the
engine:

- A **resolver**, a pure function, decides for each device what should run and
  why: `(now, rules, signals, idle times, applied effects, paused) → { effect,
  params, reason, until }`. It holds all the logic above and is tested without a
  clock or a device.
- A **scheduler** thread calls it on each event that can change the answer — a
  signal received, a rule edited, a device opened — and on a one-second tick for
  schedules and durations. When the answer changes for a device, it starts the
  new effect on that device through the same path as `start_effect`, without
  writing `activeEffects`.
- Going back restarts the applied effect: its `time` starts again from zero.
  Keeping the interrupted loop alive in the background would mean two loops per
  device, which §3.1 excludes.
- `engine_status` gains `interruption: { rule, until } | null` per device, and
  the state-changed event tells the window and the tray.
- Rules are written in `settings.json` under `rules`, validated when read. A rule
  naming a deleted effect stays, marked broken, and does nothing.

### 3.5 Interface

- **An Automations tab** in the rail, between Effects and Devices:
  - Each rule is a sentence of chips — *every hour* / *on weekdays* / *on* / *show*
    / *over my lighting* / *for* — each opening a small picker, or an advanced cron field (§3.2); the durations take presets
    and any number of seconds. The effect picker is the gallery's list; its
    settings form is the gallery's.
  - A new rule is switched on. *Try* plays a rule switched off too, so one that
    starts off looks ready and never answers its trigger.
  - A switch per rule, the order changed by dragging, and a **Try** button that
    triggers a rule once, now.
  - Empty state: examples to start from (hourly clock, night off, and a doorbell
    flash once signals exist), each creating a disabled rule to adjust.
- **The device card** in the gallery shows an interruption where it shows the
  running effect: "Clock — for 7 s, then Ripples", with **Resume**. A rule that
  draws over the lighting is named beside it: "Clock adds a layer"
  (`composition.md` §3.6).
- **The tray**: the device submenu names every rule at work the same way, and a
  **Pause automations** check item sits above *Open window*.
- **The simulator** shows what the device shows, interruption included, since it
  draws the device loop's frames.
- **An Activity tab** (#427), before Settings: why a device shows what it shows,
  one line per change, the newest first — when, on which device or region, what,
  and by whom: you, you from the notification area, a rule and its signal, or
  Candeo starting the applied effect again when a device opens (`src/activity.rs`).
  - **A tab of its own, not a list under the rules.** Most lines are what someone
    did, or Candeo at launch, and no rule's; and under the rules, the list was out of sight.
  - **A rule's line opens it** in *Automations* (#543), by its id: several rules
    may share a name, or the effect that names them. Deleted since, it is text.
  - **The last hundred, in memory.** It answers "what just happened"; a history on
    disk would say when someone is at the computer, which nobody asked to keep.
    The copied diagnostic does not include it: it has the log, which already says
    when effects, layers and rules start and stop.
  - **What someone or a rule did, once.** Not a slider being moved, a brightness or
    a setting following a signal, nor a preview. The brightness is one line, at
    the end of the gesture, and set again it takes the place of that line.
  - A layer a rule draws is listed once it is drawn, as the scheduler sees it each
    second. Hidden by a rule above that interrupts, it is not listed as gone. Its
    rule given another effect is listed; other settings or keys are not.
  - **What a rule showed ends with the rule, and not with who ended it.** *Rule
    “Night” ended* is true of its time over, its signal gone, or the rule paused,
    changed, turned off or deleted. The scheduler sees only that it is no longer
    under way; guessing who ended it named the wrong one. *Resume* is *You*, since
    the gesture says so itself. So is *Try*, which names no signal.
    When another rule takes the device at once, its own line says it all.

### 3.6 What the implementation decided

- **The applied effect to go back to may be a firmware one.** Candeo remembers a
  library effect in `activeEffects`, but nothing remembers a firmware effect set
  from the gallery. So before a first interruption, a device no host loop drives
  has its current effect read back — `0x0f`/`0x82`, the read the inspection
  already makes on opening — and that effect is set again when the rule ends. An
  effect that cannot be read back (Static, Breathing) gives way to *Off*: dark is
  better than the rule's last frame, frozen.
- **Resume and a gesture dismiss runs, not rules.** A run is occurrences of one
  rule that keep touching — less than a tick and a half apart. Dismissed, it stays
  dismissed while it continues, so Resume holds on every second for a second; after
  a gap the rule comes back, the next hour or the next night. **Every run under way
  on the device is dismissed**, found by asking the resolver at the gesture: a first
  version dismissed only the run on screen, and a lower rule under way took the
  device back at the next tick.
  A *Try* is dismissed apart from the rule's own run: made after the gesture, it
  is shown, and that run stays dismissed when it ends (#456).
- **What a rule shows is loaded before anything stops for it.** Its effect loads
  on the thread that will draw it, while what runs goes on; a firmware effect is
  looked up in the device's family. One that does not load, or that the device
  does not have, leaves the device as it is, the rules below it included. It is
  not tried again before the rule's next occurrence, unless the rule changes
  (#455). One that loads and then fails at every frame stops as any effect does,
  and turns the lights off.
- **A rule changed while it is shown is shown as it is now**, at the next tick:
  another effect, other settings or bindings take the device again. When the new
  effect does not load, the scheduler decides again at once without that
  occurrence. One that did not change keeps its effect between occurrences that
  touch, unless a tick finds none under way in between, and between a try and the
  rule's own run; the end announced is that of the one on screen (#465).
- **Rules are raw JSON in the file, read one by one.** A broken rule stays as
  written and does nothing; saving from the tab refuses a new broken rule — an
  expression that is not cron typed in the advanced field — not one already there.
- **Expressions are read by `croner`**, backwards from now on the local clock,
  daylight-saving changes included; **local time comes from `chrono`**: the
  standard library has no time zones, and `time`, already in the tree, refuses the
  local offset in a multithreaded process on Linux.
- **Pause automations** lives in `preferences`, so a "do not disturb" set for a
  game survives a restart in the middle of it; it is in the tray and in the tab.
- **`idle` reads the system's idle time, not key capture** (#179), unlike the
  first plan in §3.2. Capture reads keys system-wide, which Candeo does only while
  an effect asks for them (`key-input.md`); an idle rule would keep it on for a
  question that needs no key, and would take someone using only the mouse for
  absent. Windows answers with `GetLastInputInfo`, read once per tick. Linux has
  no single source, so the trigger is unavailable there and the tab says so
  (#183).
- **An idle occurrence is open.** It starts at the instant the threshold was
  crossed — the same instant at every look while nothing is touched, so the
  scheduler reads it as one run — and is known to last only until the next look.
  No end is announced; it ends at the first input, within a second. Minutes only:
  the use is "when I am away", and the tick is a second anyway.

### 3.7 The application in front (#476)

`when: { "kind": "app", "name": "Code.exe" }` applies while that program's window is
in front. Windows only: Wayland tells no program which window is in front, so the
choice is shown unavailable on Linux and such a rule does nothing there.

- **An application is its program's file name**, not its path: updates and the Store
  move the path. Two programs with one name are one application. Names are compared
  whole, in upper case, as Windows ignores case in file names. Candeo is an
  application like another: opening its window ends the rule for the one before.
- **It counts after a second.** Crossing a window with Alt+Tab must not restart a
  lighting twice. An application, or none, is *settled* once it has been read in
  front for a second without another between, on a clock nobody sets, and stays so
  until another one is. The scheduler looks again as that second ends rather than at
  its next tick: a change shows one to two seconds after it. On a device, a rule for
  one application follows a rule for another with no lighting between them.
- **A visit is the occurrence.** Each time an application settles is a visit, with a
  number. *Resume* ends the visit under way for a rule, as applying an effect does
  for one that replaces the lighting, however long it lasts; the next one shows the rule again, however soon. An instant would not do: a
  visit started before the computer's clock moved has no date to trust.
- **It is read only for a rule that waits for it**: one switched on, automations not
  paused. Otherwise nothing is read and what was settled is forgotten.
- **What Windows is asked**: the window in front, its process, and the file name of
  that process's program, readable for one run as administrator too. A Store
  application's window belongs to `ApplicationFrameHost.exe`: the program is then the
  one other process its child windows belong to, and none when there are several.
  A name that cannot be read is no application. A reading takes less than a
  millisecond (Windows 11, 2026-12-29). The title is never read.
- **The name stays between the person and their settings.** No log line, diagnostic
  or line of *Activity* says it; an assistant sees that a rule waits for an
  application, not which ([`mcp-server.md`](mcp-server.md)). A rule refused on saving
  is refused without repeating it.
- **The tab offers the programs that have a window** now, about those Alt+Tab
  shows, read as the choice opens, or takes a name typed.

## 4. Order of work

Each step is one pull request, with its issue:

1. **Resume the applied effect** when a device opens — at startup, on adoption,
   on replug (#81) — behind a Settings option, on by default (#102).
2. **Clock input** and the shipped *Clock* effect (#105).
3. **Automations with the `cron` trigger**: the resolver, the scheduler,
   `rules` in `settings.json`, the Automations tab, interruptions on the device
   card and in the tray. The periodic clock and the night window come with it
   (#106).
4. **Sound input** and two shipped effects (#107).
5. **External signals** (#108), in two pull requests (§2.3): the store, the
   HTTP API with its token and its interfaces, the `signal` trigger, the Signals
   block in Settings and the Home Assistant example; then the parameter bindings
   of §2.3.1 and the bag for effect authors.
6. **`idle` trigger** (#179), on Windows; Linux follows (#183). Then system
   metrics, if asked.
7. **`app` trigger** (#476), on Windows.

## 5. Out of scope

- Several effects composed on one device: side by side, one per region, is
  [`regions.md`](regions.md); layered or masked over the same lights, and rules
  adding a layer instead of interrupting, are decided in
  [`composition.md`](composition.md) (#360).
- Screen colors and game integrations beyond what signals carry.
- macOS.
