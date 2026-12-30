#!/usr/bin/env python3
"""End-to-end test: installs the built packages into scratch folders, runs them on the test designs
with solidcraft-cli, and checks the SVG and the drawn cutters against values worked out by hand.

usage: scripts/e2e.py path/to/solidcraft-cli [folder to keep the SVG files in]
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

ROOT = Path(__file__).resolve().parent.parent
DESIGNS = ROOT / "tests/designs"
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


def export(name, design, options):
    """The parsed SVG, or the error text of a refused export."""
    with tempfile.TemporaryDirectory() as tmp:
        tmp = Path(tmp)
        script = [
            {"command": "plugin.install", "params": {"path": str(ROOT / "dist/shaper-origin.zip"), "approve": {}}},
            {"command": "file.export", "params": {"path": str(tmp / "out.svg"), "format": "shaper-origin.svg", "options": options}},
        ]
        (tmp / "script.json").write_text(json.dumps(script))
        run = subprocess.run(
            [CLI, "--plugins-dir", str(tmp / "plugins"), "run", str(tmp / "script.json"), "--in", str(DESIGNS / design), "--quiet"],
            capture_output=True, text=True, timeout=60,
        )
        if run.returncode:
            return run.stderr
        text = (tmp / "out.svg").read_text()
    if len(sys.argv) > 2:
        Path(sys.argv[2], f"{name}.svg").write_text(text)
    return ET.fromstring(text)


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


def face_floor(svg):
    # A pocket's floor on its own, for example to cut a matching recess elsewhere.
    [(depth, [(area, _, _)])] = cuts(svg, "pocket")
    assert depth == "4mm" and not cuts(svg, "outside") and not cuts(svg, "inside")
    near(area, 1600)


def face_edge(svg):
    # The long edge of the panel between its rounded corners, not the whole panel seen from there.
    [(depth, [(area, _, _)])] = cuts(svg, "outside")
    assert depth == "120mm" and svg.get("width") == "180mm"
    near(area, 180 * 18)


def face_raised(svg):
    # The pocket's floor round an island: the island leaves an opening.
    [(depth, [(outer, _, _)])] = cuts(svg, "outside")
    [(_, [(inner, _, _)])] = cuts(svg, "inside")
    assert depth == "12mm" and not cuts(svg, "pocket")
    near(outer, 6400)
    near(inner, 400)


def marked(svg):
    # The eight inside corners of the two crossing slots, each once although two depths share four.
    circles = cuts(svg, "guide")
    assert len(circles) == 8, len(circles)
    for depth, [(area, _, _)] in circles:
        assert depth is None
        near(area, 9 * PI)
    assert "6 mm cutter" in " ".join(d.text for d in svg.iter("{http://www.w3.org/2000/svg}desc"))
    assert svg.get("viewBox") == "0 0 200 120"


def commands(script, plugins, *args):
    """The replies to a command script, or the error text."""
    out = plugins / "out.json"
    run = subprocess.run(
        [CLI, "--plugins-dir", str(plugins / "plugins"), "run", "-", *args, "--quiet", "--results", "--json-out", str(out)],
        input=json.dumps(script), capture_output=True, text=True, timeout=60,
    )
    if run.returncode:
        return run.stderr
    replies = json.loads(out.read_text())
    return replies if isinstance(replies, list) else replies["results"]


def markers(name, design, options):
    """What the Cutter Check draws in a preview: its result, and every body's faces by name."""
    with tempfile.TemporaryDirectory() as tmp:
        tmp = Path(tmp)
        [plugin] = commands([{"command": "plugin.install", "params": {"path": str(ROOT / "dist/cutter-check.zip"), "approve": {}}}], tmp)
        run = {"path": str(tmp / "plugins" / plugin["id"]), "approval": plugin["approval"], "entry": "check", "params": options, "preview": True}
        steps, args = (design, []) if isinstance(design, list) else ([], ["--in", str(DESIGNS / design)])
        steps = [*steps, {"command": "plugin.run", "params": run}]
        replies = commands([*steps, {"command": "document.inspect", "params": {"timeline": False}}], tmp, *args)
        if isinstance(replies, str):
            return replies
        names = [b["name"] for b in replies[-1]["bodies"]]
        faces = commands([*steps, *({"command": "model.faces", "params": {"body": n}} for n in names)], tmp, *args)
    return replies[-2]["result"], dict(zip(names, (f["faces"] for f in faces[-len(names):])))


def cutters(found, diameter):
    """[(point on the axis, axis, points on the flat ends)] of the drawn cutters."""
    assert not isinstance(found, str), found
    out = []
    for name, faces in found[1].items():
        if name.startswith("Cutter check"):
            [c] = [f["cylinder"] for f in faces if f.get("cylinder")]
            near(c["radius"], diameter / 2)
            out.append((c["origin"], c["axis"], [f["point"] for f in faces if f.get("plane_normal")]))
    return out


def check_corners(found):
    # At the eight corners of the crossing slots, from each slot's own floor to 10 mm above the top.
    spots = {(round(o[0], 4), round(o[1], 4)): sorted(round(e[2], 4) for e in ends) for o, _, ends in cutters(found, 6)}
    shallow, deep = [13, 28], [8, 28]
    assert spots == {
        (60, 50): shallow, (60, 70): shallow, (160, 50): shallow, (160, 70): shallow,
        (100, 20): deep, (100, 100): deep, (120, 20): deep, (120, 100): deep,
    }, spots
    assert found[0]["text"].startswith("The 6 mm cutter does not reach 8 places.")


