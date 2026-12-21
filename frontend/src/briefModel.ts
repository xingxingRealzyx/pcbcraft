import { useEffect, useRef, useState } from 'react';
import { networkList } from './boardRules';
import { request } from './bridge';
import { t } from './i18n';
import type { Doc } from './model';
import { save } from './studio/media';

export const domains = [
  'function',
  'mechanical',
  'electrical',
  'manufacturing',
  'cost',
  'environment',
  'appearance',
  'acceptance',
] as const;
export type Domain = (typeof domains)[number];
export const levels = ['missing', 'unrestricted', 'preference', 'required'] as const;
export type Level = (typeof levels)[number];

export function levelLabel(level: Level) {
  return {
    missing: t('未提供', 'Unspecified'),
    unrestricted: t('无限制', 'Unrestricted'),
    preference: t('偏好', 'Preference'),
    required: t('硬约束', 'Required'),
  }[level];
}

export function domainInfo() {
  return {
    function: [
      t('功能', 'Function'),
      t('需要哪些功能、器件和接口？', 'Which functions, parts and interfaces are needed?'),
    ],
    mechanical: [
      t('机械', 'Mechanical'),
      t(
        '板框、厚度、孔位和接口位置有什么限制？',
        'Any outline, thickness, mounting or connector limits?',
      ),
    ],
    electrical: [
      t('电气', 'Electrical'),
      t(
        '有哪些电源、负载、信号和回流要求？',
        'What supply, load, signal and return paths are required?',
      ),
    ],
    manufacturing: [
      t('制造', 'Fabrication'),
      t('指定了板厂、层数或制程能力吗？', 'Any fabricator, layer count or process limits?'),
    ],
    cost: [
      t('成本', 'Cost'),
      t(
        '几片裸板、用什么币种结算、整批预算多少？',
        'How many bare boards? What currency and total budget?',
      ),
    ],
    environment: [
      t('环境', 'Environment'),
      t('工作环境和温度范围是什么？', 'What environment and operating temperatures are expected?'),
    ],
    appearance: [
      t('外观', 'Appearance'),
      t('外观、丝印或对称性有什么偏好？', 'Any preferences for finish, legends or symmetry?'),
    ],
    acceptance: [
      t('验收', 'Acceptance'),
      t('验收指标和必做测试有哪些？', 'Which checks and tests are required?'),
    ],
  };
}

type Item = { state: Level; note?: string } & Record<string, number | string | string[]>;
export type Brief = {
  format: 'pcbcraft.requirements/1';
  items: Record<Domain, Item>;
  confirmed_sha256?: string;
};
type Inspection = {
  brief: Brief;
  sha256: string;
  confirmed: boolean;
  stale: boolean;
  questions: { domain: Domain; question: string }[];
};
export type BriefCheck = {
  confirmed: boolean;
  checks: {
    domain: Domain;
    key: string;
    state: Level;
    status: 'PASS' | 'HOLD' | 'WARNING' | 'PENDING';
    target: unknown;
    actual: unknown;
  }[];
  questions: Inspection['questions'];
  blockers: string[];
  warnings: string[];
};

// Only a normalized response from project.requirements may enter task policy.
// While editing, keep numeric strings intact, including incomplete decimals.
function toRequest(draft: Brief): Brief {
  const items = { ...draft.items };
  for (const d of domains) {
    const item = { ...items[d] };
    items[d] = item;
    for (const [field, raw] of Object.entries(item)) {
      if (field === 'state' || typeof raw !== 'string') continue;
      const value = raw.trim();
      if (!value) delete item[field];
      else if (field === 'currency') item[field] = value.toUpperCase();
      else if (field === 'nets') item[field] = networkList(value);
      else if (field !== 'note') {
        if (!/^-?(?:\d+(?:\.\d*)?|\.\d+)$/.test(value) || !Number.isFinite(Number(value))) {
          throw Error(domainInfo()[d][0] + ' · ' + t('请输入十进制数字', 'Enter a decimal number'));
        }
        item[field] = Number(value);
      }
    }
  }
  return { ...draft, items };
}

type Snapshot = { enabled: boolean; draft: Brief; source?: string; loadSource?: boolean };
const session = new Map<string, Snapshot>();
const prefix = 'pcbcraft.brief.v1:';
function restore(key: string, source?: string): Snapshot {
  const prev = session.get(key);
  if (prev && prev.source === source) return prev;
  if (key.startsWith(prefix)) {
    try {
      const entry = JSON.parse(localStorage.getItem(key) || 'null');
      const items = entry?.draft?.items;
      if (
        entry?.draft?.format === 'pcbcraft.requirements/1' &&
        entry.source === source &&
        (!source || entry.enabled) &&
        typeof entry.enabled === 'boolean' &&
        domains.every(
          (d) =>
            levels.includes(items?.[d]?.state) &&
            Object.values(items[d]).every(
              (v) =>
                typeof v === 'string' ||
                typeof v === 'number' ||
                (Array.isArray(v) && v.every((n) => typeof n === 'string')),
            ),
        )
      )
        return entry;
    } catch {
      // WebView storage may be unavailable. Keep per-document edits in memory.
    }
  }
  return {
    enabled: !!source,
    loadSource: !!source,
    draft: {
      format: 'pcbcraft.requirements/1',
      items: Object.fromEntries(domains.map((d) => [d, { state: 'missing' }])) as Brief['items'],
    },
  };
}

