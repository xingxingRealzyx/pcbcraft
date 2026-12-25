"""Exercise an application against the installed native library, never the source project."""

import argparse
import json
import subprocess
from pathlib import Path


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--pcb", default="pcb")
    group = parser.add_mutually_exclusive_group(required=True)
    group.add_argument("--template", type=Path)
    group.add_argument("--id", help="Reviewed application in the active release")
    parser.add_argument(
        "--inputs", type=Path, help="Optional JSON object of input values in SI"
    )
    parser.add_argument("--out", type=Path, required=True, help="New run directory")
    parser.add_argument("--mode", choices=("auto", "reference"), default="auto")
    parser.add_argument("--size-mm", type=int, default=40)
    args = parser.parse_args()
    out = args.out.resolve()
    out.mkdir(mode=0o700, parents=True)
    with subprocess.Popen(
        [args.pcb, "design", "--batch"],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        text=True,
        encoding="utf8",
    ) as engine:

        def call(method, **params):
            engine.stdin.write(json.dumps({"method": method, "params": params}) + "\n")
            engine.stdin.flush()
            response = json.loads(engine.stdout.readline())
            if "result" not in response:
                raise ValueError(f"{method}: {response.get('error', response)}")
            return response["result"]

        def save(name, result):
            with (out / f"{name}.json").open("x", encoding="utf8") as f:
                json.dump(result, f, ensure_ascii=False, indent=2)
                f.write("\n")
            return result

        def apply(name, params):
            revision = call("document.get")["revision"]
            plan = save(name, call("application.preview", **params))
            if not plan["can_apply"]:
                raise ValueError(f"{name} HOLD. See {out / (name + '.json')}")
            call(
                "application." + name,
                **params,
                expected_revision=revision,
                preview_key=plan["preview_key"],
            )

        if args.template:
            template = json.loads(args.template.read_text(encoding="utf8"))
        else:
            matches = [
                t["template"]
                for t in call("application.list")["items"]
                if t["id"] == args.id
            ]
            if len(matches) != 1:
                raise ValueError("Expected exactly one installed template for the id")
            template = matches[0]
        inputs = (
            json.loads(args.inputs.read_text(encoding="utf8")) if args.inputs else {}
        )
        params = {"template": template, "inputs": inputs}
        call("document.new", kind="sch")
        apply("instantiate", params)
        erc = save("erc", call("sheet.erc"))
        save("models", call("sheet.model_coverage"))
        schematic_parts = save("sheet-parts", call("parts.audit"))
        sheet = save("sheet-audit", call("application.audit"))
        call("sheet.to_pcb", layer_count=2)
        call(
            "board.outline",
            x=0,
            y=0,
            w=args.size_mm * 1_000_000,
            h=args.size_mm * 1_000_000,
        )
        apply("layout", params)
        before = call("document.get")
        options = {"id": template["id"], "mode": args.mode}
        route = save("route", call("application.route", **options, preview=True))
        if call("document.get") != before:
            raise ValueError("Preview altered the board")
        if route["can_apply"]:
            call(
                "application.route",
                **options,
                preview=False,
                expected_revision=before["revision"],
                preview_key=route["preview_key"],
            )
        board_parts = save("board-parts", call("parts.audit"))
        drc = save("drc", call("board.drc"))
        audit = save("board-audit", call("application.audit"))
        candidate = save("candidate", call("application.capture", id=template["id"]))
        if audit["passed"] and candidate != audit["items"][0]["candidate"]:
            raise ValueError("Inconsistent candidate capture")
        if (
            candidate["metadata"]["capture"]["source_template_sha256"]
            != sheet["items"][0]["template_sha256"]
        ):
            raise ValueError("Wrong source digest")
        call("project.save", path=str(out / "project"))
        print(
            template["id"],
            audit["status"],
            route["added"] if route["can_apply"] else "no changes",
            "unconnected",
            drc["unconnected_count"],
            "DRC",
            drc["valid"],
            flush=True,
        )
        parts_ok = all(
            not report["library_error"]
            and report["total"] == len(template["parts"])
            and report["counts"]["baseline"] == report["total"]
            and not any(report["counts"][k] for k in ("changed", "unknown", "unbound"))
            for report in (schematic_parts, board_parts)
        )
        valid = (
            sheet["passed"]
            and audit["passed"]
            and drc["valid"]
            and route["can_apply"]
            and erc["valid"]
            and parts_ok
            and not drc["unconnected_count"]
        )
        engine.stdin.close()
    if not valid:
        raise SystemExit(2)


if __name__ == "__main__":
    main()
