# Shaper Origin and Estlcam for SolidCraft

Two [SolidCraft](https://github.com/tangency-labs/solidcraft) plugins that export flat parts for the
router. Not affiliated with Shaper Tools or Estlcam.

| Plugin | Package | File |
|---|---|---|
| Shaper Origin | `shaper-origin.zip` | SVG with cut types and depths |
| Estlcam DXF | `estlcam-dxf.zip` | DXF with cut type, tool and depth in the layer names |

## Install

1. In SolidCraft: **Preferences › Plugins › Install plugin…**, pick the `.zip`, approve it.
2. Export with **File › Export › Export Shaper Origin (.svg)…** or **Export Estlcam (.dxf)…**.

Both need SolidCraft 0.77.0 or later and ask for no folders and no permissions.

## Shaper Origin SVG

| Cut | Colour | `shaper:cutDepth` |
|---|---|---|
| Outline | black fill, black stroke | thickness + extra depth |
| Through holes | white fill, black stroke | thickness + extra depth |
| Pockets | grey fill | depth of the floor |
| On-line cuts (sketch curves) | grey stroke | the on-line depth |
| Guides (sketch curves) | blue stroke | none |
| Custom anchor | red right triangle | none |

Check cut types and depths on Origin or in Shaper Studio before cutting.

## Estlcam DXF

| Cut | Default layer |
|---|---|
| Outline | `Teil_1_18.00` |
| Through holes | `Loch_1_18.00` |
| Pockets | `Tasche_1_5.00` |
| Engraving (sketch curves) | `Gravur_1_1.00` |
| Guides (sketch curves) | `Hilfslinie` |

The names read type, tool number, depth in mm. Estlcam 12 can create its objects from layer names;
its help in the File › Open menu lists the words it knows. The words and the tool number are options
of the export. The scheme comes from a user forum, not from Estlcam's documentation: check types,
tools and depths in Estlcam before cutting.

The file is DXF R12 in mm with lines, arcs and circles only. The lower left corner is the zero point.

## How parts are read

- Circles and arcs are true arcs, taken from the body's own cylinders.
- Parts can sit anywhere in the design, turned, moved or placed several times.
- A pocket runs on over deeper pockets and holes it opens into, so a round bit leaves no corners.
- What can't be cut from the chosen side is named in the log, and in the SVG's `<desc>`.

## Limits

- Chamfers, fillets and other sloped surfaces are left out.
- Pointed hole bottoms are cut flat, down to where the hole's wall ends.
- Ellipses and free-form edges become short lines within the curve tolerance.
- Sketch splines are refused.
- Picked faces and sketch curves work with one body at a time.

## Build and test

Needs Rust, [wasm-tools](https://github.com/bytecodealliance/wasm-tools) and `solidcraft-cli`.

```sh
sh scripts/build.sh
cargo test
solidcraft-cli plugin test dist/shaper-origin --require-cases
solidcraft-cli plugin test dist/estlcam-dxf --require-cases
pip install ezdxf
python3 scripts/e2e.py path/to/solidcraft-cli
```

| File | What it does |
|---|---|
| `src/plugin.rs` | SolidCraft entry: options, reading the design |
| `src/geom.rs` | Mesh to outline, holes and pockets |
| `src/path.rs` | Polygons back to lines and arcs |
| `src/place.rs` | Component coordinates to world coordinates |
| `src/sketch.rs` | Sketch curves for on-line cuts and guides |
| `src/svg.rs` | The SVG file |
| `src/dxf.rs` | The DXF file |
| `packages/` | Manifest, icon and test cases of each plugin |
| `tests/designs/` | The designs the tests export |

MIT licensed. `wit/plugin.wit` comes from SolidCraft (MIT or Apache-2.0).
