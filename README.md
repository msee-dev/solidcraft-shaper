# Shaper Origin for SolidCraft

Two [SolidCraft](https://github.com/tangency-labs/solidcraft) plugins for the Shaper Origin. Not
affiliated with Shaper Tools.

| Package | What it does |
|---|---|
| `shaper-origin.zip` | Exports flat parts as SVG cut files |
| `cutter-check.zip` | Shows on the part, in the 3D view, where a cutter does not fit |

They are two packages because SolidCraft allows one kind of entry per plugin, and only a command
can draw in the 3D view.

## Install

1. In SolidCraft: **Preferences › Plugins › Install plugin…**, pick `shaper-origin.zip`, approve it.
   Do the same with `cutter-check.zip`.
2. Export with **File › Export › Export Shaper Origin (.svg)…**.

### One face of a body

Select the flat face, open the export, and check that **Face** holds it. The file gets the face's
own outline, with the holes and pockets that open into it at their real depths. **Outline** and
**Outline depth** set how Origin cuts the outline, by default outside and through the whole body.
**With a picked face › Whole part** exports the whole part from that side instead.

### Cutter check on the part

Open **Cutter Check** in the Model tab's **Plugins** group and enter the **Cutter diameter**. With
**Preview** on, a red cutter stands at each place it can't reach, down to the depth of the cut, and
follows every change of the fields. The line under the diameter counts the places. Parts with more
than 60 faces get the markers without that list; **Run** writes it to the messages. At most 100
cutters are drawn. Nothing is added to the design, neither by **Run** nor by **Cancel**.

### Cutter check in the export

Enter a **Cutter diameter** to find what that cutter can't reach: sharp inside corners, inside radii
smaller than the cutter's, holes smaller than the cutter, and walls closer together than the cutter
is wide. Outlines are checked from outside, holes and pockets from inside; on-line cuts are not
checked. **Cutter check** then either stops the export and lists the places, or exports the file
with a blue guide circle, as wide as the cutter, at each of them.

Needs SolidCraft 0.77.0 or later. The plugins ask for no folders and no permissions.

## What it writes

| Cut | Colour | `shaper:cutDepth` |
|---|---|---|
| Outline | black fill, black stroke | thickness + extra depth |
| Through holes | white fill, black stroke | thickness + extra depth |
| Pockets | grey fill | depth of the floor |
| On-line cuts (sketch curves) | grey stroke | the on-line depth |
| Guides (sketch curves) | blue stroke | none |
| Custom anchor | red right triangle | none |

- Circles and arcs are true SVG arcs, taken from the body's own cylinders.
- Parts can sit anywhere in the design, turned, moved or placed several times.
- A pocket runs on over deeper pockets and holes it opens into, so a round bit leaves no corners.
- What can't be cut from the chosen side is named in the file's `<desc>`. SolidCraft does not show it after the export.

## Limits

- Chamfers, fillets and other sloped surfaces are left out.
- Pointed hole bottoms are cut flat, down to where the hole's wall ends.
- Ellipses and free-form edges become short lines within the curve tolerance.
- Sketch splines are refused for on-line cuts and guides.
- Only flat faces can be picked; one face continuing another in the same plane is exported with it.
- Picked faces and sketch curves work with one body at a time.

Check cut types and depths on Origin or in Shaper Studio before cutting.

## Build and test

Needs Rust, [wasm-tools](https://github.com/bytecodealliance/wasm-tools) and `solidcraft-cli`.

```sh
sh scripts/build.sh
cargo test
solidcraft-cli plugin test dist/shaper-origin --require-cases
solidcraft-cli plugin test dist/cutter-check --require-cases
python3 scripts/e2e.py path/to/solidcraft-cli
```

| File | What it does |
|---|---|
| `packages/` | Manifest, icon and test cases of each plugin |
| `src/host.rs` | What both plugins share: options, reading the design |
| `src/exporter.rs` | The exporter plugin |
| `src/preview.rs` | The Cutter Check plugin (cargo feature `cutter-check`) |
| `src/geom.rs` | Mesh to outline, holes and pockets |
| `src/check.rs` | What a cutter can't reach |
| `src/path.rs` | Polygons back to lines and arcs |
| `src/place.rs` | Component coordinates to world coordinates |
| `src/sketch.rs` | Sketch curves for on-line cuts and guides |
| `src/svg.rs` | The SVG file |

MIT licensed. `wit/plugin.wit` comes from SolidCraft (MIT or Apache-2.0).
