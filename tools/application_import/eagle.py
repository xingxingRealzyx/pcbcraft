"""EAGLE XML topology, package frames and copper primitives. No library activation."""

import math
import re
from xml.etree import ElementTree as ET

from .common import draft_for, origin, read, require, write_packet

# No custom DTDs, external entity lookups, XML Includes or document-provided parser options.
EAGLE_DTD = re.compile(r'<!DOCTYPE\s+eagle\s+SYSTEM\s+["\']eagle\.dtd["\']\s*>')


def parse(data, kind):
    xml = EAGLE_DTD.sub("", data.decode("utf-8-sig"), count=1)
    require(not re.search(r"<!\s*(?:DOCTYPE|ENTITY)", xml, re.IGNORECASE), "custom XML declaration refused")
    root = ET.fromstring(xml)
    doc = root.find("drawing/" + kind)
    require(root.tag == "eagle" and doc is not None, f"expected EAGLE XML {kind}")
    require(sum(1 for _ in doc.iter()) <= 500000, "design too large")
    require(
        doc.find("modules/module") is None and doc.find(".//moduleinst") is None,
        "hierarchical module instancing requires flattening in the originating CAD",
    )
    return doc


def attr(node, key):
    value = node.get(key, "")
    require(bool(value.strip()) and len(value) <= 256, f"{node.tag} missing or oversized {key}")
    return value


def number(raw):
    value = float(raw)
    require(math.isfinite(value) and abs(value) <= 1e6, f"invalid dimension {raw}")
    return value


def positive(node, key):
    v = number(attr(node, key))
    require(v > 0, f"{node.tag} invalid {key}")
    return v


def xy(node, suffix=""):
    return [number(attr(node, c + suffix)) for c in "xy"]


def delta(a, b):
    return [round(v - u, 8) for v, u in zip(a, b)]


def rotation(node):
    raw = node.get("rot", "R0")
    require(re.fullmatch(r"S?M?R[-+]?[0-9]+(?:\.[0-9]+)?", raw), f"invalid EAGLE rotation {raw}")
    return number(raw.partition("R")[2]) % 360, "M" in raw


def index(items, key="name"):
    result = {}
    for item in items:
        name = attr(item, key)
        require(name not in result, f"duplicate {item.tag} {name}")
        result[name] = item
    return result


def package_table(board):
    packages = {}
    for lname, lib in index(board.findall("libraries/library")).items():
        for name, package in index(lib.findall("packages/package")).items():
            pads = index(package.findall("pad") + package.findall("smd"))
            packages[lname, name] = {k: xy(p) for k, p in pads.items()}
    return packages


def relative_pads(pkg, pos, angle, bottom):
    theta = math.radians(angle)
    c, s = math.cos(theta), math.sin(theta)
    out = {}
    for name, (x, y) in pkg.items():
        if bottom:
            x = -x
        out[name] = {
            "xy_mm": [round(pos[0] + c * x - s * y, 8), round(pos[1] + s * x + c * y, 8)],
            "net": None,
        }
    return out


def package_elements(board, anchor):
    packages = package_table(board)
    elements = index(board.findall("elements/element"))
    require(anchor is None or anchor in elements, "anchor not found")
    zero = xy(elements[anchor]) if anchor else [0.0, 0.0]
    components = {}
    count = 0
    for ref, node in elements.items():
        lib, package = attr(node, "library"), attr(node, "package")
        require((lib, package) in packages, f"package not found for {ref}")
        shape = packages[lib, package]
        if not shape:
            continue  # graphics, frames and mounting patterns without electrical contacts
        count += len(shape)
        require(count <= 50000, "too many electrical pads")
        location = delta(xy(node), zero)
        angle, flipped = rotation(node)
        components[ref] = {
            "package": package,
            "library": lib,
            "value": node.get("value", ""),
            "xy_mm": location,
            "rotation": angle,
            "side": "bottom" if flipped else "top",
            "populated": node.get("populate", "yes") != "no",
            "pads": relative_pads(shape, location, angle, flipped),
        }
    require(components and (not anchor or anchor in components), "electrical package expected")
    return components, zero


