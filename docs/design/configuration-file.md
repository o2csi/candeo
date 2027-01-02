# The configuration file: everything in Candeo, on another computer

Changing computers, or reinstalling Windows, used to mean building everything
again: only one lighting at a time could leave Candeo
([`scenes.md`](scenes.md) §7). One file now holds the whole configuration
([#549](https://github.com/o2csi/candeo/issues/549)).

Status: the export is implemented; the import is not yet.

## 1. What it holds

```json
{
  "candeo": "configuration",
  "version": 1,
  "preferences": {
    "language": "fr", "theme": "dark", "resumeEffects": true,
    "checkForUpdates": true, "soundGain": 1.0, "soundSensitivity": 0.5
  },
  "effects": [{ "name": "Lighthouse", "source": "…" }],
  "devices": [
    {
      "vid": 5426, "pid": 661, "controlled": true, "brightness": 200,
      "effect": "user:Lighthouse",
      "follows": { "source": "sound:volume", "floor": 20 },
      "settings": [{ "effect": "user:Lighthouse", "values": { "speed": 2 } }],
      "layers": [{ "effect": "shipped:Fill", "mask": { "saved": "WASD" } }]
    }
  ],
  "scenes": [], "presets": [], "savedLayers": [],
  "savedMasks": [{ "name": "WASD", "keys": ["11", "1e", "1f", "20"] }],
  "rules": []
}
```

- **Every part may be absent**, and means none.
- **A preference is always written**, its default included: an import must be
  able to bring a default back. `system` stays `system`. A language or a theme
  only a newer version has is left out (§2).
- **The person's effects are in, as text**: without them, most of the rest
  would show nothing. Built-in effects are those of the computer that imports.
- **A device is a model**, without the fingerprint of its unit. Of two units of
  one model, the first controlled one is written, else the first. `controlled`,
  `brightness` and `follows` are absent when it is not controlled, at full
  brightness, or follows nothing.
- **`regions` is there when the model is split**, and only then, even empty. Each
  has what a whole device has: `effect`, `follows`, `settings`, `layers`.
- **No identifier.** Those of a layer, a saved mask or a rule mean something on
  one computer alone, and the import gives new ones. A layer names its saved mask
  by its name, and that mask is in the file.
- `scenes`, `presets`, `savedLayers`, `savedMasks` and `rules` are otherwise the
  records of `settings.json`.

**What belongs to the computer stays there**: the signals and their tokens, the
games connected, the assistants, the log, the pause of the rules, and the chosen
device definitions. The file holds no token and no serial number.

## 2. Writing it

*Export…*, in *Settings*, writes `Candeo configuration.candeo.json` in the
Downloads folder, or the next free name: no file is replaced.

- **Each item is judged by the function that reads it back.** One the reader
  would refuse, such as a rule made by a newer version, would cost the whole
  import: it is left out, and the window names it. On a device, the item is a
  layer, or the settings of one effect.
- So are an effect whose file is not text, and the changes made to a built-in
  effect outside Candeo.
- **What could not be read is not said missing: nothing is written.** An effect
  held by another program, the effects folder or the settings: the window says
  which, and the export is made again. Otherwise the gap would be found after the
  reinstallation.
- What is written is read back before it is saved.

## 3. Reading it

One reader for both directions, as strict as for a shared lighting: a field it
does not know, a value of another type, two items that are the same, a key
written twice, or a layer naming a mask the file does not hold refuses the file.
Two names differing by case or by the spaces around are the same; for an
effect, which is a file, by case alone. The keys of an
effect's own settings are the effect's, and are not judged.

`version` is read first: a file from a newer version says so, whatever else it
holds. An addition raises it. 16 MiB at most, in both directions; a shared
lighting keeps its own limit of 1 MiB.
