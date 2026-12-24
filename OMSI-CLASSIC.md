# openMapper, OMSI classic

A fork of [openMapper](https://github.com/openOMSI-org/openMapper) 0.3.15 (December 2026) with a
second layout: tabs, mouse and keys as in OMSI 2's own editor. It is AGPL-3.0 like openMapper;
whoever gets the program from you must be able to get this source too.

Start `openmapper.exe`. It has its own settings (`%USERPROFILE%\.openomsi\openmapper-classic.json`,
at the first start a copy of openMapper's), so an openMapper installed beside it stays as it is.
Updates are off: openMapper's own releases have no OMSI classic. Saving a map writes to that map,
so keep a copy of one you care about.

## The everyday things

| What | How |
| --- | --- |
| Select | Click. In the Objects tab only objects are taken, in Splines only splines |
| Turn the view / zoom | Right button / Shift + right button (switch: Extras, Alt. View Control) |
| Let go of the selection | Click the ground, or Esc. The type stays the current one |
| New one of the current type | `N`, move the mouse, click |
| Turn an object | `R`, move the mouse, click |
| Move it | `G`, move the mouse, click |
| Height and other numbers | Type them on the right, Enter (blue: not applied yet) |
| Snap a new spline to an end | Hold Ctrl while it is on the mouse, click. `F9`: its other end |
| Continue the selected spline | `N` while a spline is selected |
| Find an object | The list at the top of the tab has everything on the tile |
| Types | Those on the map. Load..., Load directory! and Load everything add more |

What openMapper does by itself is off. The switches are under "Done automatically" in the
Objects and Splines tabs. Its other tools are in the bar at the top, under "More (openMapper)" and
in the openMapper menu. Its own layout: Extras, OMSI classic off.

## Not as in the original

- Tracks & Trips, Signal Rts and Chrono list what there is; editing opens openMapper's windows.
- Spline-Exp. writes the splines as a tile file has them, not in the original's own format.
- There is no Create Roadmap/Lightmap, Find Zero-Splines, Background Image, Convert to World
  Coordinates, Auto Rot. All, Wireframe or Boundingboxes.
- A copied object gets priority 0.
- Texts that are new here are in English, Russian and Chinese only.

openMapper 0.3.15 writes every object's priority (the Prior. tab) as 0 when it saves a tile. This
fork keeps them.
