// Browser entry point for scripts/headless-render.mjs. No workbench, IPC, DOM
// controls, or persistent preferences participate in an export.
import { Group } from 'three';
import type { Doc } from '../model';
import { assemblyReport, setVisibility } from './assembly';
import { projectField, legend, type Field, type Screening } from './field';
import { glb } from './media';
import { boardProfile } from './profile';
import { defaults, scene, type Report, type View } from './scene';
import { substrate } from './substrate';

type Options = {
  width: number;
  height: number;
  view: View;
  field?: Field;
  layer?: string;
  report?: Screening;
  opacity: number;
  transient?: boolean;
} & Partial<typeof defaults>;

function overview(report: Report) {
  const { parts, contacts, mesh_checks, ...geometry } = report;
  return {
    ...geometry,
    part_count: parts.length,
    step_count: parts.filter((p) => p.kind === 'step').length,
    contact_count: contacts.length,
    mesh_contact_count: mesh_checks.filter((c) => ['surface_contact', 'contained'].includes(c.finding)).length,
    unchecked_pairs: mesh_checks.filter((c) => ['estimated', 'unresolved'].includes(c.finding)).length,
    contact_method: 'rotated_bounding_boxes',
  };
}

function encoded(blob: Blob) {
  return new Promise<string>((resolve, reject) => {
    const file = new FileReader();
    file.onload = () => resolve(String(file.result).split(',')[1]);
    file.onerror = () => reject(file.error);
    file.readAsDataURL(blob);
  });
}

export async function prepare(method: string, doc: Doc, options: Options) {
  const settings = { ...defaults };
  for (const key of Object.keys(defaults) as (keyof typeof defaults)[])
    if (options[key] !== undefined) Object.assign(settings, { [key]: options[key] });
  if (method === 'render.assembly' || method === 'render.glb') {
    const profile = boardProfile(doc);
    const components = new Group();
    const report = await assemblyReport(doc, profile, new AbortController().signal, components);
    const summary = overview(report);
    if (method === 'render.assembly') {
      const review = {
        format: 'pcbcraft.assembly/1',
        ...report,
        contact_method: summary.contact_method,
      };
      return { summary, read: () => encoded(new Blob([JSON.stringify(review, null, 2)])) };
    }
    components.name = 'Assembly';
    setVisibility(components, settings);
    const board = new Group();
    board.name = doc.name;
    board.rotation.x = -Math.PI / 2;
    board.userData = { report };
    board.add(substrate(doc, profile, settings).group, components);
    return { summary, read: async () => encoded(await glb(board)) };
  }

  const { width, height, view, field, report, opacity } = options;
  const video = method === 'render.video';
  const panel = field ? Math.min(Math.ceil(width * 0.1), Math.ceil(height * 0.14), 116) : 0;
  const canvas = document.createElement('canvas');
  canvas.style.width = width + 'px';
  canvas.style.height = height - panel + 'px';
  document.body.appendChild(canvas);
  let data: ReturnType<typeof projectField> | undefined;
  const studio = scene(doc, canvas, settings, (pcb, profile) => {
    if (field && report)
      data = projectField(pcb, profile, report, field, opacity, options.transient, options.layer);
  });
  const assembly = await studio.ready;
  studio.prepareFrames(view, video);
  const output = document.createElement('canvas');
  output.width = width;
  output.height = height;
  const ctx = output.getContext('2d')!;
  return {
    summary: {
      ...overview(assembly),
      width_px: width,
      height_px: height,
      view,
      projection: data?.projection,
    },
    read(frame?: { turn: number; time: number }) {
      if (data) legend(ctx, height - panel, data.projection, data.advance(frame?.time ?? 0));
      studio.frame(ctx, view, frame?.turn);
      if (canvas.getContext('webgl2')?.isContextLost()) throw Error('WebGL 上下文丢失');
      return output.toDataURL('image/png').split(',')[1];
    },
  };
}