export async function saveBrief(brief: Brief) {
  const blob = new Blob([JSON.stringify(brief, null, 2) + '\n'], { type: 'application/json' });
  return save(blob, 'design-requirements.json', 'json');
}

export function useBrief(doc?: Doc) {
  // Compare the original brief, including its confirmation, before recovering
  // task-local edits. A changed project file must not pick up an old override.
  const source = JSON.stringify(doc?.data.design_brief);
  const key = !doc
    ? ''
    : doc.path
      ? prefix + JSON.stringify([doc.path, doc.data.design_id])
      : 'unsaved:' + doc.id;
  const [snapshot, setSnapshot] = useState(() => restore(key, source));
  const { enabled, draft } = snapshot;
  const [report, setReport] = useState<Inspection>();
  const [error, setError] = useState('');
  const [message, setMessage] = useState('');
  const [changed, setChanged] = useState(false);
  const [busy, setBusy] = useState(false);
  const serial = useRef(0);
  const missing = domains.filter((d) => draft.items[d].state === 'missing');
  const confirmed = !!report?.confirmed;
  const valid = !busy && (!enabled || !!report);
  const summary = missing.length
    ? missing.length + ' ' + t('项未提供', 'unanswered')
    : confirmed
      ? t('已确认', 'Confirmed')
      : changed
        ? t('需要重新确认', 'Review changes')
        : report
          ? t('待确认', 'Awaiting confirmation')
          : t('待检查', 'Unchecked');

  function store(next: Snapshot) {
    next = { ...next, source };
    if (key) session.set(key, next);
    setSnapshot(next);
    if (doc?.path) {
      try {
        localStorage.setItem(key, JSON.stringify(next));
      } catch {
        setMessage(
          t('草稿仅保留在本次会话中，请导出备份。', 'Session only. Export a copy of your draft.'),
        );
      }
    }
  }

  function update(domain: Domain, item: Item) {
    serial.current++;
    setError('');
    setMessage('');
    setBusy(false);
    setChanged(changed || confirmed);
    setReport(undefined);
    store({
      enabled: true,
      draft: { format: draft.format, items: { ...draft.items, [domain]: item } },
    });
  }

  async function inspect(action: 'check' | 'confirm' | 'export' | 'restore' | File) {
    const seq = ++serial.current;
    setBusy(true);
    setError('');
    setMessage('');
    try {
      let input: Brief;
      if (typeof action !== 'string') {
        if (action.size > 1024 * 1024) throw Error(t('需求文件超过 1 MiB', 'Brief exceeds 1 MiB'));
        const source = JSON.parse(await action.text());
        const incoming = source?.policy?.brief ?? source?.brief ?? source;
        if (incoming?.format !== 'pcbcraft.requirements/1') {
          throw Error(t('请选择 PCBCraft 设计需求文件', 'Choose a PCBCraft requirements file'));
        }
        // Importing a document is not consent to its requirements.
        delete incoming.confirmed_sha256;
        input = incoming;
      } else if (snapshot.loadSource && source) {
        input = JSON.parse(source);
      } else if (action === 'confirm') {
        if (!report || report.questions.length || !enabled) return;
        input = { ...report.brief, confirmed_sha256: report.sha256 };
      } else {
        input = toRequest(draft);
      }
      const result = await request<Inspection>('project.requirements', { brief: input });
      if (seq !== serial.current) return;
      setReport(result);
      if (typeof action !== 'string') {
        setMessage(t('已导入草稿，请核对后确认。', 'Draft imported. Review before confirming.'));
      }
      setChanged(result.stale || (changed && !result.confirmed && typeof action === 'string'));
      store({ enabled: typeof action === 'string' ? enabled : true, draft: result.brief });
      if (action === 'export') {
        const status = await saveBrief(result.brief);
        if (seq === serial.current) setMessage(status);
      }
    } catch (e) {
      if (seq === serial.current) setError(String(e));
    } finally {
      if (seq === serial.current) setBusy(false);
    }
  }

  useEffect(() => {
    if (enabled) void inspect('restore');
    return () => {
      serial.current++;
    };
  }, [key]);

  return {
    enabled,
    draft,
    update,
    inspect,
    error,
    message,
    busy,
    summary,
    missing,
    confirmed,
    report,
    valid,
    changed,
    fromProject: !!source,
    toggle: (value: boolean) => store({ ...snapshot, enabled: value }),
    policy: enabled ? report?.brief : undefined,
  };
}
