# Connecting an assistant to Candeo

An assistant that speaks the Model Context Protocol — Claude Desktop, Claude
Code, Codex, GitHub Copilot, VS Code, Visual Studio, Cursor — can read Candeo:
the devices and what runs on them, their layouts, the effects library, presets,
automation rules, the names of the signals held, and the installed effects API.
It can also write an effect with you: check its source, preview it without
touching a device, and add it to the library. **To apply or stop an effect, or to
replace or delete one of yours, it asks you**: Candeo's window says what will
change, and nothing does until you agree there, unless you let assistants apply
and stop effects without asking. Why it is shaped this way is
[`mcp-server.md`](../design/mcp-server.md); this is phases 1 to 3 of its §9.

## Turning it on

In **Settings › Assistants**:

1. Turn on *Let assistants use Candeo*. It is off until then, and turning it off
   again drops every assistant connected.
2. Choose the assistant, copy the text shown, and paste it where the note says.
   It starts Candeo's own program with `--mcp`, at a path that survives
   updates.
3. Restart the assistant or reload its servers. Settings lists it, by the name
   it gives, once it is connected.

The texts, with `<path>` the program Settings shows:

| Assistant | Where | Text |
|---|---|---|
| Claude Desktop | `claude_desktop_config.json` | `{ "mcpServers": { "candeo": { "command": "<path>", "args": ["--mcp"] } } }` |
| Claude Code | a terminal | `claude mcp add --transport stdio --scope user candeo -- "<path>" --mcp` |
| Codex | the end of `~/.codex/config.toml` | `[mcp_servers.candeo]`, then `command = '<path>'` and `args = ["--mcp"]` on lines of their own |
| GitHub Copilot CLI | `~/.copilot/mcp-config.json` | `{ "mcpServers": { "candeo": { "type": "stdio", "command": "<path>", "args": ["--mcp"], "tools": ["*"] } } }` |
| VS Code, Visual Studio (GitHub Copilot) | VS Code's `mcp.json`; Visual Studio's `%USERPROFILE%\.mcp.json` | `{ "servers": { "candeo": { "type": "stdio", "command": "<path>", "args": ["--mcp"] } } }` |
| Cursor | `~/.cursor/mcp.json` | as Claude Desktop |
| Another | its server settings | the command `<path>`, the argument `--mcp` |

- **Codex**: the Codex CLI, its IDE extension and the ChatGPT desktop app share
  `config.toml`. The table goes at the end, since a TOML table takes every key
  below it up to the next table. The path is a literal string, between single
  quotes, which keeps a Windows path's backslashes; a path holding a single
  quote is a basic string, between double quotes, its backslashes doubled.
  `codex mcp add candeo -- "<path>" --mcp` writes the same table.
- **GitHub Copilot CLI**: the GitHub Copilot app reads the same file, and
  `copilot mcp add candeo -- "<path>" --mcp` writes the same server into it.
  `tools` is required there; `"*"` enables every tool.
- **GitHub Copilot in JetBrains IDEs, Eclipse and Xcode** reads a `servers`
  block too, in the `mcp.json` its chat opens. Its documentation writes a local
  server without `type`: `{ "servers": { "candeo": { "command": "<path>", "args": ["--mcp"] } } }`.
  Not tried.

`<path>` is, by build:

| Build | Program |
|---|---|
| Microsoft Store | `%LOCALAPPDATA%\Microsoft\WindowsApps\candeo.exe`, the package's execution alias |
| MSI, NSIS | the installed `candeo.exe` |
| deb, rpm | the installed `candeo` |
| AppImage | the image's own file |
| macOS | the executable inside the application bundle |

## How it connects

The assistant starts `candeo --mcp`, which starts nothing of Candeo: it connects
to the Candeo already running and copies bytes both ways, until either side
closes.

