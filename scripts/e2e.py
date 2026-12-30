#!/usr/bin/env python3
"""End-to-end test: installs the built packages into a scratch folder, exports the test designs with
solidcraft-cli and checks the files against areas and lengths worked out by hand.

Needs ezdxf (pip install ezdxf), which reads the DXF files independently of this project.

usage: scripts/e2e.py path/to/solidcraft-cli [folder to keep the exported files in]
"""

import json
import math
import re
import subprocess
import sys
import tempfile
import xml.etree.ElementTree as ET
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import ezdxf

DESIGNS = Path(__file__).resolve().parent.parent / "tests/designs"
ROOT = Path(__file__).resolve().parent.parent
SHAPER = "{http://www.shapertools.com/namespaces/shaper}"
CLI = str(Path(sys.argv[1]).resolve())


def subpaths(d):
    """[(area, length, number of arcs)] of a path of M, L, A and Z, arcs measured exactly."""
    out = []
    for sub in re.findall(r"M[^M]+", d):
        area = length = arcs = 0
        start = at = None
        for op, args in re.findall(r"([MLAZ])([^MLAZ]*)", sub):
            v = [float(x) for x in args.split()]
            if op == "M":
                start = at = v
                continue
            to = start if op == "Z" else v[-2:]
            chord = math.dist(at, to)
            area += (at[0] * to[1] - to[0] * at[1]) / 2
            if op == "A":
                r, sweep = v[0], v[4]
                assert v[3] == 0, "large arcs are never written"
                angle = 2 * math.asin(min(1, chord / 2 / r))
                area += (1 if sweep else -1) * r * r * (angle - math.sin(angle)) / 2
                length += r * angle
                arcs += 1
            else:
                length += chord
            at = to
        out.append((abs(area), length, arcs))
    return out


def export(name, design, options, plugin="shaper-origin", kind="svg"):
    """The parsed SVG or DXF, or the error text of a refused export."""
    with tempfile.TemporaryDirectory() as tmp:
        tmp = Path(tmp)
        script = [
            {"command": "plugin.install", "params": {"path": str(ROOT / f"dist/{plugin}.zip"), "approve": {}}},
            {"command": "file.export", "params": {"path": str(tmp / f"out.{kind}"), "format": f"{plugin}.{kind}", "options": options}},
        ]
        (tmp / "script.json").write_text(json.dumps(script))
        run = subprocess.run(
            [CLI, "--plugins-dir", str(tmp / "plugins"), "run", str(tmp / "script.json"), "--in", str(DESIGNS / design), "--quiet"],
            capture_output=True, text=True, timeout=60,
        )
        if run.returncode:
            return run.stderr
        out = tmp / f"out.{kind}"
        if len(sys.argv) > 2:
            Path(sys.argv[2], f"{name}.{kind}").write_bytes(out.read_bytes())
        return ezdxf.readfile(out) if kind == "dxf" else ET.fromstring(out.read_text())


def cuts(svg, kind):
    assert not isinstance(svg, str), svg
    return [
        (p.get(SHAPER + "cutDepth"), subpaths(p.get("d")))
        for p in svg.iter("{http://www.w3.org/2000/svg}path")
        if p.get(SHAPER + "cutType") == kind
    ]


def near(a, b, tol=0.01):
    assert abs(a - b) <= tol, f"{a} is not {b}"


def curve(sketch, id):
    return {"type": "external_sketch_curve", "sketch": sketch, "id": id}


PI = math.pi
ENGRAVE, MARKS, WAVE = 11, 12, 13


def panel(svg):
    [(depth, [(area, _, arcs)])] = cuts(svg, "outside")
    assert (depth, arcs) == ("18mm", 4)
    near(area, 200 * 120 - (4 - PI) * 100)
    [(depth, [(area, _, arcs)])] = cuts(svg, "inside")
    assert (depth, arcs) == ("18mm", 2)
    near(area, 100 * PI)
    shallow, deep, cup = cuts(svg, "pocket")
    # The shallow slot runs on over the deep one: one cross, not two separate ends.
    assert (shallow[0], deep[0], cup[0]) == ("5mm", "10mm", "12mm")
    assert len(shallow[1]) == 1
    near(shallow[1][0][0], 100 * 20 + 20 * 80 - 20 * 20)
    near(deep[1][0][0], 20 * 80)
    near(cup[1][0][0], 225 * PI)
    assert svg.get("width") == "200mm" and svg.get("viewBox") == "0 0 200 120"


def separate(svg):
    pockets = cuts(svg, "pocket")
    assert [d for d, _ in pockets] == ["5mm", "5mm", "10mm", "12mm"]
    near(pockets[0][1][0][0], 40 * 20)


