<div align="center">

<img src="apps/desktop/src-tauri/icons/128x128@2x.png" alt="" width="96" height="96">

# Candeo

**Your keyboard's lights, your way.**

One small app instead of the maker's lighting software. Pick an effect, make the
lights follow your music, or let them tell you when something happens. No
account, no administrator rights, nothing sent anywhere.

### [o2csi.github.io/candeo](https://o2csi.github.io/candeo/)

[![Release](https://img.shields.io/github/v/release/o2csi/candeo)](https://github.com/o2csi/candeo/releases/latest)
[![CI](https://img.shields.io/github/actions/workflow/status/o2csi/candeo/ci.yml?branch=main)](https://github.com/o2csi/candeo/actions/workflows/ci.yml)
[![License: GPL v3](https://img.shields.io/badge/license-GPL--3.0--only-blue)](LICENSE)

<img src="site/assets/gallery.png" width="850" alt="The Candeo gallery: the devices on the left, the saved lighting and the effects in the middle, and the effect selected drawn on a keyboard with its settings.">

</div>

## Install

| Where | How |
|---|---|
| Windows | The [Microsoft Store](https://apps.microsoft.com/detail/9MXFM8QT1X7P), which keeps it up to date |
| Windows, without the Store | The signed package from the [latest release](https://github.com/o2csi/candeo/releases/latest), or winget |
| Linux, experimental | The packages from the [latest release](https://github.com/o2csi/candeo/releases/latest) |

Windows is supported. Linux is experimental: no keyboard has been tried there
yet, and some features are missing ([Linux](docs/linux.md)).

[Install](https://o2csi.github.io/candeo/install.html) has every way in detail,
and how to check a download.

Then:

1. Open Candeo: a short guide has you control your keyboard and choose a first
   effect. It keeps running when you close the window.
2. Take the tour offered at the end: it shows what each tab does.

Both open again from *Settings*.

Candeo follows your system's language: English, French, Spanish, German,
Brazilian Portuguese, simplified Chinese or Japanese. *Settings* changes it.

## The tour

### Twenty-seven effects, tuned while you watch

<img src="packaging/store/screenshots/en-us/01-effects.png" width="850" alt="The Effects view: the gallery of effects and the selected one previewed on the keyboard with its settings.">

Waves, rain, a starry night, a clock, scrolling text, ripples from the keys you
press, fireworks on the beat. Each effect is drawn on a picture of your
keyboard as you change its settings, and the settings you like are kept as
presets. A whole lighting, layers included, is kept under a name, and shared as a
file. Your keyboard's own built-in effects are there too.

### Laptops, not only keyboards

<img src="packaging/store/screenshots/en-us/03-laptop-keyboard.png" width="850" alt="An effect running on a laptop's built-in keyboard.">

A laptop's built-in keyboard and its lighting zones are devices like any other:
the same effects, the same settings.

### One device, several regions

<img src="packaging/store/screenshots/en-us/04-regions.png" width="850" alt="A keyboard split into regions, each running its own effect.">

Split a device into regions and give each its own effect: the number row as an
equalizer, the rest as a slow wave.

### Layers: a second effect over the first

<img src="packaging/store/screenshots/en-us/02-layers.png" width="850" alt="Two layers over a wave: a color wheel on the number keys, and the movement keys in red.">

Put a second effect over the first on the keys you choose: a spectrum along
the number keys, the movement keys in red. Each layer has its keys, its blend
mode and its opacity.

### Lights that dance to your music

<img src="site/assets/sound.png" width="850" alt="An effect following the sound the computer plays.">

Effects made for sound, and any setting of any effect can follow it: faster
when it gets loud, redder with the bass. Candeo listens to what the computer
plays, never the microphone, and records nothing.
[Sound](https://o2csi.github.io/candeo/sound.html)

### Lights that tell you things

<img src="packaging/store/screenshots/en-us/05-automations.png" width="850" alt="The Automations view with its rules.">

- **Rules** run an effect at a time of day, on a schedule, when the computer
  has been idle, or while an application is in front (Windows): the time on the
  hour, the keyboard dark at night, a lighting for your editor. One can light
  a few keys until you press one of them. The Activity tab says which one lit the
  keyboard, and when.
  [Rules](https://o2csi.github.io/candeo/automations.html)
- **Signals** let a script, a build or Home Assistant set a named value that a
  rule waits for: the keyboard red when a build fails. Your coding agents fit
  too, one key each: busy, done, or waiting for you.
  [Signals](https://o2csi.github.io/candeo/signals.html)
- **The computer itself**: a setting or the brightness can follow how busy the
  processor or the graphics card is, read without a driver.

### Your games

<img src="packaging/store/screenshots/en-us/06-games.png" width="850" alt="The Games view: Counter-Strike 2 connected, the keys its lighting shows on, and its colors.">

Your health, ammo, flashes and the bomb in Counter-Strike 2; your hero's health,
mana and stuns in Dota 2. *Connect* writes the game's own state-integration
file, so the game tells Candeo what it chooses to tell. Nothing reads the
game's memory or its screen. During a match, its effect shows over your own
lighting, on the function and number keys, everywhere or on the keys you choose
one by one, or replaces it: you choose on a drawing of your keyboard. [Games](https://o2csi.github.io/candeo/games.html)

### Effects you write yourself

<img src="packaging/store/screenshots/en-us/08-editor.png" width="850" alt="The effect editor: TypeScript on the left, the effect running on the keyboard on the right.">

An effect is a short TypeScript file, previewed on your keyboard as you type.
This one is a rainbow sweeping across any keyboard:

```ts
import { bounds, center, defineEffect, hsv } from '@candeo/effects-api'

export default defineEffect({
  description: 'A rainbow sweeping across the keyboard',
  render({ layout, time, frame }) {
    const area = bounds(layout)
    for (const key of layout.keys) {
      const across = (center(key).x - area.x) / area.w
      frame.set(key, hsv(across * 360 - time * 60, 1, 1))
    }
  },
})
```

[Write an effect](https://o2csi.github.io/candeo/effects.html)

### It works with what you already use

- **Assistants.** Claude, Codex, GitHub Copilot, Cursor or VS Code can read
  your devices, effects, layers and rules through MCP, and write an effect with you:
  try it on a drawing of your keyboard, correct it and add it to your effects.
  Candeo asks you before one replaces or deletes anything and, unless you turn
  that off, before one applies or stops an effect. Off until you turn it on.
  [Assistants](https://o2csi.github.io/candeo/assistants.html)
- **Scripts and home automation.** Anything that can make an HTTP request can
  send a signal. [Signals](https://o2csi.github.io/candeo/signals.html)
- **Your own devices.** A device is described by a JSON file: no code and no
  rebuild. [Describe a device](https://o2csi.github.io/candeo/devices-guide.html)

More in [Build on Candeo](https://o2csi.github.io/candeo/sdk.html): where your
files live, the editor, the references.

## Supported devices

<img src="packaging/store/screenshots/en-us/07-devices.png" width="850" alt="The Devices view: each device with its state and the Control and Release actions.">

| Device | Kind | Lights | Surveyed |
|---|---|---|---|
| Razer DeathStalker V2 Pro, wired | Keyboard | 132 positions, 106 under a key | Firmware v1.5, 09/2026 |
| Alienware m18 R1 | Laptop keyboard | 103 keys, one colour each | 09/2026 |
| Alienware m18 R1 | Lighting zones | 3 zones: the ring in two halves, the logo | 09/2026 |
| Alienware 17 R5 | Laptop keyboard and lighting zones | 13 zones: the keyboard in four, the lid, the base, the touchpad | 10/2026 |

[Devices](https://o2csi.github.io/candeo/devices.html) lists more keyboards and
laptops to try. Each protocol is written down in
[`docs/protocol/`](docs/protocol/), every fact with the firmware and the date it
was established.

Missing your device? *Report*, in Devices, opens an issue form filled in with
what Candeo knows of it, without its serial number.

## What Candeo does to your hardware

- It runs as an ordinary user: **no administrator rights and no driver to
  install.**
- It only sends lighting commands. It never switches a keyboard to the maker's
  driver mode, so every key keeps working as the firmware intends.
- It lights only the devices you chose to *Control*, and *Release* hands one
  back.
- Protocols were surveyed for interoperability. All product names belong to
  their owners; this project is affiliated with none of them.

## Privacy

No account, no telemetry. This is everything Candeo can send or listen for, and
when:

| When | What | Why |
|---|---|---|
| At launch, then once a day, while *Check for new versions* is on (an hour later when it fails), and when you click *Check now* | One request to `api.github.com`, with no identifier | Is there a newer release? |
| While *Receive signals from other software* is on | Listens on this computer, and on the network interfaces you tick; every request needs a token | Scripts and games set values your rules wait for |
| While *Let assistants use Candeo* is on | A local channel only your account can open; no network port | Assistants read your devices, effects and rules, add effects, and ask you before changing anything else; you can let them apply and stop effects without asking |

Both listeners are off until you turn them on. A keyboard's serial number is
never written down, key presses and sound are read only by an effect that
reacts to them, in memory, and key presses by a rule waiting for one of its
keys, which keeps none. The whole policy is in [`PRIVACY.md`](PRIVACY.md).

## Building

Candeo is a [Tauri](https://tauri.app) application: Rust underneath, Vue 3 and
TypeScript for the window. With stable Rust 1.97+, Node 22.12+ and pnpm 12, and
on Linux the packages in [`docs/linux.md`](docs/linux.md):

```bash
pnpm install
pnpm tauri dev
```

## Contributing

- [`AGENTS.md`](AGENTS.md): the rules for changing the repository, and the
  checks CI runs.
- [`docs/design/`](docs/design/): decisions, written before the code.
- [`docs/protocol/`](docs/protocol/): the device protocols.
- [`docs/compatibility.md`](docs/compatibility.md): what keeps working from one
  version to the next, from 1.0 on.
- [How Candeo is built](https://o2csi.github.io/candeo/sdk.html#how-candeo-is-built),
  including the legal basis for surveying protocols.

The project was developed in a private repository before being published. Its
issues and pull requests were recreated here **under their original numbers**,
so `#N` references in commits, code and docs lead to the right place.

## License

Distributed under the terms of the GNU General Public License, **version 3
only** (`GPL-3.0-only`). See [`LICENSE`](LICENSE).
