# Scenes — a device's whole lighting, kept under a name

A lighting is an effect, its settings and the layers over it
([`composition.md`](composition.md) §3.2). Each part could be kept — settings as
a preset, a layer as a saved layer — but not the whole: going back to it meant
building it again. A **scene** keeps all of it and puts it back in one click
([#477](https://github.com/o2csi/candeo/issues/477)).

**The interface calls it a *lighting*** (*Your lighting*), since #548: *scene*
means a whole desk or room elsewhere, and is left free for several devices at
once. The record, the file's format and this page keep *scene*.

Status: implemented on one device, with its file (§7). A lighting for several
devices at once is
[#367](https://github.com/o2csi/candeo/issues/367).

## 1. The record

```json
"scenes": [
  {
    "name": "Calm evening",
    "vid": 5426, "pid": 661,
    "effect": "shipped:Aurora",
    "values": { "speed": 0.4 },
    "layers": [
      { "effect": "shipped:Fill", "values": { "r": 200 }, "mask": { "keys": ["11", "1e", "1f", "20"] } }
    ]
  }
]
```

- **At the root of `settings.json`**, absent while empty, in the order saved.
  `layers` goes bottom to top. No version bump.
- **`vid` and `pid` are the model it was saved on.** They say whether a mask's
  lights and region mean something on the target, nothing more: a scene is
  offered on every device.
- **Every value it starts with is kept**, not only what departs from the declared
  ones: a later default does not change a scene someone saw and named. A
  parameter added since takes its default.
- **A saved mask is copied, not linked**: editing or deleting it leaves the
  scene as it was.
- **No brightness**: it belongs to the device, as for presets and layers.
- **Each entry is read on its own.** One that cannot be read is not offered,
  stays in the file as it is, and costs the others nothing. Of two of one name,
  the first is offered. Fields this version does not know are written back.
- **Names** are trimmed, 1 to 64 characters, unique whatever the case.

## 2. Saving

What is saved is the lighting **kept** for the target, whatever a rule or a
hardware effect shows at that moment. The window first writes the settings moved
just before; if one cannot be written, nothing is saved.

- Refused without a library effect as the base, with one that cannot run there,
  or while an effect of the lighting is missing or not ready: a scene is never
  saved poorer because a file could not be read.
- A layer that cannot run for a reason of its own — its mask lights nothing, its
  blend is unknown — is left out. The dialog says which before, and the window
  after if that changed.
- *Update* replaces what a scene holds, its model included, and keeps its name
  and its place.

A hardware effect gives no scene: Candeo does not know its colours for sure.

## 3. On a target

One function (`plan`, in `scenes.rs`) says what a scene is on a target, for the
preview and for *Apply* alike.

- **The base** must exist, be ready and suit the lights, or the scene cannot be
  applied there. One sentence says why.
- **A layer** whose effect is missing or not ready, or whose mask lights nothing
  there, is left out and named. The rest applies.
- **On another model**, a mask keeps its key group and its keys, which name the
  same keys everywhere, and loses its lights and its region. A mask left with
  nothing leaves its layer out: read as empty, it would light the whole device.
- **Chosen keys the target does not have** are counted, and the layer runs on
  the others.
- **Seven layers at most**, as on any target ([`composition.md`](composition.md)).

## 4. Applying, and Undo

*Apply* replaces the target's effect, settings and stack. No confirmation is
asked: the preview showed the result, and *Undo* gives back what was there.

**Load, then write, then show.** The new loop is loaded while the old one runs;
the file is written; then the new one takes over. A base that does not load or a
disk that refuses changes neither the file nor the lighting.

On a region, the others keep their records and start again with them: a device
has one loop. *Send to the device* stays as it was; off, the device receives
nothing.

***Undo* lasts until the next change of that device's lighting**, whoever makes
it, on any of its regions. Rust keeps the one application that can be undone, in
memory, with the lighting it left; it compares that with the lighting now. An
effect or a saved mask that changed ends it too. Brightness and the rules' layers
do not: they are not what *Apply* replaced. Asking again rather than following
each event means a new way to change the lighting cannot be forgotten, provided
it goes through the file or the engine. A change taken back before it is asked
again leaves the lighting as *Apply* left it, and *Undo* with it.

Two limits, accepted: a rule or a plugged device at the very moment of the click
can win over the scene, as over any *Apply*; and a disk that starts refusing
writes in the middle of an effect's renaming breaks what uses that effect, scenes
included.

## 5. Effects renamed or deleted

A scene names its effects by key. Renaming one in Candeo renames it in the
scenes. **Deleting one leaves the scenes as they are**, unlike presets and
layers: a scene is worth more than one of its effects, and it works again once an
effect has that key. Until then its layer is left out and named, or the scene
cannot be applied.

## 6. In the window

- *Your lighting* stands above the effects while the base row is selected, as *Your
  layers* does for a layer.
- A picked scene is previewed whole and its card shows its settings, which cannot
  be changed there: apply it, change it, then *Update*. Two places to change one
  lighting would need a rule for which one wins.
- *Save this lighting…* is in the base's card while what is shown is what is
  applied.
- **Two icons beside *Layers***, on the selected target's card, do it from
  wherever one is (#548): a floppy disk opens the same dialog, an arrow out of a
  tray writes the file of §7 at once, named after the effect, and the gallery
  keeps nothing of it. Both take the lighting **kept** (§2). They are off, and
  say why, with no effect applied or while a hardware effect runs there by
  choice; one a rule shows for a while hides the lighting and stops neither.
- A deleted scene leaves *Undo* in its place until the scenes change.
- *Your lighting* shows without any scene too: *Import…* is in its title.

The tray, the rules and the assistants do not offer scenes.

## 7. As a file

*Export…*, in a scene's menu, writes `Calm evening.candeo.json` in the Downloads
folder; the icon beside *Layers* writes the lighting applied (§6). It follows
the rules of §2: a missing effect refuses the whole, a layer that cannot run for
a reason of its own is left out and said. *Import…* reads such a file, says what
it brings, and adds it.

```json
{
  "candeo": "scene",
  "version": 1,
  "scene": {
    "name": "Calm evening",
    "vid": 5426, "pid": 661,
    "effect": "shipped:Aurora",
    "values": { "speed": 0.4 },
    "layers": [
      { "effect": "shipped:Fill", "values": { "r": 200 }, "mask": { "keys": ["11", "1e", "1f", "20"] } }
    ]
  }
}
```

- **`scene` is the record of §1.** `values`, `bindings` and `layers` may be
  absent. A layer holds `effect` and, when set, `values`, `bindings`, `mask`
  (`group`, `keys`, `lights`, `region`), `blend` (*screen* when absent),
  `opacity` (100) and `follows` (`source`, and `floor`, 20). At most seven layers
  and 1 MiB, in UTF-8.
- **Effects by name, never their code.** A file from a stranger is data. An
  effect the library does not have is said before the import, and the scene is
  kept whole: once an effect has that key, it is judged on the device as any
  other (§5). A key names the effect of
  *this* library, so one of the user's effects is marked as theirs: it may not be
  the sender's.
- **Nothing unknown, in or out.** A field this version does not know refuses the
  file, and refuses the export. Dropped instead, it could change what is lit: a
  mask read without it can light everything. A value is what an effect's setting
  can hold — a number, a text, a boolean, a colour — so nothing nests deeper than
  `settings.json` can be read back.
- **A look out of range is corrected, and said.** A whole `opacity` or `floor`
  outside 0 to 100 becomes the nearest of the two; an unknown `blend` is
  *screen*; a `source` nothing gives is no longer followed, its `floor` going
  with it. The review says what is corrected, each layer concerned with its
  correction, chosen in advance, or *Without this layer*. Anything else refuses
  the file: a number that is not whole or does not fit in 64 bits, a `blend` or a
  `source` that is not a text. `null` is absent. The file itself never changes.
  Masks and `bindings` are judged by the preview: the first depend on the device,
  the second on the effect.
- **A file refused when it is read opens a dialog**: its name, the reason, and
  *Choose another file…*. With another dialog opened meanwhile, or when Candeo's
  own settings are the problem, the view says it instead; what fails once *Import*
  is pressed is said in the review.
- **A `version` above 1 is said to come from a newer Candeo**, before the rest is
  judged. A change of the format raises it.
- **No file is replaced**: the creation itself refuses a name that exists, then
  ` (2)`, ` (3)` are tried. The file's name is valid on Windows and Linux whatever
  the scene's is.
- **Import adds, last, under the first free name, and previews.** The lights
  change at *Apply* only. Rust reads the text again rather than trusting what the
  window reviewed.

Rust writes the file, rather than a download of the window's: a download that
fails says nothing. A *Save as* dialog would need another dependency for a choice
the Downloads folder makes well enough.
