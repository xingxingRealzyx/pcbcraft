"""Import local agent observations as inert, source-bound candidate data."""

import ast
import json
import re
from pathlib import Path

from .common import MIB, candidate, digest, load, read, require, save

LEVELS = {"review", "advisory", "required"}
ENDPOINTS = {
    "review": ("pins", 0, None),
    "proximity": ("pins", 2, "max_mm"),
    "decoupling": ("pins", 4, "max_mm"),
    "path_length": ("pins", 2, "max_mm"),
    "trace_width": ("nets", 1, "min_mm"),
    "separation": ("nets", 2, "min_mm"),
}


def fields(data, required, optional=""):
    mandatory = set(required.split())
    require(
        isinstance(data, dict) and mandatory <= data.keys() <= mandatory.union(optional.split()),
        f"expected fields {required} (optional: {optional})",
    )


def text(s, name=False):
    require(isinstance(s, str) and 0 < len(s.strip()) <= 1024 and "\x00" not in s, "invalid string")
    if name:
        require(
            len(s.encode()) <= 120 and "." not in s and s.isprintable() and not any(c.isspace() for c in s),
            f"bad identifier {s}",
        )


def numeric(n):
    require(type(n) in (int, float) and -1e100 <= n <= 1e100, "finite number expected")
    return n


def seq(values, maximum, minimum=0):
    require(isinstance(values, list) and minimum <= len(values) <= maximum, "invalid list size")
    return values


def expression(s, names):
    """Validate a tiny math language. Never run expressions or scripts."""
    text(s)
    require(len(s) <= 512, "expression too long")
    depth = 0
    for ch in s:
        depth += (ch == "(") - (ch == ")")
        require(0 <= depth <= 24, "invalid expression nesting")
    require(s.isascii() and re.fullmatch(r"[A-Za-z0-9_.,+*/() \-]+", s), "expression contains invalid text")
    try:
        node = ast.parse(s.strip(), mode="eval").body
    except SyntaxError as exc:
        raise ValueError("malformed expression") from exc
    require(sum(1 for _ in ast.walk(node)) <= 128, "expression too large")

    def inspect(n):
        if isinstance(n, ast.Constant):
            numeric(n.value)
            require(
                re.fullmatch(
                    r"(?:[0-9]+(?:\.[0-9]*)?|\.[0-9]+)(?:[Ee][+-]?[0-9]+)?",
                    ast.get_source_segment(s.strip(), n) or "",
                ),
                "decimal literal expected",
            )
        elif isinstance(n, ast.Name):
            require(n.id in names, f"unbound variable {n.id}")
        elif isinstance(n, ast.UnaryOp) and isinstance(n.op, (ast.UAdd, ast.USub)):
            require(not isinstance(n.operand, ast.UnaryOp), "unsupported chained sign")
            inspect(n.operand)
        elif isinstance(n, ast.BinOp) and isinstance(n.op, (ast.Add, ast.Sub, ast.Mult, ast.Div)):
            inspect(n.left)
            inspect(n.right)
        elif isinstance(n, ast.Call) and isinstance(n.func, ast.Name) and not n.keywords:
            require(
                {"sqrt": 1, "abs": 1, "min": 2, "max": 2}.get(n.func.id) == len(n.args),
                "unsupported function or wrong arity",
            )
            for arg in n.args:
                inspect(arg)
        else:
            raise ValueError("unsupported expression")

    inspect(node)


