import type { Box3, Mesh, MeshStandardMaterial, BufferGeometry } from 'three';

type Solid = Mesh<BufferGeometry, MeshStandardMaterial | MeshStandardMaterial[]>;
const axes = ['x', 'y', 'z'] as const;

// Independent STEP markings can be a micron thick. At oblique angles MSAA
// coverage samples on their tiny triangles can still fail the depth test.
// Only treat a thin skin supported on one side by a larger solid as ink.
function exposedFace(box: Box3, solids: Box3[]) {
  const tolerance = 0.0001; // mm, smaller than a typical printed layer
  for (const axis of axes) {
    const thickness = box.max[axis] - box.min[axis];
    if (thickness > 0.002) continue;
    const across = axes.filter((a) => a !== axis);
    if (across.some((a) => box.max[a] - box.min[a] < 8 * thickness)) continue;
    let above = false,
      below = false;
    for (const support of solids) {
      if (support.max[axis] - support.min[axis] < 0.05) continue;
      if (
        across.some(
          (a) => support.min[a] > box.min[a] + tolerance || support.max[a] < box.max[a] - tolerance,
        )
      )
        continue;
      below ||= Math.abs(support.max[axis] - box.min[axis]) <= tolerance;
      above ||= Math.abs(support.min[axis] - box.max[axis]) <= tolerance;
    }
    if (below !== above)
      return { axis, level: below ? box.max[axis] : box.min[axis], sign: below ? 1 : -1 };
  }
}

// Called once per unique STEP before instancing. Partition the existing
// draw ranges without moving vertices or reordering triangle indices.
export function separateMarkings(meshes: Solid[]) {
  if (meshes.length < 2) return;
  const boxes = meshes.map(({ geometry }) => {
    if (!geometry.boundingBox) geometry.computeBoundingBox();
    return geometry.boundingBox!;
  });
  const coatings = new Map<MeshStandardMaterial, MeshStandardMaterial>();
  meshes.forEach((mesh, i) => {
    const { geometry, material } = mesh;
    if (Array.isArray(material) || geometry.groups.length || !geometry.index) return;
    const face = exposedFace(boxes[i], boxes);
    if (!face) return;
    const { position, normal } = geometry.attributes;
    const index = geometry.index;
    const component = axes.indexOf(face.axis);
    const outside = (k: number) => {
      const v = index.getX(k);
      return (
        position.getComponent(v, component) === face.level &&
        normal.getComponent(v, component) * face.sign > 0.999
      );
    };
    const groups: { start: number; count: number; ink: boolean }[] = [];
    for (let k = 0; k < index.count; k += 3) {
      const ink = outside(k) && outside(k + 1) && outside(k + 2);
      const prev = groups.at(-1);
      if (prev && prev.ink === ink) prev.count += 3;
      else groups.push({ start: k, count: 3, ink });
    }
    if (!groups.some((g) => g.ink)) return;
    let coating = coatings.get(material);
    if (!coating) {
      coating = material.clone();
      coating.polygonOffset = true;
      coating.polygonOffsetFactor = -1;
      coating.polygonOffsetUnits = -4;
      coatings.set(material, coating);
    }
    for (const g of groups) geometry.addGroup(g.start, g.count, g.ink ? 1 : 0);
    mesh.material = [material, coating];
  });
}
