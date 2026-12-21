#!/usr/bin/env bash
# KiCad 语义闸门：把 corpus 里的板子写回，用 kicad-cli 跑 DRC，和原文比。
#
# 对拍（pcb conform）只证明「模型自洽」；这里让 KiCad 自己读一遍，
# 才能回答「写出去的东西是不是一块真的板子」。
#
# 需要：corpus/boards 已就绪（./corpus/fetch.sh）、装了 KiCad（kicad-cli）。
set -euo pipefail
cd "$(dirname "$0")/.."

if ! command -v kicad-cli >/dev/null 2>&1; then
    echo "找不到 kicad-cli。装 KiCad 后再跑。" >&2
    exit 2
fi

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# JSON 里的条数，比解析 CLI 的中文输出可靠
counts() {
    python3 - "$1" <<'PY'
import json, sys
d = json.load(open(sys.argv[1]))
print(len(d.get("violations", [])), len(d.get("unconnected_items", [])))
PY
}

printf '%-22s %10s %10s %8s\n' 板子 原文DRC 写回DRC 未连接
printf '%-22s %10s %10s %8s\n' ---- ------- ------- ------

fail=0
for board in corpus/boards/*.kicad_pcb; do
    name=$(basename "$board" .kicad_pcb)
    cargo run -q -p pcb-cli -- write "$board" --out "$work/$name.kicad_pcb" >/dev/null
    # 两份板必须使用相同的工程规则。
    for ext in kicad_pro kicad_dru; do
        rules="corpus/boards/$name.$ext"
        if [ -f "$rules" ]; then cp "$rules" "$work/"; fi
    done

    # --refill-zones：两边都在「重铺覆铜」这一前提下比。
    # 不重铺的话，写回的文件里没有 filled_polygon（派生数据，按设计不存），
    # 会把所有靠铺铜连通的焊盘判成未连接。
    kicad-cli pcb drc --refill-zones --output "$work/o-$name.json" --format json "$board" >/dev/null 2>&1
    kicad-cli pcb drc --refill-zones --output "$work/n-$name.json" --format json "$work/$name.kicad_pcb" >/dev/null 2>&1

    read -r ov ou < <(counts "$work/o-$name.json")
    read -r nv nu < <(counts "$work/n-$name.json")

    printf '%-22s %10s %10s %8s\n' "$name" "$ov" "$nv" "$ou->$nu"
    if [ "$nu" -gt "$ou" ]; then
        echo "  ✗ $name：写回后多了 $((nu - ou)) 个未连接项" >&2
        fail=1
    fi
done

echo ""
if [ "$fail" -ne 0 ]; then
    echo "写回破坏了连通性，先修再谈 DRC 条数。" >&2
    exit 1
fi
echo "连通性全部保持。DRC 条数的差来自尚未建模的字段（文字对齐、自定义焊盘原语等），"
echo "明细见 docs 或 PR 描述。"