def port_table(sch):
    # Map the explicit gate and pin to the selected device variant, including
    # package-specific pad aliases and one logical pin spanning multiple pads.
    device_map = {}
    for lib_name, lib in index(sch.findall("libraries/library")).items():
        for ds_name, ds in index(lib.findall("devicesets/deviceset")).items():
            for device in ds.findall("devices/device"):
                key = lib_name, ds_name, device.get("name", "")
                require(key not in device_map, f"ambiguous device {key}")
                mapping = {}
                for link in device.findall("connects/connect"):
                    pin = attr(link, "gate"), attr(link, "pin")
                    require(pin not in mapping, f"ambiguous pin {key}.{pin}")
                    mapping[pin] = attr(link, "pad").split()
                device_map[key] = device.get("package"), mapping
    ports = {}
    for name, part in index(sch.findall("parts/part")).items():
        key = attr(part, "library"), attr(part, "deviceset"), part.get("device", "")
        require(key in device_map, f"missing schematic device {name}")
        ports[name] = device_map[key]
    return ports


def pair(sch, components, board_nets):
    ports = port_table(sch)
    actual = {}
    issues = set()
    labels = set()
    for name in components.keys() - ports.keys():
        issues.add(f"{name}: board component absent from schematic")
    for part in sch.findall("parts/part"):
        name = attr(part, "name")
        pkg, mapping = ports[name]
        if name not in components:
            if pkg and mapping:
                issues.add(f"{name}: schematic component absent from board")
            continue
        if components[name]["package"] != pkg or components[name]["library"] != part.get("library"):
            issues.add(f"{name}: package differs")
        if part.get("value") and part.get("value") != components[name]["value"]:
            issues.add(f"{name}: component value differs")
    for page, sheet in enumerate(sch.findall("sheets/sheet"), 1):
        for instance in sheet.findall("instances/instance"):
            name = attr(instance, "part")
            if name in components:
                components[name].setdefault("symbols", []).append(
                    {"sheet": page, "gate": attr(instance, "gate"), "xy_mm": xy(instance)}
                )
        for net in sheet.findall("nets/net"):
            net_name = attr(net, "name")
            for pin in net.findall("segment/pinref"):
                name, gate, pin_name = attr(pin, "part"), attr(pin, "gate"), attr(pin, "pin")
                require(name in ports, f"unknown schematic reference {name}")
                pkg, mapping = ports[name]
                if not pkg:
                    labels.add(net_name)
                    continue
                pads = mapping.get((gate, pin_name))
                if not pads:
                    issues.add(f"{name}.{gate}.{pin_name}: unmapped symbol pin")
                    continue
                for pad in pads:
                    require(
                        (name, pad) not in actual or actual[name, pad] == net_name,
                        f"conflicting schematic nets for {name}.{pad}",
                    )
                    actual[name, pad] = net_name
                    if name in components and pad in components[name]["pads"]:
                        entry = components[name]["pads"][pad]
                        entry.setdefault("symbol_pins", []).append(
                            {"gate": gate, "pin": pin_name, "sheet": page}
                        )
    for name, pad in set(board_nets) | set(actual):
        expected, found = actual.get((name, pad)), board_nets.get((name, pad))
        if expected != found:
            issues.add(f"{name}.{pad}: schematic {expected!r}, board {found!r}")
    return {
        "status": "conflict" if issues else "matched",
        "issues": sorted(issues),
        "connected_pads": len(actual),
        "supply_labels": sorted(labels),
    }


def copper_layer(item):
    layer = int(attr(item, "layer"))
    require(1 <= layer <= 16, f"unsupported signal layer {layer}")
    return layer


def curve(item):
    angle = number(item.get("curve", "0"))
    require(abs(angle) < 360, "invalid arc")
    return angle


