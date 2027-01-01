# Privacy policy

**Candeo collects nothing, sends nothing, and has no accounts.**

Published by [O2CSI](https://www.o2csi.com). This policy covers the Candeo
desktop application, however it was installed: from the Microsoft Store, from a
release of this repository, or through a package manager.

## What stays on the computer

Everything the application writes stays on the computer it runs on:

| What | Where |
|---|---|
| Settings, including which keyboards you chose to control and the signals token | `settings.json`, in the application's configuration folder |
| The effects you write, duplicate or drop in | `Documents\candeo\effects`, yours to open, move or delete |
| The effects the application ships, and their compiled form | the application's data and cache folders |
| The newer versions you were already told of | `versions-told.txt`, in the application's data folder |
| The log | the application's log folder, one file a day, the last seven kept |

None of it is sent anywhere. There is no account to create, no identifier
assigned, and no telemetry: the application does not count launches, does not
report which effects run, and sends nothing it reads about the computer.

**A scene you export is a file for you to give.** It is written in your Downloads
folder, and Candeo sends it nowhere. It holds the scene's name, the model of the
device it was saved on, and its effects by name with their settings: the texts
you typed in them and the names of the signals they follow included. No serial
number, no path, no computer or user name is added.

**A keyboard's serial number is never written down.** The settings and the log
identify a unit by a fingerprint derived from it, so two keyboards of the same
model can be told apart, in the settings or in a bug report, without the serial
itself appearing. A serial that an earlier version wrote into the settings is
replaced by its fingerprint the next time Candeo saves them.

**Key presses are not read**, except by an effect that declares it reacts to
typing — and then only as key positions and times, in memory, for the effect
being drawn — and while a rule set to last *until one of its keys is pressed*
is showing: each press is then compared with the keys the rule lights, and not
kept. What stays in memory meanwhile is which keys are held down, so that a held
key counts once, and, for each keyboard typed on, its model and the number
Windows gives it until it is unplugged, since only a press on the rule's models
of keyboard counts. Nothing is written to the log or to disk, and nothing leaves
the computer.

**Which application is in front is not read**, except while a rule that waits for
one is switched on and automations are not paused — and then only its program's
file name, `Code.exe`, every second or so, compared in memory with the one the rule
names. Window titles are never read. The programs that have a window open are
listed only when you open the choice of an application in a rule. The name you
choose is kept in the settings; none is written to the log, the copied diagnostic
or the Activity tab, given to an AI assistant, or sent anywhere.

**The sound the computer plays is not captured**, except while an effect that
reacts to sound runs, a setting follows the sound, or Settings › Sound shows its
meter — and then only what goes to the speakers, never the microphone. It is turned, in memory, into a few numbers per frame (how loud,
how much bass or treble, whether a beat lands) for the effect being drawn. The
sound itself is not recorded, not written to disk, and never leaves the computer;
the log says only when capture starts and stops.

**What the computer is doing is not read**, except while an effect that reacts
to it runs, a setting or a brightness follows it, or Settings › System shows it
— and then only a few totals, once a second: how busy the processor and the
graphics card are, how much memory is in use, their temperatures and the
processor's power. They are read without a driver and without administrator
rights, kept in memory for the effect being drawn, never written to disk and
never sent anywhere. Which program uses the processor or the graphics card is
not kept; the log says only when reading starts and stops.

The **Activity** tab lists the last hundred changes to your
lighting: when, on which device, what, and whether you or a rule made it. The
list is kept in memory only, and forgotten when you quit Candeo.

## The one request the application can make

Settings offers *Check for new versions*. When it is on, the application asks
`api.github.com` whether a newer version of Candeo is published, at launch and
then once a day, trying again after an hour when that fails. *Check now* asks
when you click it. The request names Candeo as the one asking, and carries no
version, no identifier and nothing about you or the computer; the answer is the
public list of this repository's releases, and the comparison happens on the
computer.

- It is a setting, on until you turn it off: **off, nothing is asked unless you
  click *Check now*.**
- **The Microsoft Store version asks too**, and announces a version once the
  Store has it. The Store updates the application either way.
- GitHub sees such a request the way it sees any visit to a public page,
  including the address it came from. GitHub's own
  [privacy statement](https://docs.github.com/site-policy/privacy-policies/github-privacy-statement)
  covers what it does with that.

Nothing is downloaded or installed by that check: it shows a version, in a
notification and in the window, with a button to the page to update from.

## Signals, if you turn them on

Settings offers *Receive signals from other software*: a local API through which
a script or a home-automation system sets named values — `build` is `failed` —
that your automation rules can react to. It is **off** until you turn it on.

- On, the application **listens** for requests on this computer, and on the
  network interfaces you tick, if any. It makes no request itself.
- Every request must carry a token shown in Settings, and a request coming from a
  web page is refused.
- The values received are **kept in memory only**, for their lifetime — a minute
  unless the sender says otherwise. They are never written to disk, never
  written to the log, and never sent anywhere.
- What a sender can do is set such values, and nothing else: it cannot choose a
  device or an effect, nor read your settings. What a value changes is decided
  by you — a rule that waits for it, or a setting you bound to it.

## Assistants, if you turn them on

Settings offers *Let assistants use Candeo*: an assistant on this computer that
speaks the Model Context Protocol — Claude, Codex, GitHub Copilot, Cursor,
VS Code — can then read Candeo, add effects to it, and ask you to change more. It is **off** until you turn
it on, and turning it off disconnects every assistant.

- **What an assistant can read**: your devices and what runs on them, their
  layouts, your effects and their source, presets, automation rules, the
  installed effects API, and the names of the signals held.
- **What an assistant can add**: effects and presets, under new names. It can
  also rename a preset.
- **What it must ask you for**: applying or stopping an effect, and replacing or
  deleting one of your effects or a preset. Candeo's window says what will change,
  and nothing does until you agree there. You can let assistants apply and stop
  effects without being asked; replacing and deleting always ask.
- **What it previews is made up**: an effect tried by an assistant reads no key
  press, sound, signal or temperature of your computer.
- **What it reads goes to the assistant, and to whatever service the assistant
  uses** to answer you — usually a model run by its publisher, under that
  publisher's own policy. Candeo does not choose that service, and sends nothing
  anywhere itself.
- **What it is never given**: the values of signals, the key presses or sound an
  effect reads, the error text of an effect that reads keys or signals, serial
  numbers, file paths, machine and user names, and the diagnostic.
- **Only your own programs can connect**: assistants reach Candeo through a local
  channel only your account on this computer can open. No network port opens.
- The log records when an assistant connects and leaves, by the name it gives,
  and each change it makes or asks for: the tool, the device, the effect, and
  whether you agreed. Never what it reads, nor the source, the settings or a
  preset's name.

## What you send, if you choose to

**Copy the diagnostic**, in Settings, puts on the clipboard what a bug report
needs: versions, the system, the state of the devices and of the engine. It is
written to be read before it is sent, and paths in it are shortened so the
account name does not appear. Nothing sends it: you decide where it goes.

**Report**, in Devices, and *Ask for its support*, on the first screen, open a
GitHub issue form in your browser, filled in with what Candeo knows of a device:

- for one Candeo does not support yet, its vendor and product ids, its maker, how
  the system lists it and the computer's model;
- for one lit by a definition you tried, its name, that definition's file and the
  firmware read.

Both carry Candeo's version and the system. No serial number and no path. Your
browser gives these details to GitHub when it opens the form, in the
page's address; they are published only if you submit the form yourself.

## Children

The application is a tool for controlling keyboard lighting. It is not directed
at children, and it collects no data from anyone.

## Changes

This policy is versioned with the application, in this repository. A change to
it is a commit, visible in the history like any other.

## Contact

Questions about this policy, or about what the application does with anything:
open an issue at <https://github.com/o2csi/candeo/issues>.