def sketches(svg):
    [(depth, [(_, length, arcs)])] = cuts(svg, "online")
    assert depth == "2.5mm" and arcs >= 1, (depth, arcs)
    near(length, 30 + 10 * PI)
    [(depth, [(area, _, _)])] = cuts(svg, "guide")
    assert depth is None
    near(area, 49 * PI)
    [anchor] = svg.iter("{http://www.w3.org/2000/svg}polygon")
    assert anchor.get("points") == "0,120 5,120 0,110" and anchor.get("fill") == "#FF0000"
    assert cuts(svg, "outside")[0][0] == "18.5mm"


def one_curve(svg):
    [(_, [(_, length, _)])] = cuts(svg, "online")
    near(length, 30)


def lower_top(svg):
    # Seen from the shallow pocket's floor: the stock is 13 mm and the deep slot 5 mm deep.
    assert cuts(svg, "outside")[0][0] == "13mm"
    assert [d for d, _ in cuts(svg, "pocket")] == ["5mm", "7mm"]


def underside(svg):
    assert cuts(svg, "pocket") == [] and len(cuts(svg, "inside")) == 1


def moved(svg):
    # Turned upright, moved and placed twice; each copy keeps its size and its blind hole.
    assert len(cuts(svg, "outside")) == 2 and svg.get("width") == "210mm"
    for _, [(area, _, _)] in cuts(svg, "outside"):
        near(area, 6000)
    pockets = cuts(svg, "pocket")
    assert [(d, p[0][2]) for d, p in pockets] == [("12mm", 2)] * 2, pockets
    near(pockets[0][1][0][0], 16 * PI)


def blind_side(svg):
    # From the wrong side the blind hole can't be cut, which the file has to say.
    [part] = [g for g in svg.iter("{http://www.w3.org/2000/svg}g")]
    assert not cuts(svg, "pocket")
    assert "underside" in " ".join(d.text for d in part.iter("{http://www.w3.org/2000/svg}desc"))


def moved_face(svg):
    assert cuts(svg, "outside")[0][0] == "18mm" and cuts(svg, "pocket")[0][0] == "12mm"


def free_form(svg):
    # An elliptic plate of 60 x 30 mm with a chamfered upper edge: no arcs, still one outline.
    [(_, [(area, _, arcs)])] = cuts(svg, "outside")
    assert arcs == 0
    near(area, PI * 30 * 15, 3)
    assert "sloped" in " ".join(d.text for d in svg.iter("{http://www.w3.org/2000/svg}desc"))


def counterbore(svg):
    # A counterbored through hole on a boss, and an island left standing in a pocket.
    assert [d for d, _ in cuts(svg, "pocket")] == ["6mm", "8mm"]
    ring, bore = (p for _, p in cuts(svg, "pocket"))
    assert len(ring) == 2, ring
    near(ring[0][0] - ring[1][0], 80 * 80 - 20 * 20)
    near(bore[0][0], 81 * PI)
    near(cuts(svg, "inside")[0][1][0][0], 25 * PI)


def contours(doc):
    """{layer: [(area, closed)]}, each layer's lines and arcs joined at their ends."""
    assert not isinstance(doc, str), doc
    assert not doc.audit().has_issues, doc.audit().errors
    out, loose = {}, {}
    for e in doc.modelspace():
        layer = e.dxf.layer
        assert doc.layers.has_entry(layer)
        if e.dxftype() == "CIRCLE":
            out.setdefault(layer, []).append((PI * e.dxf.radius**2, True))
        elif e.dxftype() == "ARC":
            sweep = math.radians((e.dxf.end_angle - e.dxf.start_angle) % 360)
            bulge = e.dxf.radius**2 * (sweep - math.sin(sweep)) / 2
            loose.setdefault(layer, []).append((e.start_point, e.end_point, bulge))
        else:
            assert e.dxftype() == "LINE"
            loose.setdefault(layer, []).append((e.dxf.start, e.dxf.end, 0))
    for layer, segments in loose.items():
        while segments:
            start, at, area = segments.pop(0)
            area += (start.x * at.y - at.x * start.y) / 2
            while True:
                i = next((i for i, s in enumerate(segments) if min(s[0].distance(at), s[1].distance(at)) < 1e-4), None)
                if i is None:
                    break
                a, b, bulge = segments.pop(i)
                if a.distance(at) >= 1e-4:
                    a, b, bulge = b, a, -bulge
                area += (a.x * b.y - b.x * a.y) / 2 + bulge
                at = b
            out.setdefault(layer, []).append((abs(area), at.distance(start) < 1e-4))
    return out


