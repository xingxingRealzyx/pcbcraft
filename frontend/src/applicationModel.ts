import { t } from './i18n';
import { MM, type Doc } from './model';

export type Equation = { key: string; unit?: string; expr: string; source?: number };
type Input = { default?: number; unit?: string; min?: number; max?: number };
export type Template = {
  format: string;
  id: string;
  title: string;
  revision: number;
  state: string;
  inputs?: Record<string, Input>;
  ports?: string[];
  parts: unknown[];
  equations?: Equation[];
};
export type Source = {
  template: Template;
  part_id?: string;
  inputs?: Record<string, number>;
  nets?: Record<string, string>;
  prefix?: string;
  x?: number;
  y?: number;
  rotation?: number;
};
export type Choice = Source & { group: 'instance' | 'library' | 'local'; key: string };
export type Draft = {
  source: Choice;
  prefix: string;
  x: string;
  y: string;
  rotation: number;
  inputs: Record<string, string>;
  nets: Record<string, string>;
};
export type Mode = 'preview' | 'audit' | 'auto' | 'reference';
export const isRoute = (mode: Mode) => mode === 'auto' || mode === 'reference';
export const approvalSteps = () =>
  t(
    '请由器件库维护者复核并发布，再同步库并重新打开。',
    'Ask the library maintainer to review and publish the draft, then sync and reopen.',
  );

const object = (v: unknown): v is Record<string, unknown> =>
  v !== null && typeof v === 'object' && !Array.isArray(v);

const validParameter = (v: unknown) =>
  object(v) &&
  (v.unit === undefined || typeof v.unit === 'string') &&
  [v.min, v.max, v.default].every((n) => n === undefined || Number.isFinite(n));
const validEquation = (v: unknown) =>
  object(v) &&
  typeof v.key === 'string' &&
  typeof v.expr === 'string' &&
  (v.unit === undefined || typeof v.unit === 'string');

// Check just the editable surface here. The native kernel owns the complete
// schema, equation semantics, part bindings and approval policy.
export function validate(source: Source) {
  const a = source?.template;
  if (
    !a ||
    a.format !== 'pcbcraft.application/1' ||
    typeof a.title !== 'string' ||
    typeof a.id !== 'string' ||
    !Number.isSafeInteger(a.revision) ||
    (source.prefix !== undefined && typeof source.prefix !== 'string') ||
    (source.part_id !== undefined && typeof source.part_id !== 'string') ||
    (source.nets !== undefined &&
      (!object(source.nets) || Object.values(source.nets).some((v) => typeof v !== 'string'))) ||
    (source.inputs !== undefined &&
      (!object(source.inputs) || Object.values(source.inputs).some((v) => !Number.isFinite(v)))) ||
    [source.x, source.y, source.rotation].some(
      (v) => v !== undefined && !Number.isSafeInteger(v),
    ) ||
    (a.inputs !== undefined &&
      (!object(a.inputs) ||
        Object.keys(a.inputs).length > 128 ||
        !Object.values(a.inputs).every(validParameter))) ||
    (a.ports !== undefined &&
      (!Array.isArray(a.ports) ||
        a.ports.length > 256 ||
        a.ports.some((p) => typeof p !== 'string') ||
        new Set(a.ports).size !== a.ports.length)) ||
    !Array.isArray(a.parts) ||
    !a.parts.length ||
    a.parts.length > 128 ||
    (a.equations !== undefined &&
      (!Array.isArray(a.equations) || !a.equations.every(validEquation)))
  ) {
    throw Error(
      t(
        '无效的方案，请检查格式、参数、端口和器件。',
        'Invalid template. Check the format, inputs, ports and parts.',
      ),
    );
  }
  return source;
}
export function initial(source: Choice): Draft {
  const a = source.template;
  return {
    source,
    prefix: source.prefix ?? '',
    x: String((source.x ?? 0) / MM),
    y: String((source.y ?? 0) / MM),
    rotation: source.rotation ?? 0,
    inputs: Object.fromEntries(
      Object.entries(a.inputs ?? {}).map(([k, v]) => [
        k,
        String(
          source.inputs && Object.hasOwn(source.inputs, k) ? source.inputs[k] : (v.default ?? ''),
        ),
      ]),
    ),
    nets: Object.fromEntries(
      (a.ports ?? []).map((p) => [
        p,
        source.nets && Object.hasOwn(source.nets, p) ? source.nets[p] : p,
      ]),
    ),
  };
}

export function sameDraft(a: Draft, b: Draft) {
  return (
    a.prefix === b.prefix &&
    a.x === b.x &&
    a.y === b.y &&
    a.rotation === b.rotation &&
    Object.keys(b.nets).every((k) => a.nets[k] === b.nets[k]) &&
    Object.keys(b.inputs).every((k) => a.inputs[k] === b.inputs[k])
  );
}

function numeric(key: string, text: string) {
  if (
    !/^[+-]?(?:\d+\.?\d*|\.\d+)(?:e[+-]?\d+)?$/i.test(text.trim()) ||
    !Number.isFinite(Number(text))
  )
    throw Error(key + t(' 需要有效数字', 'needs a valid number.'));
  return Number(text);
}
export function payload(doc: Doc, d: Draft) {
  const origin = (name: string, s: string) => {
    const nm = Math.round(numeric(name, s) * MM);
    if (!Number.isSafeInteger(nm)) throw Error(t('原点超出可用范围', 'Origin is out of range.'));
    return nm;
  };
  return {
    template: d.source.template,
    document_id: doc.id,
    prefix: d.prefix.trim(),
    x: origin('X', d.x),
    y: origin('Y', d.y),
    rotation: doc.kind === 'pcb' ? d.rotation : 0,
    inputs: Object.fromEntries(Object.entries(d.inputs).map(([k, v]) => [k, numeric(k, v)])),
    nets: Object.fromEntries(Object.entries(d.nets).map(([k, v]) => [k, v.trim() || k])),
  };
}
