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
  lights, times a pace (0.76: between how you drive and how AI buses do), and at each stop some
  seconds and some more for each who boards. The settings beside it are kept.
- **Try new times...** (at the top of the timetable window) shows what the trips of a trip, a line or
  the whole map would take, beside the times the map has, with your own pace and an AI bus's. It
  warns of departures a bus would be late for, suggests a stop to wait at where you would be more
  than 6 minutes early, and counts the buses a line needs. Nothing changes until you click Apply,
  which writes the trips ticked in one step to undo. Trips by station links (type 2) are left out
  and listed.
- A trip's stops and track are edited in the panel on the right (Tracks & Trips): click the trip in
  the list. The window (Edit Timetable..., or "Times and tours…" there) is for lines, tours, times
  and vehicles.
- The trip's panel has two pages, **Stops** and **Track**. Each has its buttons at the top, where they
  stay, and a list below them that scrolls by itself. Going to the other page ends what clicks on the
  map did. The destination sign, line, what it drives on and the type are folded under "Sign, line,
  type".
- `Trip is saved as` (under "Sign, line, type") chooses type 1 or type 2; tick `New trips too` to have every
  new trip start with it (type 1 unless changed).
- Drag a trip's stops (by the dots or the name) to put them in another order.
- The Stops page has one line for each stop; rest the mouse on a name to read its passengers and other
  lines. "Show at the stops" above the list writes them out under every stop and on the map, off
  until you tick it: **Passengers** (how many wait and get off; "boarding only", "alighting only")
  and **Other routes** (the other lines that call there). Where several stop objects lie on one spot, the one of the trip's own line is
  on top while you pick stops, with its number, and the others are folded into "+16 more": click
  that to see them all, and one of them to take it. A click on the stop itself takes the line's own;
  if the line has none there, the list opens instead.
- At the top of the Track page there are four buttons to change the route on the map; what a click does
  is written beside the cursor.
  - **Waypoint**: click any lane, the bus drives exactly that one, and takes the shortest way allowed
    from the stop before to it and from it to the next stop. Only the piece between these two stops
    changes. Several waypoints between the same stops are passed in the order of the way. They stay
    marked yellow, also after saving (`openMapper waypoints.json` in the map's TTData; OMSI does not
    read it), and are listed under their stop on the Stops page. Click one again, or its bin in the list, to take it
    out: with the last one gone the trip has its old track back.
    A way against a lane's direction, or over lanes that do not join, is not driven: the panel says
    which path is in the way, with a button to look at it.
  - **Remove paths**: click a blue path, it is taken out. For a long stretch click its first path,
    then the last one with Shift held. "Join up" fills the gap with the shortest way across.
  - **Edit after a path**: click a path of the way (blue): it turns orange, and everything before it
    stays. Then click the lane the bus is to take next, and on from there. A path in the list can be
    clicked instead. "Before the start" leads the way in from further back.
  - **Straighten**: click the blue route anywhere between two stops, or choose the two stops in the
    panel: shows the shortest way allowed between them and the metres saved. It is made only when you
    confirm it.
- The list of the track's paths has the stops between them; "Go to stop…" above it jumps to one.
- **Detours...** lists where the map's trips drive further than the shortest way allowed. A detour can
  be right; the list changes nothing, a click goes there.
- Before you click, green shows what is new, red what is left out, and the cursor by how much the
  route gets longer or shorter. With "Edit after a path", an old way that was a detour (over 30 m
  longer up to the next stop) is left out; "Keep detours after it" prevents that. Ctrl+Z undoes a
  click.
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
