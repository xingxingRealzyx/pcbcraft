# PCBCraft

[简体中文](README.md) · [Install](INSTALL.md) · [Contribute](CONTRIBUTING.md) · [Website](https://pcbcraft.ai/en/) · [Releases](https://github.com/xingxingRealzyx/pcbcraft-public/releases)

[![CI](https://github.com/xingxingRealzyx/pcbcraft-public/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/xingxingRealzyx/pcbcraft-public/actions/workflows/ci.yml)

PCBCraft is a native schematic and PCB editor with a Rust design engine, a Tauri desktop workbench and a command-line interface. You can take a schematic through layout, routing, design checks and fabrication export, or run those operations from a script. Native projects support even copper layer counts from 2 to 64.

## Route your first board

For a prebuilt Apple silicon preview, follow [Install and run](INSTALL.md). To build the command-line tool from source, start with Git, rustup and your platform's native build tools. The [toolchain file](rust-toolchain.toml) selects Rust 1.92.0. Cargo fetches the locked dependencies on the first build.

Run these commands in a macOS or Linux shell. The example uses a fresh directory so previous exports stay intact.

```sh
git clone https://github.com/xingxingRealzyx/pcbcraft-public.git
cd pcbcraft-public
cargo build --locked -p pcb-cli
root="$PWD"
out=$(mktemp -d)
(
  cd "$out" || exit 1
  "$root/target/debug/pcb" design --batch --fail-fast < "$root/docs/examples/routing.ndjson" > steps.jsonl
)
ls "$out/fabrication"
```

The [seven commands](docs/examples/routing.ndjson) create a 30 × 20 mm board, place two pads and connect them with a 10 mm trace 0.5 mm wide. They check the layout, preview the export and write six training Gerbers and a manifest. Inspect `steps.jsonl` in the same temporary directory to see the response to each step. This is a software exercise. A real board needs its own electrical, mechanical and manufacturing review.

## Start the desktop editor

On macOS, install the Xcode command-line tools and Node.js 24 with npm. Run the following from the repository root.

```sh
rustup target add wasm32-unknown-unknown
npm ci --prefix frontend
cd crates/pcb-app
../../frontend/node_modules/.bin/tauri dev --features desktop
```

In the PCB editor, press **W** to choose a width mode, **V** to switch layers during routing, **Backspace** to remove the last waypoint and **Esc** to discard a draft. Open the workbench guide from Help for the editor controls and examples.

A fresh installation uses [OpenBasics R1](library/open/README.md) offline. Its 124 generic parts include resistors, capacitors, inductors, LEDs, 2.54 mm headers and test points. Try `target/debug/pcb parts list --query '0603 10k'` from the source root. An existing managed library keeps priority. Verify actual dimensions, procurement details and performance before fabrication. [Library management](docs/parts-library.md) covers creating and reviewing your own parts. The separate supplier catalog, vendor models and private designs are excluded from this repository.

## Choose a workflow

| Goal | Where to start |
| --- | --- |
| Update a layout from a schematic | [Native projects and stackups](docs/native-eda.md) |
| Inspect layout constraints and route nets | [Rules](docs/rules.md) · [Routing](docs/routing-workbench.md) · [Copper, thermals and teardrops](docs/copper-finishing.md) |
| Automate a design and review the proposed edits | [CLI examples](docs/cli.md) · [Agent protocol](AGENT.md) · [Design and acceptance plan](docs/design-workflow.md) |
| Check supply drop, signal paths and thermal estimates | [Board analysis](docs/simulation.md) |
| Check fabrication output | [Manufacturing and readback](docs/manufacturing.md) |

The CLI speaks newline-delimited JSON. Standalone batches use an independent session. An attached client reads the editor's current state and submits edit proposals for the operator to review. Keep the desktop connection file private.

[Engineering review](docs/engineering-review.md) connects [schematic channels and assembly variants](docs/sheet-channels.md), [model coverage](docs/circuit-simulation.md), [paired layer detours and interactive length tuning](docs/routing-workbench.md), [3D interference screening](docs/cli-render.md) and [panel manufacturing drawings](docs/panelization.md). Compare a native document against its saved state or another open revision. Project comparison covers the open members of the same project. A mesh check cannot establish mechanical tolerance or manufacturing clearance.

## Companion tools and limits

- The public macOS preview includes the CircuitCraft solver. For source builds, follow the [solver setup instructions](docs/circuit-simulation.md#准备本机引擎) to add circuit simulation.
- EMCraft runs antenna simulations separately. ArrayCraft can use [placement exports](docs/array-placements.md) for microphone and antenna projects.
- Native design checks and manufacturing exports run independently. Some operations on imported KiCad projects use a separately installed `kicad-cli`. The [external test corpus](corpus/README.md) is optional.
- Signal, power and thermal estimates support design review. Verify the model inputs and compare with measurements for the target hardware. The [Orion S31 case study](https://pcbcraft.ai/en/cases/orion-s31/) remains on hold for hardware release.

See the [format notes](FORMAT.md), [architecture roadmap](ROADMAP.md) and [FigCraft design index](docs/ui-ux/Workbench.md) for implementation details. Most linked engineering notes are in Chinese.

[Pair routing](docs/routing-workbench.md) can switch between the original layer and one detour layer up to 2, 4, 6 or 8 times per net, subject to via rules. [Endpoint checks](docs/pair-path.md) separate trace length, via depth and branches. Compare both contact groups on a reversible connector.

[Model preflight](docs/circuit-simulation.md#外部模型预检) inspects UTF-8 text without installing or executing it. Reviewed libraries can use a closed hierarchy of parameter-free subcircuit calls. The [TPS62162 external reference](docs/tps62162-reference.md) covers one idealized load. Native simulation of that parameterized vendor model remains on hold.

## Development and licensing

The `main` branch of [this public repository](https://github.com/xingxingRealzyx/pcbcraft-public) is the development branch for PCBCraft. See [Contributing](CONTRIBUTING.md) for test commands and the review process. Use a small, redistributable example in public reports. Keep private projects, restricted supplier data and credentials out of issues and pull requests.

Original code is released under [GNU GPL version 3 only](LICENSE) (`GPL-3.0-only`), without warranty. Dependencies and third-party assets retain their own terms. See the [third-party notices](THIRD_PARTY_NOTICES.md). Separately obtained part libraries, models and datasets are outside this license.

[CircuitCraft](https://github.com/xingxingRealzyx/circuitcraft) · [EMCraft](https://github.com/xingxingRealzyx/emcraft-public) · [ArrayCraft](https://github.com/xingxingRealzyx/arraycraft)
