import * as T from 'three';
import type { StepMesh } from '../stepMesh';

// STEP appearance colours are linear RGB, not measured optical properties.
// Infer only the finish, leaving every solid and face colour intact.
const finishes = [
  { roughness: 0.59, metalness: 0 },
  { roughness: 0.34, metalness: 0.86 },
  { roughness: 0.31, metalness: 0.89 },
  { roughness: 0.72, metalness: 0 },
  { roughness: 0.49, metalness: 0 },
].map((p, i, row) => ({ ...p, u: (i + 0.5) / row.length }));
const [plastic, satinMetal, gold, ink, other] = finishes;

function finish(r: number, g: number, b: number) {
  const max = Math.max(r, g, b);
  if (max < 0.15) return plastic;
  const neutral = max - Math.min(r, g, b) < max * 0.2;
  if (neutral && max >= 0.85) return ink;
  if (neutral && max >= 0.25) return satinMetal;
  // Exclude brown ceramic, yellow lenses and white ink.
  if (r > 0.6 && g > r * 0.42 && g < r * 0.92 && b < g * 0.5) return gold;
  return other;
}

function paintedMaterial() {
  // glTF packs roughness in green and metalness in blue. Share one unfiltered
  // row per assembly, owned and disposed by the same scene as its meshes.
  const pixels = new Uint8Array(
    finishes.flatMap(({ roughness, metalness }) => [
      0,
      Math.round(255 * roughness),
      Math.round(255 * metalness),
      255,
    ]),
  );
  const map = new T.DataTexture(pixels, finishes.length, 1);
  map.needsUpdate = true;
  return new T.MeshStandardMaterial({
    vertexColors: true,
    roughness: 1,
    metalness: 1,
    roughnessMap: map,
    metalnessMap: map,
  });
}

export function stepMaterials() {
  let painted: T.MeshStandardMaterial | undefined;
  return (mesh: StepMesh, geometry: T.BufferGeometry) => {
    const colors = mesh.vertexColors;
    if (!colors) {
      const color = new T.Color().fromArray(mesh.color);
      const { roughness, metalness } = finish(color.r, color.g, color.b);
      return new T.MeshStandardMaterial({ color, roughness, metalness });
    }

    // OCCT gives each B-rep face its own vertices. A constant UV at the texel
    // centre per face preserves the indexed solid and its single draw call.
    const uv = new Float32Array((colors.length / 3) * 2);
    for (let i = 0, j = 0; i < colors.length; i += 3, j += 2) {
      uv[j] = finish(colors[i], colors[i + 1], colors[i + 2]).u;
      uv[j + 1] = 0.5;
    }
    geometry.setAttribute('color', new T.BufferAttribute(colors, 3));
    geometry.setAttribute('uv', new T.BufferAttribute(uv, 2));
    return (painted ??= paintedMaterial());
  };
}
