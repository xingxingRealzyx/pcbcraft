type Snap = (n: bigint, grid: bigint) => bigint;
let wasmSnap: Snap;
export async function loadGeometry() {
  const response = await fetch('/wasm/geometry.wasm');
  if (!response.ok) throw new Error('无法加载 WebAssembly 几何内核');
  const instance = await WebAssembly.instantiate(await response.arrayBuffer());
  wasmSnap = instance.instance.exports.pcb_snap_nm as Snap;
}
export function snapNm(n: number, grid: number) {
  const rounded = Math.round(n);
  if (!Number.isSafeInteger(rounded) || !Number.isSafeInteger(grid) || grid < 1) return rounded;
  if (wasmSnap) return Number(wasmSnap(BigInt(rounded), BigInt(grid)));
  return Math.sign(rounded) * Math.round(Math.abs(rounded) / grid) * grid;
}
void loadGeometry().catch(error => console.error(error));
