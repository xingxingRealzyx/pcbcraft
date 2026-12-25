"""Local PDF analysis. Coordinates describe printed evidence, never PCB millimetres."""

import math
import re
from collections import Counter, defaultdict
from pathlib import Path

from .common import MIB, digest, draft_for, origin, read, require, save, write_packet

FIGURES = {
    "schematic": re.compile(
        r"(?:typical|standard|reference|application)\s+(?:application(?:s)?(?:\s+circuit)?|circuit|schematic|design)"
        r"|(?:fig(?:ure)?\.?\s*[\d.\-]+[^\n]{0,75}schematic)|(?:典型|参考|应用)(?:应用)?(?:电路|原理图)",
        re.IGNORECASE,
    ),
    "layout": re.compile(
        r"\b(?:(?:board|pcb)\s+layout|layout\s+(?:example|guide|recommendation|consideration))"
        r"|\b(?:top|bottom)\s+(?:copper|layer|view)\s+layout|(?:布局|布线)(?:示例|指南|建议|要求|图|实例)",
        re.IGNORECASE,
    ),
    "design": re.compile(
        r"design (?:requirement|procedure|example)|(?:inductor|capacitor|resistor) selection"
        r"|application information|(?:应用信息|设计步骤|电感选择|元件选型)",
        re.IGNORECASE,
    ),
}
PACKAGE = re.compile(
    r"package outline|recommended pad layout|land pattern example|"
    r"example board layout|封装外形|推荐焊盘",
    re.IGNORECASE,
)
REF = re.compile(r"(?:R|C|L|D|Q|U|Y|J|FB|IC|TP|LED)\d{1,4}[A-Z]?")
PORT = re.compile(
    r"(?:(?:A|P|S|D)?GND\d*|V(?:IN|OUT|DD|CC|SS|BUS|BAT|REF|IO)\d*|"
    r"(?:PWR|POWER|EN|ENB|ENABLE|PG|SYNC|SCL|SDA|OUT|IN)\d*)"
)
SIGNAL = re.compile(r"[A-Z][A-Z0-9_!+/.\-]{0,18}")
VALUE = re.compile(r"\d+(?:\.\d+)?\s*(?:[pnuμµmkKM]?\s*(?:[FHΩΩ]|[Oo]hm)|[kKM])\b")
RULE = re.compile(
    r"\b(near|close|short|avoid|sensitive|wide|layout|shield|kelvin|traces?|vias?|"
    r"loop|far|away|place|should|must)\b|靠近|远离|紧贴|走线|回流|缩短|不应|必须",
    re.IGNORECASE,
)


def numbers(expr, pages):
    selected = set()
    for token in expr.split(",") if expr else ():
        m = re.fullmatch(r"(\d+)(?:-(\d+))?", token.strip())
        require(m, f"bad page range {token}")
        first, last = int(m[1]), int(m[2] or m[1])
        require(1 <= first <= last <= pages, f"page out of range: {token}")
        selected.update(range(first, last + 1))
    return selected


def roles_for(text):
    if re.search(r"\.{5,}\s*\d+", text) or text.count("…") >= 6:
        return []
    roles = [k for k, pat in FIGURES.items() if pat.search(text)]
    if PACKAGE.search(text) and "layout" in roles:
        roles.remove("layout")
    # A prose citation to a circuit elsewhere is not itself a schematic.
    if "schematic" in roles and not (
        re.search(
            r"(?:^|\n)[\d.\s]*(?:typical applications?|application schematic|reference design)"
            r"|(?:fig(?:ure)?\s*[\d.\-]+[^\n]{0,75}(?:schematic|reference design|application))"
            r"|典型应用|原理图",
            text,
            re.IGNORECASE,
        )
        or len(REF.findall(text)) >= 2
        and "layout" in roles
    ):
        roles.remove("schematic")
    return roles


def bbox(values):
    return [round(float(v), 3) for v in values]