def check_moved(found):
    # In both the part and its turned copy, each on the axis of a hole that is too small.
    holes = [f["cylinder"] for name, faces in found[1].items() if name.startswith("Side") for f in faces if f.get("cylinder")]
    drawn = cutters(found, 9)
    assert {p["body"] for p in found[0]["places"]} == {"Side", "Side (Side:2)"}
    assert len(drawn) == len(found[0]["places"])
    for origin, axis, _ in drawn:
        def on(h):
            d = [a - b for a, b in zip(origin, h["origin"])]
            return h["radius"] < 4.5 and math.hypot(*cross(d, h["axis"])) < 1e-3 and math.hypot(*cross(axis, h["axis"])) < 1e-6
        assert any(map(on, holes)), origin


def cross(a, b):
    return [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]


def check_none(found):
    assert not cutters(found, 8) and found[0]["text"] == "The 8 mm cutter reaches everything."


def check_many(found):
    # Too much for the line in the dialog, and more places than are drawn.
    assert len(cutters(found, 10)) == 100 and len(found[0]["places"]) == 120


def holes(n):
    """A plate with this many blind holes of 8 mm."""
    plate = {"command": "solid.box", "params": {"length": 300, "width": 300, "height": 18, "body_name": "Plate"}}
    return [plate] + [
        {"command": "solid.cylinder", "params": {"radius": 4, "height": 10, "base": [15 + 20 * (i % 14), 15 + 20 * (i // 14), 10], "operation": "cut"}}
        for i in range(n)
    ]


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
    up = lambda z: lambda f: f["plane_normal"][2] > 0.9 and abs(f["point"][2] - z) < 1e-6
    top = top_face("panel.sc", "Panel", up(18))
    deep = top_face("panel.sc", "Panel", up(8))
    edge = top_face("panel.sc", "Panel", lambda f: f["plane_normal"][1] < -0.9 and abs(f["point"][1]) < 1e-6)
    ring = top_face("counterbore.sc", "Plate", up(12))
    round_wall = [{"type": "face", "body": "Panel", "index": 10, "point": [40, 90, 9]}]
    cases = [
        ("panel", "panel.sc", {}, panel),
        ("separate", "panel.sc", {"extend_pockets": False}, separate),
        ("sketches", "panel.sc", {"online": [curve(ENGRAVE, "l1")], "online_depth": 2.5, "guides": [curve(MARKS, "c1")],
                                  "anchor": "lower_left", "through_extra": 0.5}, sketches),
        ("one-curve", "panel.sc", {"online": [curve(ENGRAVE, "l1")], "whole_sketch": False}, one_curve),
        ("lower-top", "panel.sc", {"face": floor, "scope": "part"}, lower_top),
        ("underside", "panel.sc", {"side": "-Z"}, underside),
        ("moved", "side.sc", {}, moved),
        ("moved-face", "side.sc", {"face": side}, moved_face),
        ("face-top", "panel.sc", {"face": top}, panel),
        ("face-floor", "panel.sc", {"face": deep, "outline_cut": "pocket", "outline_depth": 4}, face_floor),
        ("face-edge", "panel.sc", {"face": edge}, face_edge),
        ("face-raised", "counterbore.sc", {"face": ring}, face_raised),
        ("cutter-mark", "panel.sc", {"cutter": 6, "cutter_check": "mark"}, marked),
        ("cutter-stop", "panel.sc", {"cutter": 6}, refused("sharp inside corner", "3 mm")),
        ("cutter-wide", "panel.sc", {"cutter": 25}, refused("20 mm across", "only 20 mm between")),
        ("cutter-fits", "side.sc", {"cutter": 8}, moved),
        ("cutter-hole", "side.sc", {"cutter": 9}, refused("8 mm across", "Side (Side:2)")),
        ("cutter-gap", "side.sc", {"cutter": 6, "gap": 5}, refused("gap between the parts")),
        ("check-corners", "panel.sc", {"cutter": 6}, check_corners),
        ("check-moved", "side.sc", {"cutter": 9}, check_moved),
        ("check-none", "side.sc", {"cutter": 8}, check_none),
        ("check-many", holes(120), {"cutter": 10}, check_many),
        ("check-zero", "panel.sc", {"cutter": 0}, refused("at least 0.1")),
        ("face-round", "panel.sc", {"face": round_wall}, refused("flat face")),
        ("blind-side", "side.sc", {"bodies": ["Side"], "side": "+Y"}, blind_side),
        ("free-form", "ellipse.sc", {}, free_form),
        ("counterbore", "counterbore.sc", {}, counterbore),
        ("spline", "panel.sc", {"online": [curve(WAVE, "s1")]}, refused("spline")),
        ("two-bodies", "side.sc", {"online": [curve(1, "l1")]}, refused("one body")),
        ("no-body", "panel.sc", {"bodies": ["Nope"]}, refused("no body Nope")),
    ]
    failed = 0
    with ThreadPoolExecutor(4) as pool:
        for (name, _, _, check), result in zip(cases, pool.map(lambda c: (markers if c[0].startswith("check") else export)(*c[:3]), cases)):
            try:
                check(result)
                print("pass ", name)
            except Exception as e:
                failed += 1
                print("FAIL ", name, repr(e)[:600])
    sys.exit(f"{failed} failed" if failed else 0)


main()
