# openMapper, OMSI classic

A fork of [openMapper](https://github.com/openOMSI-org/openMapper) 0.3.15 (December 2026) with a
second layout: tabs, mouse and keys as in OMSI 2's own editor. It is AGPL-3.0 like openMapper;
whoever gets the program from you must be able to get this source too.

Start `openmapper.exe`. It has its own settings (`%USERPROFILE%\.openomsi\openmapper-classic.json`,
at the first start a copy of openMapper's), so an openMapper installed beside it stays as it is.
Updates are off: openMapper's own releases have no OMSI classic.

## Editing the maps in the OMSI 2 folder

As it comes, a map of OMSI 2 is saved as a copy in `%USERPROFILE%\.openomsi\content\maps` and the
original stays untouched. Switch on **Edit maps directly in the OMSI 2 folder** (on the start screen
under the list of maps, or in the Extras menu) to open and save the maps in OMSI 2 itself. It counts
from the next map you open.

- If there is a copy of the map already, you are asked which to open. Choosing the original moves the
  copy to `content\openMapper\bin\maps`; what you changed in the copy is not put into the original.
- What a save replaces is kept in `OMSI 2\openMapper\backups` (the last 10 saves of each map), and
  the map's history, from how it was when you first opened it there, in `OMSI 2\openMapper\history`.
- Objects and roads made or changed for the map lie in the content folder. A save copies those the map
  uses into OMSI 2, but never over a file OMSI 2 has of its own.
- Do not have the map open in OMSI 2 or its editor while you save it here.

## The everyday things

| What | How |
| --- | --- |
| Select | Click. In the Objects tab only objects are taken, in Splines only splines |
| Turn the view / zoom | Right button / Shift + right button (switch: Extras, Alt. View Control) |
| Let go of the selection | Click the ground, or Esc. The type stays the current one |
| Clone an object | Click it, `N` while it is selected, move the mouse, click: same turn, height over the surface, texts, links, priority and what hangs on it |
| New one of the current type | Let go of the selection, `N`, move the mouse, click: nothing is taken from the object clicked before |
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

- A track belongs to one trip and has its name. New Trip: click the stops, the track is found by
  itself. New Track: click the paths one after the other, then add the stops; the trip is made with it.
- New trips are saved as type 1 (`[station]`, driving their own track), as OMSI 2's editor makes
  them. Trips that are type 2 (`[station_typ2]`, by the station links) stay so. A new trip is only
  type 2 for as long as no way is found for it.
- Type 1 trips made elsewhere are edited like those made here. They keep their track; the way is
  only found anew between stops where it no longer serves. "Mend the way" repairs one that breaks.
- Trips that share a track: before the first edit of its way you are asked whether to edit it for
  all of them or to make a copy for this trip, under a new name.
- The time under Estimated is reckoned along the trip's way: speed limits, bends, stops and traffic
  lights. Top speed, time at a stop and other traffic are set beside it.
- A trip's stops and track are edited in the panel on the right (Tracks & Trips): click the trip in
  the list. The window (Edit Timetable..., or "Times and tours…" there) is for lines, tours, times
  and vehicles.
- `Trip is saved as` in the trip's panel chooses type 1 or type 2; tick `New trips too` to have every
  new trip start with it (type 1 unless changed).
- Drag a trip's stops (by the dots or the name) to put them in another order.
- "Show at the stops" above the list has two switches, for the list and the map: **Passengers** (how
  many wait and get off; "boarding only", "alighting only") and **Other routes** (the other lines
  that call there). While picking stops, a click on a label takes that very stop, also where
  several stop objects lie on one spot.
- Below a trip's stops there are three buttons to change its route on the map; what a click does is
  written beside the cursor.
  - **Waypoint**: click any lane, the bus goes over it. Nothing has to be chosen first; the rest of
    the route stays. On a trip whose way is still found by itself the lane stays marked yellow;
    click it again to take the waypoint out.
  - **Remove paths**: click a blue path, it is taken out. For a long stretch click its first path,
    then the last one with Shift held. "Join up" fills the gap with the shortest way across.
  - **Edit after a path**: click a path of the way (blue): it turns orange, and everything before it
    stays. Then click the lane the bus is to take next, and on from there. A path in the list can be
    clicked instead. "Before the start" leads the way in from further back.
- Before you click, green shows what is new, red what is left out, and the cursor by how much the
  route gets longer or shorter. If the old way was a detour (over 30 m longer up to the next stop),
  it is left out; "Keep detours after it" prevents that. Ctrl+Z undoes a click.
- A click takes one path, the one drawn white under the cursor, with its number beside it. Where
  several lie on each other the panel lists the others.
- Signal Rts and Chrono list what there is; editing opens openMapper's windows.
- Spline-Exp. writes the splines as a tile file has them, not in the original's own format.
- **Create Roadmap** (Tile) draws the pictures OMSI's editor draws, by the same rules: one for each
  tile and `whole.roadmap.bmp`, in the map's `texture\map`. It draws the map as it stands in the
  editor, saved or not, and every tile of it (OMSI leaves the roads and trees out where a tile is not
  loaded). A tree the map gives no size gets the middle of its type's sizes; OMSI rolls dice. Only on
  Windows.
- There is no Create Lightmap, Find Zero-Splines, Background Image, Convert to World
  Coordinates, Auto Rot. All, Wireframe or Boundingboxes.
- An object copied with Ctrl+C gets priority 0; a clone made with `N` keeps it.
- With Random on, `N` takes any type of the folder, also while an object is selected.
- Texts that are new here are in English, Russian and Chinese only.

openMapper 0.3.15 writes every object's priority (the Prior. tab) as 0 when it saves a tile. This
fork keeps them.
