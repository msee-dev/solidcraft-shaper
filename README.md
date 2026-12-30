# Shaper Origin for SolidCraft

A [SolidCraft](https://github.com/tangency-labs/solidcraft) plugin that exports flat parts as SVG
cut files for the Shaper Origin, and shows on the part where a cutter does not fit. Not affiliated
with Shaper Tools.

## Install

1. In SolidCraft: **Preferences › Plugins › Install plugin…**, pick `shaper-origin.zip`.
2. Choose the folder the SVG files go to and approve it. The plugin reaches no other folder.

Needs SolidCraft 0.77.0 or later. If you installed the separate Cutter Check plugin (0.4.0), remove
it: it is part of this one now.

## Use

Open **Shaper Origin** in the Model tab's **Plugins** group, or **Export for Shaper Origin (.svg)…**
in the File menu. **Export SVG** writes the file into the approved folder, named after the design
unless **File name** says otherwise. A file that is already there is kept unless **Replace existing
file** is on. The design itself never changes.

### One face of a body

Select the flat face, open the dialog, and check that **Face** holds it. The file gets the face's
own outline, with the holes and pockets that open into it at their real depths. **Outline** and
**Outline depth** set how Origin cuts the outline, by default outside and through the whole body.
**With a picked face › Whole part** exports the whole part from that side instead.

### Cutter check

Enter a **Cutter diameter** to find what that cutter can't reach: sharp inside corners, inside radii
smaller than the cutter's, holes smaller than the cutter, and walls closer together than the cutter
is wide. Outlines are checked from outside, holes and pockets from inside; on-line cuts are not
checked.

- **On the part.** With **Preview** on, a red cutter stands in the 3D view at each of these places,
  down to the depth of the cut. At most 100 are drawn. The line under the diameter lists what was
  found, for parts of up to 60 faces.
- **In the file.** **Export with places left over** either stops the export and lists the places, or
  exports with a blue guide circle, as wide as the cutter, at each of them.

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
- One file holds up to 1 MiB, the most SolidCraft writes for a plugin.
- Picked faces and sketch curves work with one body at a time.

Check cut types and depths on Origin or in Shaper Studio before cutting.

## Build and test

Needs Rust, [wasm-tools](https://github.com/bytecodealliance/wasm-tools) and `solidcraft-cli`.

```sh
sh scripts/build.sh
cargo test
solidcraft-cli plugin test dist/shaper-origin --require-cases
python3 scripts/e2e.py path/to/solidcraft-cli
```

| File | What it does |
|---|---|
| `src/plugin.rs` | The dialog's entry: preview, cutter check, writing the file |
| `src/host.rs` | Options, reading the design |
| `src/geom.rs` | Mesh to outline, holes and pockets |
| `src/check.rs` | What a cutter can't reach |
| `src/path.rs` | Polygons back to lines and arcs |
| `src/place.rs` | Component coordinates to world coordinates |
| `src/sketch.rs` | Sketch curves for on-line cuts and guides |
| `src/svg.rs` | The SVG file |

MIT licensed. `wit/plugin.wit` comes from SolidCraft (MIT or Apache-2.0).
