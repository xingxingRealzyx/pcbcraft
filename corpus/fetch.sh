#!/usr/bin/env bash
# 按 manifest.toml 拉取 corpus 板子并校验 sha256。
#
# 板子不入库（体积与许可证），见 README.md。
set -euo pipefail
cd "$(dirname "$0")"

mkdir -p boards

sha256_of() {
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$1" | awk '{print $1}'
    else
        shasum -a 256 "$1" | awk '{print $1}'
    fi
}

# 清单可选同名 KiCad 项目，供工作台推挤和 DRC 读取最小铜间距。
manifest=$(mktemp)
trap 'rm -f "$manifest"' EXIT
awk '
    function emit() {
        if (name == "") return
        print name ".kicad_pcb" "\t" url "\t" sha
        if (project != "") {
            sub(/\.kicad_pcb$/, ".kicad_pro", url)
            print name ".kicad_pro" "\t" url "\t" project
        }
    }
    /^\[\[board\]\]/ { emit(); name=""; url=""; sha=""; project="" }
    /^name[ ]*=/     { sub(/^name[ ]*=[ ]*"/, "");   sub(/".*/, ""); name=$0 }
    /^url[ ]*=/      { sub(/^url[ ]*=[ ]*"/, "");    sub(/".*/, ""); url=$0 }
    /^sha256[ ]*=/   { sub(/^sha256[ ]*=[ ]*"/, ""); sub(/".*/, ""); sha=$0 }
    /^project_sha256[ ]*=/ { sub(/^project_sha256[ ]*=[ ]*"/, ""); sub(/".*/, ""); project=$0 }
    END { emit() }
' manifest.toml > "$manifest"

fail=0
while IFS=$'\t' read -r name url sha; do
    [ -z "$name" ] && continue
    dest="boards/$name"

    if [ -f "$dest" ]; then
        if [ "$(sha256_of "$dest")" = "$sha" ]; then
            echo "✓ ${name}（已就绪）"
        else
            echo "保留与清单不同的本地文件 ${dest}。要恢复样本，请先将它移到其他位置。" >&2
            fail=1
        fi
        continue
    fi

    echo "↓ ${name}"
    if ! curl -fsSL --retry 2 --max-time 120 -o "$dest.part" "$url"; then
        echo "  下载失败：$url" >&2
        rm -f "$dest.part"
        fail=1
        continue
    fi

    got=$(sha256_of "$dest.part")
    if [ "$got" != "$sha" ]; then
        echo "  校验不符" >&2
        echo "    期望 $sha" >&2
        echo "    实际 $got" >&2
        echo "  上游可能已更新。确认后再改 manifest 里的 sha256。" >&2
        rm -f "$dest.part"
        fail=1
        continue
    fi

    mv "$dest.part" "$dest"
    echo "  ok"
done < "$manifest"

if [ "$fail" -ne 0 ]; then
    echo "" >&2
    echo "部分板子未就绪。" >&2
    exit 1
fi

echo ""
echo "全部就绪。下一步："
echo "  cargo run -p pcb-cli -- conform corpus/boards --expected corpus/expected"
