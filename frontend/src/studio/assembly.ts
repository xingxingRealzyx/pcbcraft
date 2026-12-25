import { t } from '../i18n';
import * as T from 'three';
import { inspectMeshes } from './interference';
import { OBB } from 'three/addons/math/OBB.js';
import { stepWorker, type StepMesh } from '../stepMesh';
import type { Doc, Obj } from '../model';
import { bottom, radians, type Profile } from './profile';
import { previewPackage } from './packages';
import { separateMarkings } from './markingDepth';
import { stepMaterials } from './stepMaterials';

type Model = {
  manifest?: {
    facets?: {
      body?: {
        status: string;
        source?: { path: string; sha256: string };
        translation_xyz: [number, number, number];
        rotation_xyz: [number, number, number];
      };
    };
  };
  resources?: Record<string, string>;
};
type Part = {
  ref: string;
  id: string;
  footprint: string;
  side: 'top' | 'bottom';
  origin_mm: [number, number];
  rotation_degrees: number;
  envelope_mm: [number, number, number];
  kind: 'step' | 'bounds' | 'parametric';
  problem?: string;
};
export type Assembly = {
  parts: Part[];
  contacts: [string, string][];
  mesh_checks: Awaited<ReturnType<typeof inspectMeshes>>;
  group: T.Group;
};

async function readStep(
  step: string,
  hash: string,
  signal: AbortSignal,
  material: ReturnType<typeof stepMaterials>,
) {
  const bytes = await crypto.subtle.digest('SHA-256', new TextEncoder().encode(step));
  const actual = Array.from(new Uint8Array(bytes))
    .map((n) => n.toString(16).padStart(2, '0'))
    .join('');
  if (actual !== hash) throw Error(t('模型校验失败', 'Model checksum mismatch'));
  signal.throwIfAborted();
  const worker = stepWorker(step);
  try {
    const meshes = await new Promise<StepMesh[]>((resolve, reject) => {
      const abort = () => reject(new Error(t('已取消导入', 'Import canceled')));
      signal.addEventListener('abort', abort, { once: true });
      worker.onmessage = ({ data }) => {
        signal.removeEventListener('abort', abort);
        if (data.error) reject(new Error(data.error));
        else resolve(data.meshes);
      };
      worker.onerror = (e) => {
        signal.removeEventListener('abort', abort);
        reject(new Error(e.message || t('STEP 解析失败', 'STEP parsing failed')));
      };
    });
    const group = new T.Group();
    const solids = meshes.map((m) => {
      const geo = new T.BufferGeometry();
      geo.setAttribute('position', new T.BufferAttribute(m.positions, 3));
      geo.setIndex(new T.BufferAttribute(m.indices, 1));
      geo.computeVertexNormals();
      return new T.Mesh(geo, material(m, geo));
    });
    separateMarkings(solids);
    for (const solid of solids) group.add(solid);
    if (new T.Box3().setFromObject(group).isEmpty())
      throw Error(t('STEP 无有效实体', 'STEP contains no usable solids'));
    return group;
  } finally {
    worker.terminate();
  }
}

// Conservative broad phase + separating-axis test of rotated package boxes.
// This is an assembly review aid, not a triangle-level collision certificate.
function overlaps(items: { index: number; box: OBB; bounds: T.Box3 }[]) {
  const sorted = [...items].sort((a, b) => a.bounds.min.x - b.bounds.min.x);
  const contacts: [number, number][] = [];
  sorted.forEach((a, i) => {
    for (let j = i + 1; j < sorted.length && sorted[j].bounds.min.x < a.bounds.max.x; j++) {
      const b = sorted[j];
      if (a.bounds.intersectsBox(b.bounds) && a.box.intersectsOBB(b.box))
        contacts.push([a.index, b.index]);
    }
  });
  return contacts;
}