def dxf_panel(doc):
    found = contours(doc)
    assert set(found) == {"Teil_2_18.30", "Loch_2_18.30", "Tasche_2_5.00", "Tasche_2_10.00", "Tasche_2_12.00", "Gravur_2_1.00", "Hilfslinie"}
    wanted = {"Teil_2_18.30": 24000 - (4 - PI) * 100, "Loch_2_18.30": 100 * PI, "Tasche_2_5.00": 3200, "Tasche_2_10.00": 1600,
              "Tasche_2_12.00": 225 * PI, "Hilfslinie": 49 * PI}
    for layer, area in wanted.items():
        [(got, closed)] = found[layer]
        assert closed, layer
        near(got, area)
    assert [closed for _, closed in found["Gravur_2_1.00"]] == [False]
    # Right way up and at the zero point: the hole is where the model has it.
    [hole] = doc.modelspace().query('CIRCLE[layer=="Loch_2_18.30"]')
    assert hole.dxf.center.isclose((30, 90, 0), abs_tol=1e-5), hole.dxf.center


def dxf_moved(doc):
    found = contours(doc)
    assert [closed for _, closed in found["Teil_1_18.00"]] == [True, True]
    assert len(found["Tasche_1_12.00"]) == 2


def dxf_counterbore(doc):
    found = contours(doc)
    assert sorted(round(a) for a, _ in found["Outline_1_18.00"]) == [14000]
    assert sorted(round(a) for a, _ in found["Tasche_1_6.00"]) == [400, 6400]


def refused(*words):
    def check(error):
        assert isinstance(error, str) and all(w in error for w in words), error
    return check


def top_face(design, body, wanted):
    """The pick of the flat face of `body` with this normal, the highest or the one at `height`."""
    out = subprocess.run([CLI, "run", "-", "--in", str(DESIGNS / design), "--results"], capture_output=True, text=True, timeout=60,
                         input=json.dumps([{"command": "model.faces", "params": {"body": body}}]))
    faces = [f for f in json.loads(out.stdout)[0]["faces"] if f["plane_normal"] and wanted(f)]
    return [{"type": "face", "body": body, "index": faces[0]["index"], "point": faces[0]["point"]}]


def main():
    floor = top_face("panel.sc", "Panel", lambda f: f["plane_normal"][2] > 0.9 and abs(f["point"][2] - 13) < 1e-6)
    side = top_face("side.sc", "Side", lambda f: f["plane_normal"][1] < -0.9)
    cases = [
        ("panel", "panel.sc", {}, panel),
        ("separate", "panel.sc", {"extend_pockets": False}, separate),
        ("sketches", "panel.sc", {"online": [curve(ENGRAVE, "l1")], "online_depth": 2.5, "guides": [curve(MARKS, "c1")],
                                  "anchor": "lower_left", "through_extra": 0.5}, sketches),
        ("one-curve", "panel.sc", {"online": [curve(ENGRAVE, "l1")], "whole_sketch": False}, one_curve),
        ("lower-top", "panel.sc", {"face": floor}, lower_top),
        ("underside", "panel.sc", {"side": "-Z"}, underside),
        ("moved", "side.sc", {}, moved),
        ("moved-face", "side.sc", {"face": side}, moved_face),
        ("blind-side", "side.sc", {"bodies": ["Side"], "side": "+Y"}, blind_side),
        ("free-form", "ellipse.sc", {}, free_form),
        ("counterbore", "counterbore.sc", {}, counterbore),
        ("spline", "panel.sc", {"online": [curve(WAVE, "s1")]}, refused("spline")),
        ("two-bodies", "side.sc", {"online": [curve(1, "l1")]}, refused("one body")),
        ("no-body", "panel.sc", {"bodies": ["Nope"]}, refused("no body Nope")),
        ("dxf-panel", "panel.sc", {"tool": 2, "through_extra": 0.3, "online": [curve(ENGRAVE, "l1")], "guides": [curve(MARKS, "c1")]}, dxf_panel),
        ("dxf-moved", "side.sc", {}, dxf_moved),
        ("dxf-counterbore", "counterbore.sc", {"layer_part": "Outline"}, dxf_counterbore),
    ]
    def run(case):
        name, design, options, _ = case
        return export(name, design, options, "estlcam-dxf", "dxf") if name.startswith("dxf") else export(name, design, options)

    failed = 0
    with ThreadPoolExecutor(4) as pool:
        for (name, _, _, check), result in zip(cases, pool.map(run, cases)):
            try:
                check(result)
                print("pass ", name)
            except Exception as e:
                failed += 1
                print("FAIL ", name, repr(e)[:600])
    sys.exit(f"{failed} failed" if failed else 0)


main()