- **The pipe**: on Windows, a named pipe whose security descriptor grants the
  signed-in user alone, refusing remote clients; on Linux and macOS, a Unix
  socket of mode 0600 in a folder of mode 0700, `$XDG_RUNTIME_DIR/candeo/` or
  `mcp/` in Candeo's data folder. No network port opens, and there is no token
  to copy.
- **Both sides check each other**: Candeo drops a connection of another user,
  and the bridge refuses a pipe another user created.
- **Candeo not running, or MCP off**: the bridge waits 5 seconds, for a Candeo
  still starting at login, then writes *Candeo is not running, or MCP is off in
  its Settings.* to standard error, which assistants show in their server log,
  and exits with code 1. It never starts Candeo.
- **Four assistants at once.** A fifth connects and waits for one of them to
  close.

## The protocol

Candeo implements MCP **2026-07-28**, and answers clients still on an earlier
revision through the `initialize` handshake. The server is named `candeo`. It
offers tools, resources and one prompt, and no subscriptions.

**Bounds**: 20 calls a second per connection, beyond which a call is refused
with `mcpTooManyCalls`; messages of 4 MiB at most; one check or preview at a time
per connection, the next one waiting for it.

## Tools

Each tool has an input and an output schema, and returns `structuredContent` with
the same JSON as text. Its annotations say what it does: all have
`openWorldHint: false`; the eleven that read, check or preview have `readOnlyHint`
and `idempotentHint`; `destructiveHint` is on the six that may replace or erase
something, all those that write but `rename_preset`.

### Reading

| Tool | Input | What it gives |
|---|---|---|
| `list_devices` | | every device known, plugged in or not: whether it is controlled, open, split; what runs on it or on each region, with the settings kept for it, your layers over it, the first on top, and the rule interrupting it; whether frames reach it; and whether automations are paused |
| `get_layout` | `device?` | a device's lights — index, matrix row and column, key name, rectangle in key units, shape — its regions and outline; without `device`, the default layout effects are written against |
| `list_effects` | `kind?`: `builtin` or `user` | each effect: id, state, error, description, settings, `apiVersion`, inputs, the lights it suits, what it requires, a sample of its colours |
| `get_effect` | `id` | one effect and its TypeScript source |
| `get_effects_api` | | the installed API's declaration and the guide to writing an effect, as embedded resources, with `apiVersion` and Candeo's version |
| `list_presets` | `effect?` | presets: effect, name, values, bindings |
| `list_automations` | | the rules in priority order, without the name of the application one waits for; a rule that does not read with its error; the devices each interrupts now, and whether automations are paused |
| `check_automation` | `rule`, with the name of the application it waits for if it does | whether the rule would be accepted, its next three starts for a cron rule, in local time, and the devices it names that Candeo does not know; nothing is saved |
| `list_signals` | | whether signals are received, and each signal held, by name, with the milliseconds it has left |

### Writing an effect

None of these reads the keyboard, the sound, the signals or the computer, or
lights anything.

| Tool | Input | What it gives |
|---|---|---|
| `validate_effect` | `source`, `device?` | `ok`, `diagnostics`, and once the module loads, what it `declares`: description, settings, `apiVersion`, inputs, the lights it suits, what it requires. The source is compiled, loaded and rendered for a few frames, a key pressed and a beat among them. Nothing is written |
| `preview_effect` | `source`, or `effect`, an id; `device?`, `region?`; `params?` and `bindings?`; `times?`, in ms; `inputs?`; `image?`: `sheet` or `none` | `frames`, for each instant one `#rrggbb` per light in the order `get_layout` lists them; `summary`, a few of its colours, the share of lights lit and the share changing from one frame to the next; `diagnostics`; and a PNG of the frames side by side, each with its time |

- **A diagnostic** is `{ "step": "render", "line": 9, "column": 14, "message": "…" }`.
  `step` is `size`, `syntax`, `unsupported`, `import`, `load` or `render`; the
  line and column count from 1 in the TypeScript, in UTF-16 units, and are absent
  when the problem has no place there. Types are not checked.