export async function assemble(
  doc: Doc,
  profile: Profile,
  signal: AbortSignal,
  group: T.Group,
): Promise<Assembly> {
  const cache = new Map<string, Promise<T.Group>>();
  const material = stepMaterials();
  const models = doc.data.models as Record<string, Model> | undefined;
  const parts: Part[] = [];
  const boxes = [];
  const pads = new Map<string, Obj[]>();
  for (const o of doc.data.objects)
    if (o.type === 'pad' && typeof o.parent === 'string') {
      const list = pads.get(o.parent) ?? [];
      list.push(o);
      pads.set(o.parent, list);
    }
  for (const o of doc.data.objects) {
    if (o.type !== 'footprint' || o.dnp === true) continue;
    const lands = pads.get(o.id) ?? [];
    if (lands.length && lands.every((p) => p.mount === 'np_thru_hole' || p.layer === 'Drills'))
      continue;
    if (/mountinghole|testpoint|fiducial|solderjumper/i.test(String(o.library))) continue;
    const model = models?.[String(o.model_key)];
    const body = model?.manifest?.facets?.body;
    const ref = o.name || o.id;
    let part: T.Group | undefined;
    let problem = t('未绑定 STEP', 'No STEP model assigned');
    if (body?.status === 'ready') {
      try {
        const step = model?.resources?.[body.source?.path ?? ''];
        if (!step || !body.source?.sha256) throw Error(t('STEP 资源缺失', 'Missing STEP asset'));
        const key = body.source.sha256;
        if (!cache.has(key)) cache.set(key, readStep(step, key, signal, material));
        const mesh = (await cache.get(key)!).clone();
        signal.throwIfAborted();
        mesh.position.set(...body.translation_xyz);
        const [x, y, z] = body.rotation_xyz.map(radians);
        mesh.rotation.set(x, y, z, 'ZYX');
        part = new T.Group();
        part.add(mesh);
        part.userData.kind = 'step';
        problem = '';
      } catch (error) {
        signal.throwIfAborted();
        problem = String(error);
      }
    }
    part ??= previewPackage(o, lands);
    part.name = ref;
    part.userData.reference = ref;
    part.userData.placementId = o.id;
    part.userData.footprint = String(o.library ?? '');
    const localBounds = new T.Box3().setFromObject(part);
    const back = bottom(o.layer);
    part.position.set(
      ...profile.local(o.x, o.y),
      (back ? -1 : 1) * (profile.thickness / 2 + 0.006),
    );
    // Rotate about local Y to reflect both X and Z before board-space yaw.
    // This preserves mesh handedness and flips the registered STEP offset too.
    part.rotation.set(0, back ? Math.PI : 0, radians(o.rotation), 'ZYX');
    group.add(part);
    part.updateMatrix();
    const dimensions = localBounds.getSize(new T.Vector3());
    const box = new OBB().fromBox3(localBounds);
    box.center.applyMatrix4(part.matrix);
    box.rotation.setFromMatrix4(part.matrix);
    // Merely touching is not an overlap. Allow a micron for mesh rounding.
    box.halfSize.subScalar(0.001).max(new T.Vector3());
    boxes.push({ index: parts.length, box, bounds: localBounds.applyMatrix4(part.matrix) });
    parts.push({
      ref,
      id: o.id,
      footprint: part.userData.footprint,
      side: back ? 'bottom' : 'top',
      origin_mm: [o.x / 1e6, o.y / 1e6],
      rotation_degrees: o.rotation || 0,
      envelope_mm: [
        Number(dimensions.x.toFixed(5)),
        Number(dimensions.y.toFixed(5)),
        Number(dimensions.z.toFixed(5)),
      ],
      kind: part.userData.kind,
      problem: problem || undefined,
    });
  }
  const mesh_checks = await inspectMeshes(group, overlaps(boxes), signal);
  return { group, parts, contacts: mesh_checks.map((pair) => pair.refs), mesh_checks };
}

export function setVisibility(
  group: T.Group,
  settings: { components: boolean; estimates: boolean },
) {
  group.visible = settings.components;
  for (const part of group.children)
    part.visible = settings.estimates || part.userData.kind === 'step';
}

// The CLI can inspect geometry and export GLB without a WebGL context.
export async function assemblyReport(
  doc: Doc,
  profile: Profile,
  signal: AbortSignal,
  group: T.Group,
) {
  const { parts, contacts, mesh_checks } = await assemble(doc, profile, signal, group);
  return {
    name: doc.name,
    revision: doc.revision,
    unit: 'mm',
    width: profile.width,
    height: profile.height,
    thickness: profile.thickness,
    drills: profile.holes,
    warnings: profile.warnings,
    parts,
    contacts,
    mesh_checks,
    mesh_method: 'step_triangle_bvh_and_ray_containment',
  };
}
