// Candidate pairs are supplied by the existing rotated enclosure sweep.
// The narrow phase runs on the same geometry and placement as the renderer.
import {
  Box3,
  BufferGeometry,
  DoubleSide,
  Group,
  Matrix4,
  Mesh,
  Object3D,
  Ray,
  Vector3,
} from 'three';
import { MeshBVH } from 'three-mesh-bvh';

type Solid = { tree: MeshBVH; matrix: Matrix4; bounds: Box3; vertex: Vector3 };
type Finding =
  | 'surface_contact'
  | 'contained'
  | 'no_intersection_found'
  | 'estimated'
  | 'unresolved';
export type PairCheck = { refs: [string, string]; ids: [string, string]; finding: Finding };
const directions = [
  [1, 0.27, 0.07],
  [-0.33, 1, 0.41],
  [0.19, -0.23, 1],
].map(([x, y, z]) => new Vector3(x, y, z).normalize());

// The face test alone misses a body wholly enclosed by another. Trace three
// non-axial rays from a representative vertex. Disagreement on an open or
// non-manifold mesh must not be shown as clearance.
function contains(solid: Solid, vertex: Vector3) {
  if (!solid.bounds.containsPoint(vertex)) return false;
  const point = vertex.clone().applyMatrix4(solid.matrix.clone().invert());
  const parity = directions.map((d) => {
    const hits = solid.tree
      .raycast(new Ray(point, d), DoubleSide)
      .sort((a, b) => a.distance - b.distance);
    const unique = hits.filter((v, i) => i === 0 || v.distance - hits[i - 1].distance > 1e-7);
    return unique.length % 2;
  });
  return parity.every((n) => n === parity[0]) ? parity[0] === 1 : null;
}
function compare(a: Solid[], b: Solid[]): Finding {
  if (!a.length || !b.length) return 'unresolved';
  let result: Finding = 'no_intersection_found';
  for (const one of a)
    for (const two of b) {
      if (!one.bounds.intersectsBox(two.bounds)) continue;
      const relative = one.matrix.clone().invert().multiply(two.matrix);
      if (
        one.tree.bvhcast(two.tree, relative, {
          intersectsTriangles: (x, y) => x.intersectsTriangle(y, null, true),
        })
      )
        return 'surface_contact';
      const ab = contains(one, two.vertex),
        ba = contains(two, one.vertex);
      if (ab || ba) result = 'contained';
      else if ((ab === null || ba === null) && result !== 'contained') result = 'unresolved';
    }
  return result;
}
export async function inspectMeshes(group: Group, pairs: [number, number][], signal: AbortSignal) {
  const cache = new WeakMap<BufferGeometry, MeshBVH>();
  const instances = new Map<Object3D, Solid[]>();
  const solids = (part: Object3D) => {
    const prior = instances.get(part);
    if (prior) return prior;
    const items: Solid[] = [];
    part.traverse((child) => {
      if (!(child instanceof Mesh)) return;
      const geo = child.geometry as BufferGeometry;
      const positions = geo.getAttribute('position');
      if (!positions?.count || (geo.index?.count ?? positions.count) < 3)
        throw Error('empty geometry');
      let tree = cache.get(geo);
      if (!tree) {
        // Indirect mode keeps the original vertex, face and material order for GLB export.
        tree = new MeshBVH(geo, { indirect: true });
        cache.set(geo, tree);
      }
      const matrix = child.matrixWorld.clone();
      if (!geo.boundingBox) geo.computeBoundingBox();
      const bounds = geo.boundingBox!.clone().applyMatrix4(matrix);
      const vertex = new Vector3()
        .fromBufferAttribute(positions, geo.index?.getX(0) ?? 0)
        .applyMatrix4(matrix);
      if (![...bounds.min, ...bounds.max, ...vertex].every(Number.isFinite))
        throw Error('invalid geometry');
      items.push({ tree, matrix, vertex, bounds });
    });
    instances.set(part, items);
    return items;
  };
  group.updateWorldMatrix(true, true);
  const checks: PairCheck[] = [];
  let start = performance.now();
  for (const [i, j] of pairs) {
    if (performance.now() - start > 15) {
      await new Promise((resolve) => setTimeout(resolve, 0));
      start = performance.now();
    }
    signal.throwIfAborted();
    const a = group.children[i],
      b = group.children[j];
    let finding: Finding = 'estimated';
    if (a.userData.kind === 'step' && b.userData.kind === 'step') {
      try {
        finding = compare(solids(a), solids(b));
      } catch {
        finding = 'unresolved';
      }
    }
    checks.push({
      refs: [a.name, b.name],
      ids: [a.userData.placementId, b.userData.placementId],
      finding,
    });
  }
  return checks;
}