- **Without a `device`**, the effect runs on the default layout or, when it is not
  for a keyboard, on the first device it is for: one known here, otherwise one
  built in for another computer. `device`, in a preview's answer, says which, and
  the other tools take it. One that suits no device, or not the one given, has a
  diagnostic instead of frames.
- **`bindings`** name what a setting follows: `signal:<name>`; `sound:volume`,
  `beat`, `bass`, `mids`, `highs` or `tone`; `system:cpu`, `memory`, `gpu`,
  `cpuTemp`, `gpuTemp` or `cpuPower`. Its value comes from `inputs`. A choice or
  a text follows a signal alone.
- **`times`**: 0, 250, 500, 1000 and 2000 by default, 120 at most, up to 60 000.
  They are rendered in order, one given twice once. `frameIndex` is that of a
  loop at 30 frames a second reaching the instant.
  An instant whose render fails is left out and has its diagnostic.
- **`inputs`** are made up: `presses` (`{ "light": 12, "time": 500 }`, the light
  by its index), `clock` (`2026-01-01T12:00:00`, local, the default), `signals`
  by name, `sound` (`level`, `peak`, 16 `bands`, `beats` in ms) and `system`
  (`cpu`, `memory` and `gpu` from 0 to 1, `cpuCelsius`, `gpuCelsius`,
  `cpuWatts`).

### Adding to the library

| Tool | Input | What it gives |
|---|---|---|
| `save_effect` | `name`, `source`, `replace?` | adds an effect: its `id`, `hash`, `state`, and what still goes wrong when it renders. A source that does not load is refused with `effectInvalid` and its `diagnostics` |
| `save_preset` | `effect`, `name`, `values?`, `bindings?`, `replace?` | adds a preset: the effect's presets. A setting not given takes its default |
| `rename_preset` | `effect`, `from`, `to` | the effect's presets |

A name already taken is refused (`effectExists`, `presetExists`), and so is that
of an effect gone from the folder while a device or a rule still uses it: it
would light up on its own (`effectNameInUse`). A value a setting cannot take is
refused with what it takes. Candeo's window shows what was added at once.

With `replace`, what has that name is replaced once you agree (below); with the
same content, nothing is asked nor written. When nothing has that name,
`replace` changes nothing to the call.

### Changing the lighting, replacing and deleting

| Tool | Input | What it gives |
|---|---|---|
| `apply_effect` | `device`, `region?`, `effect`; `preset?`, or `params?` and `bindings?` | applies an effect to a device that is open, or to a region of a split one, as *Apply* does: remembered, under the layers there, and ending a rule that interrupts the device. Without settings, those kept for the effect there. Answers with the device as `list_devices` gives it |
| `stop_effect` | `device`, `region?` | stops what is applied there, as *Stop* does; layers stay. Answers with the device |
| `save_effect`, `save_preset` | with `replace` | replaces one of your effects, or a preset. What runs an effect goes on with the version it started |
| `delete_effect` | `id` | deletes one of your effects, with its presets, its layers, saved or in use, and its settings: `{ "deleted": "user:Rain" }`. Rules that name it stay |
| `delete_preset` | `effect`, `name` | deletes a preset: the effect's presets left |

**Candeo asks you, in its own window.** It comes forward and says which assistant
asks, what will change and what else does: the effect replaced, the rule that
ends, where an effect is used, what is deleted with it. What an effect will look
like plays on a drawing of the device, or of one it suits when the change names
none. *Refuse*, Escape, or two minutes without an answer: nothing is done.

- **Without asking.** *Do not ask again to apply or stop an effect*, in the
  dialog, or *Ask before an assistant applies or stops an effect*, in **Settings ›
  Assistants**. It holds for every assistant. Replacing and deleting always ask.
- **The call waits** for your answer, with a progress message every 5 seconds
  when the assistant asked for them. One request at a time: another meanwhile is
  refused with `mcpConfirmationPending`.