def formulas(draft, source):
    names = set()

    def register(name):
        require(
            name not in names and re.fullmatch(r"[A-Za-z][A-Za-z0-9_]{0,63}", name),
            "duplicate or invalid calculation name",
        )
        names.add(name)

    def comparison(row):
        require(row["op"] in ("<", ">", "<=", ">=", "==", "!="), "invalid comparator")
        expression(row["left"], names)
        expression(row["right"], names)

    inputs = draft["inputs"]
    require(isinstance(inputs, dict) and len(inputs) <= 128, "invalid inputs")
    for name, item in inputs.items():
        fields(item, "unit min max default")
        register(name)
        text(item["unit"])
        require(
            numeric(item["min"]) <= numeric(item["default"]) <= numeric(item["max"]), "default outside range"
        )
    for row in seq(draft["equations"], 256):
        fields(row, "key unit expr source")
        source(row["source"])
        expression(row["expr"], names)
        text(row["unit"])
        require(len(row["unit"].encode()) <= 40, "unit too long")
        register(row["key"])
    for row in seq(draft["conditions"], 256):
        fields(row, "left op right level message source")
        comparison(row)
        text(row["message"])
        require(row["level"] in LEVELS, "unknown condition level")
        source(row["source"])
    for part in draft["parts"]:
        if "select" not in part:
            fields(part, "ref role part_id mpn pins sch_mm pcb_mm")
            text(part["part_id"])
            text(part["mpn"])
            continue
        fields(part, "ref role select pins sch_mm pcb_mm")
        sel = part["select"]
        fields(sel, "target tolerance choices")
        expression(sel["target"], names)
        require(0 <= numeric(sel["tolerance"]) <= 1, "invalid tolerance")
        for choice in seq(sel["choices"], 128):
            fields(choice, "part_id mpn nominal", "when")
            text(choice["part_id"])
            text(choice["mpn"])
            require(numeric(choice["nominal"]) >= 0, "negative nominal")
            for test in seq(choice.get("when", []), 64):
                fields(test, "left op right")
                comparison(test)


def board_bindings(parts, mapping, net_map, packet, where):
    components = packet["facts"]["components"]
    require(
        packet["facts"]["cross_check"]["status"] != "conflict", "resolve source net conflicts before mapping"
    )
    require(set(mapping) <= {p["ref"] for p in parts}, "pad map for unknown part")
    names = packet["facts"]["nets"]
    require(net_map.keys() <= set(names), "rename for unknown net")
    for target in net_map.values():
        text(target, name=True)
    require(len({net_map.get(name, name) for name in names}) == len(names), "net alias would short nets")
    for p in parts:
        ref = p["ref"]
        item = components.get(ref)
        require(item and item["side"] == "top" and item["populated"], f"unsupported source placement {ref}")
        require(
            set(packet["facts"]["part_sources"][ref]) <= set(where[ref]), f"missing original sheet for {ref}"
        )
        require(p["pcb_mm"] == [*item["xy_mm"], item["rotation"]], f"placement differs for {ref}")
        pad_map = mapping.get(ref, {})
        require(isinstance(pad_map, dict) and pad_map.keys() <= item["pads"].keys(), "unknown physical pad")
        expected = {}
        for pad, entry in item["pads"].items():
            for pin in seq(pad_map.get(pad, [pad]), 128, 1):
                text(pin, name=True)
                require(pin not in expected, "non-unique physical pin map")
                expected[pin] = net_map.get(entry["net"], entry["net"])
        require(expected == p["pins"], f"physical pad map and netlist differ for {ref}")


