# What keeps working from one version to the next

This is what Candeo commits to **from version 1.0 on**, for every 1.x. Before
1.0, a version may still change these things, and its release notes say so.

## What keeps working in every 1.x

What you made with 1.0 opens in every later 1.x:

- your **effects**, written for version 1 of the
  [effects API](../packages/effects-api);
- the **lighting** you share as `.candeo.json` files (a *scene* below);
- your **device definitions**;
- your **settings**, with the scenes and the rules they hold;
- your **scripts that send signals**: everything
  [Sending signals to Candeo](api/signals.md) describes keeps its meaning.

A scene still needs its effects, and a device they can light.

Not covered:

- the tools offered to assistants through MCP: an assistant reads their list each
  time it connects;
- Linux, while it is [experimental](linux.md);
- the commands between Candeo's window and its core (`api/commands.md`);
- how built-in effects look: they may be improved.

## Going back to an older 1.x

- **Your settings are read.** A language, a theme, a log level or a device's
  state the older version does not know is at its default there. It comes back
  with the newer version, unless you made that choice again or reset your
  settings meanwhile.
- **Something newer may be refused or ignored**, one item at a time: an effect, a
  scene, a rule. The others are not affected.
- **Changing an item in the older version** may drop what that version does not
  show. A scene holding something newer may not be shared from it.
- **Built-in effects follow the version that runs.** One that only the newer
  version had becomes one of yours. One you had deleted may return with the newer
  version.

## For contributors

A 1.x **removes nothing** listed above, and changes no type and no meaning. What
it adds follows these rules:

- **Optional.** Leaving it out means what 1.0 did.
- **New settings go where older versions keep them**: the root of
  `settings.json`, `preferences`, a device, `mcp`, a layer, a preset. Not inside
  `signals`, `sound`, `definitions`, `activeEffects`, `effectParams`,
  `splitDevices` or what a brightness follows: an older version would erase it.
  What a rule or a scene holds is kept as it is, except that a renamed or moved
  effect is renamed there too.
- **What decides when or whether a rule or a scene acts takes a form older
  versions refuse**, such as a new kind of trigger. As an extra field, they would
  ignore it and act anyway.
- **An addition to the format of shared scenes raises its `version`.**
- **An effect that needs something newer declares it**, through `apiVersion` or
  `requires`.