- **What is done is what you were shown.** When it changed before you answered,
  the call is refused with `mcpChangedMeanwhile`. What *runs* on the device may
  have changed: you agreed to what is applied there, and that is what happens.
- **Nothing to change, nothing to ask**: the same source, the same settings, or a
  device where nothing is left to stop.

| Code | What happened |
|---|---|
| `mcpDeclined` | you refused; its text tells the assistant not to ask again unless you say so |
| `mcpNotConfirmed` | nobody answered in time |
| `mcpChangedMeanwhile` | what you agreed to was no longer what was there |
| `mcpCallEnded` | the call was cancelled, or MCP turned off, before the change |
| `mcpPartlyDone` | something changed and the rest failed: read the state again |
| `mcpEffectNotReady`, `mcpEffectFails`, `mcpEffectNotStarted` | the effect does not load, does not work there, or did not start |

A device is written `{ "vid": 5426, "pid": 658 }`, as everywhere in Candeo. An
effect's id is `shipped:<name>` or `user:<name>`.

**Errors.** A refusal, or an argument of the wrong shape, is a tool result with
`isError: true`, whose text is

```json
{ "code": "effectNotFound", "params": { "name": "user:Nothing" }, "message": "No effect is named “user:Nothing”." }
```

`code` is the error's code in Candeo (`errors.<code>` in its catalogs), and
`message` its English text, for the model to correct its call; `diagnostics` is
there when a source is what was refused. Only an unknown
tool or a malformed request is a JSON-RPC error.

## Resources

| URI | What it holds | Type |
|---|---|---|
| `candeo://effects-api` | `index.ts` of the installed `@candeo/effects-api`; `apiVersion` and `candeoVersion` in `_meta` | `text/x-typescript` |
| `candeo://effects-api/guide` | how to write an effect for this version | `text/markdown` |
| `candeo://effects-api/example` | the editor's starting point | `text/x-typescript` |
| `candeo://effects/{source}/{name}` | an effect's source; `source` is `shipped` or `user`, the name percent-encoded | `text/x-typescript` |
| `candeo://devices/{vid}-{pid}/layout` | a device's layout, as `get_layout` gives it, VID and PID in four hexadecimal digits: `1532-0292` | `application/json` |
| `candeo://devices/default/layout` | the default layout | `application/json` |
| `candeo://state` | what runs on each device and region, your layers over it, the rules interrupting them, the pause | `application/json` |

Every resource is listed, one per effect and per known device. Each is cached
privately; the API's three for a day, since they change only with Candeo, the
others not at all.

## The prompt

`create_effect` starts an effect from a `description`, for a `device` if one is
given (`0x1532:0x0292`). It brings the guide, the API and the layout, and asks
the assistant to write the effect, check it, look at it, correct it, save it
under a new name, and offer to light your device with it, which Candeo asks you
to agree to.

## What it never hands out

- **Signal values.** [`PRIVACY.md`](../../PRIVACY.md) promises they are sent
  nowhere, and an assistant passes what it reads to its model: `list_signals`
  gives names.
- **The error text of an effect that reads key presses or signals.** Such an
  effect writes what it likes into it; MCP says that it failed.
- **The frames of an applied effect**, raw HID access, files outside the effects
  library, `settings.json` as a whole.
- Serial numbers, device instance ids, paths, machine and user names, the copied
  diagnostic.

## The log

Candeo's log names each connection by its number and the assistant by the name
it gives: `assistant connected`, `assistant named itself`, `assistant
disconnected` at `info`. Each call that writes is one more line at `info`,
`assistant wrote`: the tool, the device, region and effect once Candeo has
recognised them, how it was allowed, and `done` or the code it was refused with.
`confirmed` is `window`, `not asked` when asking is off, `not needed`, or `no`.
Reads, checks and previews are at `debug`. Never the pipe's name or path, a
source, a value or a preset's name; the MCP library itself logs only errors.

**Activity**, in Candeo, names the assistant beside what it changed on a device.