def traces(board, components, zero):
    connections, routes, vias, pours, airwires = {}, [], [], [], []
    net_map = index(board.findall("signals/signal"))
    for name, signal in net_map.items():
        for item in signal:
            if item.tag == "contactref":
                ref, pad = attr(item, "element"), attr(item, "pad")
                require(ref in components and pad in components[ref]["pads"], f"unknown pad {ref}.{pad}")
                require((ref, pad) not in connections, f"duplicate contact {ref}.{pad}")
                connections[ref, pad] = name
                components[ref]["pads"][pad]["net"] = name
            elif item.tag == "wire":
                start, end = (delta(xy(item, i), zero) for i in ("1", "2"))
                if item.get("layer") == "19":
                    airwires.append({"net": name, "points_mm": [start, end]})
                    continue
                routes.append(
                    {
                        "net": name,
                        "layer": copper_layer(item),
                        "points_mm": [start, end],
                        "width_mm": positive(item, "width"),
                        "curve_deg": curve(item),
                    }
                )
            elif item.tag == "via":
                extent = attr(item, "extent")
                require(re.fullmatch(r"[0-9]{1,2}-[0-9]{1,2}", extent), "invalid via extent")
                lo, hi = map(int, extent.split("-"))
                require(1 <= lo < hi <= 16, "invalid via span")
                via = {
                    "net": name,
                    "xy_mm": delta(xy(item), zero),
                    "extent": extent,
                    "drill_mm": positive(item, "drill"),
                }
                if item.get("diameter", "auto") != "auto":
                    via["diameter_mm"] = positive(item, "diameter")
                vias.append(via)
            elif item.tag == "polygon":
                vertices = [[*delta(xy(v), zero), curve(v)] for v in item.findall("vertex")]
                require(len(vertices) >= 3, "invalid polygon")
                pours.append(
                    {
                        "net": name,
                        "layer": copper_layer(item),
                        "vertices_mm": vertices,
                        "width_mm": number(attr(item, "width")),
                        "style": item.get("pour", "solid"),
                        "thermals": item.get("thermals", "yes") == "yes",
                        "rank": int(item.get("rank", "1")),
                    }
                )
            else:
                raise ValueError(f"unsupported EAGLE signal item: {item.tag}")
    require(connections, "no connected board pads")
    return connections, {
        "routes": routes,
        "vias": vias,
        "pours": pours,
        "airwires": airwires,
        "nets": list(net_map),
    }


def extract(args, folder):
    data = read(args.file, 32 * 1024 * 1024)
    board = parse(data, "board")
    evidence = [dict(origin(args.file, args.source_url, data), page=1, source_kind="board")]
    components, zero = package_elements(board, args.anchor)
    board_nets, facts = traces(board, components, zero)
    unresolved = [
        "Confirm library IDs, pad maps, part ratings, unconnected pins and external ports.",
        "Recheck package frames, clearances, vias and repoured copper before routing.",
    ]
    if args.schematic:
        raw = read(args.schematic, 32 * 1024 * 1024)
        sch = parse(raw, "schematic")
        pages = len(sch.findall("sheets/sheet"))
        require(1 <= pages <= 255, "expected a schematic with 1–255 sheets")
        source = origin(args.schematic, args.schematic_url, raw)
        evidence.extend(dict(source, page=i, source_kind="sheet") for i in range(1, pages + 1))
        check = pair(sch, components, board_nets)
        if check["issues"]:
            unresolved.append("Schematic and board disagree. See cross_check.issues.")
    else:
        check = {"status": "missing"}
        unresolved.append("No schematic supplied; board net assignment only.")
    if facts["airwires"]:
        unresolved.append("Some connections are unrouted airwires.")
    if any(r["curve_deg"] or r["layer"] not in (1, 16) for r in facts["routes"]):
        unresolved.append("Arc or internal layer reference. Do not replace arcs by straight tracks.")
    # Evidence index zero is the board. The following entries deliberately
    # align with the one-based sheet numbers from the schematic.
    part_sources = {}
    for ref, item in components.items():
        sheets = {s["sheet"] for s in item.get("symbols", [])}
        sheets.update(p["sheet"] for pad in item["pads"].values() for p in pad.get("symbol_pins", []))
        part_sources[ref] = [0, *sorted(sheets)]
    facts.update(
        components=components,
        part_sources=part_sources,
        cross_check=check,
        anchor=args.anchor,
        frame={"unit": "mm", "origin_mm": zero, "view": "top", "positive_y": "up", "layers": "EAGLE"},
    )
    draft = draft_for(args)
    draft["rules"] = [{"kind": "review", "level": "review", "source": 0, "message": s} for s in unresolved]
    # Preserve raw physical pad IDs. EAGLE aliases like P$7/8 cannot be inferred
    # to be library pins 7 and 8. Null is a candidate requiring NC review.
    for ref, item in components.items():
        angle = item["rotation"]
        if angle % 90 or item["side"] == "bottom" or not item["populated"]:
            unresolved.append(f"{ref}: non-orthogonal angle, back placement or DNP; map separately.")
            continue
        n = len(draft["parts"])
        draft["parts"].append(
            {
                "ref": ref,
                "role": item["value"] or item["package"],
                "pins": {k: v["net"] for k, v in item["pads"].items()},
                "sch_mm": [(n % 4) * 80, (n // 4) * 60],
                "pcb_mm": [*item["xy_mm"], int(angle)],
                "select": {"target": "0", "tolerance": 0, "choices": []},
            }
        )
    write_packet(folder, "eagle", args, evidence, facts, draft, unresolved)
