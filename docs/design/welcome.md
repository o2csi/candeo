# The guide at first launch

What someone sees who opens Candeo without having ever controlled a device
(#490): four steps that light their keyboard and put a layer over the effect.

## 1. In place of the empty columns

*Effects*, the first screen, listed the controlled devices: with none, it was
three columns to understand before anything could light. The guide takes their
place, never a dialog over them. A first version was a list of the devices and
*Control*, two clicks from a lit keyboard: tried on a new profile, it read as one
more settings page and explained nothing.

| Step | What it shows | What to do |
|---|---|---|
| 1. *Welcome to Candeo* | an effect on the drawing | *Start* |
| 2. The device | the first case of the table below | *Control* |
| 3. *Choose a first effect* | up to four effects, on the device | a click applies one |
| 4. *Add a layer* | the effect, and a red pulse on the movement keys | *Add a layer on the movement keys* |

The second step shows the first case that holds:

| Case | What to do |
|---|---|
| A known device is plugged in | *Control*, on each |
| A device is known by an unverified definition | to *Devices*, where *Try* is |
| A lighting device is detected, described by no definition | ask for its support, in the browser |
| None of these | plug one in; the supported devices, in the browser |

*Back*, in the third step, shows the devices again, to light another one: the one
already controlled stays lit, and *Choose its effect* returns to it.

In the third step, choosing is asking for light, where the gallery previews first.
*Skip the guide* leaves for the usual screen, until the application starts again;
on the last step, *Finish* does. The layer is an ordinary one: it stays, listed
with the others, and *Remove the layer* takes out that one, never another like it.

**On the drawing alone.** *Later*, in the second step, goes on without a device:
the effects and the layer then show on the drawing, by the preview engine, under
*Preview · nothing is sent*. So does the fourth step on a device without movement
keys, one lit by zones: over the effect just chosen there.

A device that does not open is shown in *Devices*, where its card says why.
*Live on the device* says the keyboard receives frames, not only that an effect
runs. A device already split into regions, or a library without built-in effects,
goes to the usual screen, which has the regions and the restoring. Without
*Breathing*, which the layer runs, the guide has no fourth step.

## 2. Who sees it

Someone all of whose devices are `detected`. *Release* keeps `ignored` in the
settings, so a device once controlled never goes back to it: an update alone
welcomes nobody again, and there is no "seen" flag to store. The guide comes
back when nothing in the list was ever controlled: after *Reset*, once the
definition file of the only controlled device is removed, or with another unit of
the same model, when Candeo knows the first one's serial number and can read the
new one's before opening it: otherwise the new one is taken for the first.

*See the guide again*, in *Settings*, opens it for anyone. Someone who has their
lighting sees it on the drawing alone, without the second step: on the device, it
would replace the effect they chose.

## 3. The first effects

*Diagonal wave*, *Breathing*, *Ripples* and *Starry night*: one that moves, one
that is calm, one that answers the keys, one that decorates. A device lit by
zones has neither rows nor keys: built-in effects that light it alone, without
sound, signals or key presses, make up the four, or fewer when the library has no
more.

## 4. A device plugged in while it shows

The window was told of a device plugged in only when Candeo opened or closed it.
It is now told of each arrival and departure the system reports, so a keyboard
plugged in appears here, and in *Devices*, without a refresh.

## 5. How others do it

Read in the comparison of November 2026 (`docs/comparison/rgb-controllers.md`
§8): SignalRGB asks to sign in or go on as a guest and sets up channels and a
layout; Artemis opens a wizard that installs plugins from its Workshop. Candeo
needs neither an account nor a download: every step of the guide is about light.

## 6. The tour of the tabs

Offered at the end of the guide, *Take the tour* or *Later*, and open to anyone
from *Settings*. The window dims but for one element, a bubble says what it is
for, and the screens open by themselves, as a click on their tab would open them.
It adds no rule and no layer, and applies nothing. *Quit* leaves it, *Finish* on
the last stop, and Escape on all of them.

| Stop | Where | What it lights |
|---|---|---|
| All your effects | *Effects* | the list |
| Your layers | *Effects* | the stack of the selected device, else the column of devices |
| Settings that move | *Effects* | the first *Value / Signal / Sound / System* switch, else the effect's panel |
| At the right moment | *Automations* | the first rule, or the examples offered without one, else *New rule* |
| Your devices | *Devices* | *Release*, else *Control*, else the head of the list |
| Your games | *Games* | the first game |
| What changed it? | *Activity* | the table, or its empty line |
| Over to you | *Settings* | *Help* |

*Games* is hidden until its option is ticked. The tour then points at that option
in *Settings*, after *Activity*, rather than skipping the stop: someone new would
not learn that games exist.

An element is named by a `data-tour` attribute in its own screen, and the stops
are in `composables/tour.ts`. A stop whose element is missing keeps its bubble, in
the middle of the window: a changed screen never blocks the tour.