def validate(packet, record):
    def source(i):
        require(type(i) is int and 0 <= i < len(packet["evidence"]), f"bad evidence index {i}")

    draft = record["application"]
    fields(draft, "id title inputs equations conditions ports parts rules")
    text(draft["id"], name=True)
    text(draft["title"])
    parts = seq(draft["parts"], 128, 1)
    formulas(draft, source)
    where = record["part_sources"]
    require(isinstance(where, dict), "missing part_sources")
    refs, terminals, nets = set(), set(), set()
    for p in parts:
        ref = p["ref"]
        text(ref, name=True)
        text(p["role"])
        require(ref not in refs, f"duplicate reference {ref}")
        refs.add(ref)
        for i in seq(where.get(ref), 256, 1):
            source(i)
        for key, count in [("sch_mm", 2), ("pcb_mm", 3)]:
            for v in seq(p[key], count, count):
                require(abs(numeric(v)) <= 10000, "coordinate out of bounds")
        require(p["pcb_mm"][2] in (0, 90, 180, 270), "invalid rotation")
        require(isinstance(p["pins"], dict) and 0 < len(p["pins"]) <= 2048, f"no valid pin map for {ref}")
        for pin, net in p["pins"].items():
            text(pin, name=True)
            if net is not None:
                text(net, name=True)
                nets.add(net)
                terminals.add(f"{ref}.{pin}")
    require(set(where) == refs, "part_sources must cover all and only the annotated parts")
    require(sum(len(p["pins"]) for p in parts) <= 8192, "too many application terminals")
    for port in seq(draft["ports"], 256):
        require(port in nets, f"external net missing: {port}")
    for rule in seq(draft["rules"], 256):
        require(isinstance(rule, dict) and rule.get("kind") in ENDPOINTS, "unsupported rule")
        key, size, limit = ENDPOINTS[rule["kind"]]
        fields(rule, "kind message level source" + (" " + key if size else ""), limit or "")
        text(rule["message"])
        source(rule["source"])
        require(rule["level"] in LEVELS, "unknown rule level")
        if size:
            points = seq(rule[key], size, size)
            require(set(points) <= (nets if key == "nets" else terminals), "unknown rule endpoint")
            if limit in rule:
                require(0 < numeric(rule[limit]) <= 10000, "invalid physical limit")
            else:
                require(rule["level"] != "required", "a qualitative rule cannot impose a mandatory length")
    for obs in seq(record["observations"], 256):
        fields(obs, "source message")
        source(obs["source"])
        text(obs["message"])
    mapping = record.get("pad_map", {})
    net_map = record.get("net_map", {})
    require(isinstance(mapping, dict) and isinstance(net_map, dict), "bad pad_map or net_map")
    if packet["kind"] == "eagle":
        board_bindings(parts, mapping, net_map, packet, where)
    else:
        require(not mapping and not net_map, "pad_map and net_map only apply to board designs")
    return draft


def extract(args, folder):
    original = args.file
    raw = read(original / "evidence.json", 32 * MIB)
    packet = load(raw)
    key = digest(raw)
    record = load(read(args.annotations, 4 * MIB))
    fields(record, "format packet_sha256 application part_sources observations", "pad_map net_map")
    require(
        record["format"] == "pcbcraft.application-annotations/1" and record["packet_sha256"] == key,
        "wrong or stale annotation packet",
    )
    require(
        packet["format"] == "pcbcraft.application-evidence/1" and packet["kind"] in ("eagle", "pdf"),
        "unknown evidence format",
    )
    form = load(read(original / "annotations.request.json", 4 * MIB))
    require(form["packet_sha256"] == key, "evidence changed; extract again")
    for page in packet["facts"].get("pages", []):
        for field in ("png", "json"):
            file = page[field]
            require(Path(file).name == file, "invalid evidence artifact path")
            payload = read(original / file, 32 * MIB)
            require(digest(payload) == page[field + "_sha256"], f"changed evidence {file}")
    draft = validate(packet, record)
    result = candidate(packet, key, draft, record["observations"], record["part_sources"])
    if "pad_map" in record:
        result["metadata"]["import"]["pad_map"] = record["pad_map"]
    if record.get("net_map"):
        meta = result["metadata"]["import"]
        names = meta["net_map"] = record["net_map"]
        meta["omitted_nets"] = sorted(names.get(k, k) for k in meta["omitted_nets"])
        # Never edit archived evidence. Only the candidate's copper is translated.
        for key in ("routes", "vias", "pours"):
            meta[key] = [dict(item, net=names.get(item["net"], item["net"])) for item in meta[key]]
    require(
        len(json.dumps(result, ensure_ascii=False).encode()) <= 4_000_000,
        "application too large; extract a smaller design",
    )
    sha = save(folder / "application.draft.json", result)
    print(json.dumps({"status": "HOLD", "parts": len(result["parts"]), "sha256": sha}))