def geometry(page):
    paths, rectangles, lines = [], [], []
    commands = 0
    for path in page.get_drawings():
        items = []
        for item in path["items"]:
            commands += 1
            require(commands <= 50000, "page has too many paths; use a smaller PDF")
            cmd = item[0]
            if cmd in ("l", "c"):
                items.append([cmd] + [bbox(v) for v in item[1:]])
                if cmd == "l":
                    lines.append((item[1], item[2]))
            elif cmd == "re":
                rectangles.append(item[1])
                items.append([cmd, bbox(item[1])])
            elif cmd == "qu":
                items.append([cmd] + [bbox(q) for q in item[1]])
        if items:
            paths.append(
                {
                    "bbox_pt": bbox(path["rect"]),
                    "items": items,
                    "kind": path["type"],
                    "fill": path.get("fill"),
                    "stroke": path.get("color"),
                    "width_pt": path.get("width"),
                    "closed": path.get("closePath"),
                }
            )
    return paths, rectangles, lines


def chip_edges(words, rectangles, lines):
    # Associate each pin name with an outward stroke near the nearest box
    # edge. A name alone never supplies a missing physical number.
    chips = []
    labels = [w for w in words if SIGNAL.fullmatch(w[4]) and not REF.fullmatch(w[4])]
    digits = [w for w in words if re.fullmatch(r"[1-9]\d{0,2}", w[4])]
    if len(digits) > 512 or len(labels) > 512:
        return chips
    buckets = defaultdict(list)
    for i, j in lines:
        for r, t in ((i, j), (j, i)):
            cell = buckets[int(r.x // 8), int(r.y // 8)]
            if len(cell) < 64:
                cell.append((r, t))
    for box in rectangles[:256]:
        if min(box.width, box.height) < 32:
            continue
        pins = []
        inside = [
            w
            for w in labels
            if (w[0] + w[2]) * 0.5 > box.x0
            and (w[0] + w[2]) * 0.5 < box.x1
            and box.y0 < (w[1] + w[3]) * 0.5 < box.y1
        ]
        if not 3 <= len(inside) <= 128:
            continue
        for a, b, c, d, name, *_ in inside:
            x, y = (a + c) * 0.5, (b + d) * 0.5
            # gap, outward normal and projected label centre
            edges = (
                (a - box.x0, -1, 0, box.x0, y),
                (box.x1 - c, 1, 0, box.x1, y),
                (b - box.y0, 0, -1, x, box.y0),
                (box.y1 - d, 0, 1, x, box.y1),
            )
            for gap, nx, ny, u, v in sorted(edges):
                if not -1 <= gap <= 10:
                    continue
                leads = []
                for column in range(int(u // 8) - 1, int(u // 8) + 2):
                    for row in range(int(v // 8) - 1, int(v // 8) + 2):
                        for r, t in buckets.get((column, row), ()):
                            if math.hypot(r.x - u, r.y - v) <= 4.5 and (t.x - u) * nx + (t.y - v) * ny >= 3:
                                leads.append([bbox(r), bbox(t)])
                if not leads:
                    continue
                candidates = []
                for l, top, r, bot, num, *_ in digits:
                    dx, dy = (l + r) * 0.5 - u, (top + bot) * 0.5 - v
                    if 0 <= dx * nx + dy * ny <= 16 and abs(dy * nx - dx * ny) <= 12:
                        candidates.append((math.hypot(dx, dy), num))
                number = min(candidates)[1] if candidates else None
                pins.append(
                    {"pin": number, "label": name, "edge_xy_pt": bbox([u, v]), "lead_segments_pt": leads[:6]}
                )
                break
        if len(pins) >= 3:
            chips.append({"bbox_pt": bbox(box), "pins": pins})
        if len(chips) == 16:
            break
    return chips


def instructions(blocks):
    """Record lexical hints for agent review. No inferred hard limits."""
    variants = (
        ("separation", r"away|avoid|separate|not be adjacent|远离|隔离|避免"),
        ("decoupling", r"loop|bypass|decoupl|回路|去耦|旁路"),
        ("proximity", r"close|near|adjacent|靠近|紧贴|就近"),
        ("trace_width", r"wide|width|线宽|加宽"),
        ("path_length", r"short|as small|最短|缩短"),
    )
    result = []
    for item in blocks:
        for phrase in re.split(r"(?:^|\n)\s*(?:[•●▪]|\d+[)）])\s*|\n\s*\n", item["text"]):
            text = " ".join(phrase.split())
            if not 10 < len(text) <= 1200 or not RULE.search(text):
                continue
            kinds = [k for k, p in variants if re.search(p, text, re.IGNORECASE)]
            names = sorted(set(re.findall(r"\b[A-Z][A-Z0-9_]{1,10}\b", text)))
            result.append(
                {
                    "text": text,
                    "bbox_pt": item["bbox_pt"],
                    "subjects": names,
                    "kind_candidates": kinds or ["review"],
                }
            )
    return result


def analyze(page, roles):
    text = page.get_text()
    require(len(text) <= 500000, "excessive page text")
    # Keep evidence coordinates on the unrotated PDF page, origin at top left.
    words = page.get_text("words")
    blocks = page.get_text("blocks")
    rows = [{"text": b[4].strip(), "bbox_pt": bbox(b[:4])} for b in blocks if b[4].strip()]
    named, nets, components = [], set(), []
    for word in words:
        token = word[4].strip(",;:()")
        if REF.fullmatch(token):
            label = {"ref": token, "bbox_pt": bbox(word[:4])}
            if word[5] < len(blocks):
                block = blocks[word[5]][4]
                if token in block:
                    value = VALUE.search(block.split(token, 1)[1][:24].strip())
                    if value:
                        label["value_text"] = value[0]
            components.append(label)
        elif SIGNAL.fullmatch(token) and (PORT.fullmatch(token) or len(token) <= 6):
            named.append({"label": token, "bbox_pt": bbox(word[:4])})
            if PORT.fullmatch(token):
                nets.add(token)
    hints = instructions(rows)
    paths, boxes, lines = geometry(page) if set(roles) & {"schematic", "layout"} else ([], [], [])
    return {
        "roles": roles,
        "width_pt": page.rect.width,
        "height_pt": page.rect.height,
        "blocks": rows,
        "vectors": paths,
        "signal_labels": named,
        "port_candidates": sorted(nets),
        "component_candidates": components,
        "chip_candidates": chip_edges(words, boxes, lines) if "schematic" in roles else [],
        "guidance": hints,
        "has_text": bool(text.strip()),
    }


def render(page, target, fitz):
    # Bound raster size even with unusually large embedded page dimensions.
    w, h = page.rect.width, page.rect.height
    require(1 <= w <= 20000 and 1 <= h <= 20000, "invalid page dimensions")
    scale = min(2.4, 2800 / max(w, h))
    pixmap = page.get_pixmap(matrix=fitz.Matrix(scale, scale), alpha=False, annots=False)
    data = pixmap.tobytes("png")
    target.write_bytes(data)
    return digest(data), [pixmap.width, pixmap.height], len(data)


def extract(args, folder):
    try:
        import pymupdf as fitz
    except ImportError as exc:
        raise ValueError("PDF extraction requires PyMuPDF. See docs/application-import.md") from exc
    pages, evidence, ports, refs = [], [], set(), Counter()
    unresolved = [
        "Interpret graphics and validate all connectivity, component values, orientation and operating range.",
        "No distances or mandatory rules can be inferred from printed scale.",
    ]
    total = 0
    detected = []

    def collect(path, url, ranges, main):
        data = read(path)
        source = origin(path, url, data)
        with fitz.open(stream=data, filetype="pdf") as doc:
            process(source, doc, ranges, main)

    def process(source, doc, ranges, main):
        nonlocal total
        require(
            not doc.needs_pass and doc.is_pdf and 0 < len(doc) <= 1024,
            "expected unlocked PDF of 1–1024 pages",
        )
        choices = numbers(ranges, len(doc))
        marked = {k: numbers(getattr(args, k) if main else None, len(doc)) for k in ("layout", "schematic")}
        include = choices.union(*marked.values())
        for number in sorted(include or range(1, len(doc) + 1)):
            page = doc[number - 1]
            if page.rotation:
                page.set_rotation(0)
            roles = set(roles_for(page.get_text())) if main else {"support"}
            roles.update(k for k, selected in marked.items() if number in selected)
            if not roles and not include:
                continue
            require(len(pages) < 48, "select up to 48 pages explicitly")
            info = analyze(page, sorted(roles) or ["context"])
            stem = f"page-{number:04}" if main else f"aux-{len(evidence):03}-page-{number:04}"
            png = folder / (stem + ".png")
            js = folder / (stem + ".json")
            png_hash, dimensions, size = render(page, png, fitz)
            js_hash = save(js, info)
            total += size + js.stat().st_size
            require(total <= 192 * MIB, "packet too large; narrow page range")
            source_index = len(evidence)
            evidence.append(dict(source, page=number))
            pages.append(
                {
                    "source": source_index,
                    "roles": info["roles"],
                    "page": number,
                    "pixels": dimensions,
                    "png_sha256": png_hash,
                    "json_sha256": js_hash,
                    "png": png.name,
                    "json": js.name,
                    "vectors": len(info["vectors"]),
                    "guidance": len(info["guidance"]),
                    "chip_candidates": len(info["chip_candidates"]),
                }
            )
            if not info["has_text"]:
                unresolved.append(f"Page {number} has no text layer. Inspect the PNG visually.")
            if "schematic" in roles:
                detected.extend((source_index, chip) for chip in info["chip_candidates"])
                ports.update(info["port_candidates"])
                refs.update(r["ref"] for r in info["component_candidates"])

    require(len(args.support) <= 8, "at most eight supporting data sheets")
    collect(args.file, args.source_url, args.pages, True)
    require(pages, "no recognized pages; select --schematic, --layout or --pages (including scans)")
    for filename, ranges, url in args.support:
        require(ranges, "support pages required")
        collect(Path(filename), url, ranges, False)
    draft = draft_for(args)
    facts = {
        "frame": {"unit": "pt", "positive_y": "down", "origin": "unrotated top-left"},
        "pages": pages,
        "component_counts": dict(refs),
        "port_candidates": sorted(ports),
    }
    # Distinct examples can reuse the same designator. Keep ambiguous refs out
    # of the netlist. A reviewer must select one schematic and identify its ports.
    if len(detected) == 1:
        source_index, chip = detected[0]
        pins = {item["pin"]: item["label"] for item in chip["pins"]}
        if None not in pins and len(pins) == len(chip["pins"]) and not any("." in x for x in pins.values()):
            names = [ref for ref, n in refs.items() if n == 1 and ref.startswith(("U", "IC"))]
            ref = names[0] if len(names) == 1 else "U1"
            draft["parts"].append(
                {
                    "ref": ref,
                    "role": "Unmapped symbol",
                    "pins": pins,
                    "sch_mm": [0, 0],
                    "pcb_mm": [0, 0, 0],
                    "select": {"target": "0", "tolerance": 0, "choices": []},
                }
            )
            draft["ports"] = sorted(set(pins.values()) & ports)
            facts["provisional_source"] = source_index
            unresolved.append(
                "Provisional symbol only. Pin labels are net hints. Establish exact pin usage and add peripheral components."
            )
        else:
            unresolved.append(
                "Symbol numbers missing or ambiguous. Bind each pin to the manufacturer pin table."
            )
    elif len(detected) > 1:
        unresolved.append("Several circuit variants found. Select one before connecting any pins.")
    for page in pages:
        if "layout" in page["roles"]:
            draft["rules"].append(
                {
                    "kind": "review",
                    "level": "review",
                    "source": page["source"],
                    "message": f"Check layout guidance and copper return paths on page {page['page']}.",
                }
            )
    write_packet(folder, "pdf", args, evidence, facts, draft, unresolved)
