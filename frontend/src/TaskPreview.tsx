import { useEffect, useState } from 'react';
import type { TaskAssessment } from './TaskAcceptance';
import type { TaskCriteria } from './TaskCriteria';
import type { PairEvaluation } from './TaskPairs';
import { TaskPairPreview } from './TaskPairPreview';
import { request } from './bridge';
import { t } from './i18n';
import type { Doc, Obj } from './model';
import { ProposalPreview } from './ProposalPreview';
import { Icon } from './shared';
import './TaskRoutes.css';

type Patch = {
  name: string;
  updates: { id: string; changes: Partial<Obj> }[];
  remove_ids: string[];
  add: Obj[];
};
export type TrialChange = { id: string; before: Obj | null; after: Obj | null };
type Props = {
  doc: Doc;
  taskId: string;
  candidateId: string;
  index: number;
  name: string;
  baseline: PairEvaluation & TaskAssessment;
  evaluation: PairEvaluation & TaskAssessment;
  cases?: TaskCriteria['simulations'];
};

function decode(patch: Patch, objects: Obj[]): TrialChange[] {
  const byId = new Map(objects.map((o) => [o.id, o]));
  function original(id: string) {
    const o = byId.get(id);
    if (!o) throw Error(t('未找到原图元', 'Baseline object not found') + ' ' + id);
    return o;
  }
  return [
    ...patch.remove_ids.map((id) => ({ id, before: original(id), after: null })),
    ...patch.updates.map(({ id, changes }) => {
      const before = original(id);
      return { id, before, after: { ...before, ...changes } };
    }),
    ...patch.add.map((after) => ({ id: after.id, before: null, after })),
  ];
}

// Only compare like-for-like SI cases. A different pair, an unsolved case
// or a missing result must not be represented by a zero delay mismatch.
function worstSkew(report: TaskAssessment, cases: Props['cases'], names: string[]) {
  const sim = report.simulation;
  const scenarios = sim?.inferred ? sim.inputs : cases;
  const matches = (scenarios ?? []).filter(
    (scenario): scenario is NonNullable<Props['cases']>[number] => {
      const p = (scenario as NonNullable<Props['cases']>[number])?.params;
      return (
        p?.mode === 'si' &&
        names.length === 2 &&
        typeof p.signal_net === 'string' &&
        names.includes(p.signal_net) &&
        typeof p.negative_net === 'string' &&
        names.includes(p.negative_net) &&
        p.signal_net !== p.negative_net
      );
    },
  );
  if (!matches.length) return;
  const results = matches.map(({ name }) => sim?.cases.find((c) => c.name === name));
  const metrics = results.map((c) => c?.metrics.find((m) => m.key === 'skew_ps'));
  if (metrics.some((m) => !Number.isFinite(m?.value))) return;
  return {
    value: Math.max(...metrics.map((m) => m!.value)),
    inferred: !!sim?.inferred,
    met:
      !sim?.inferred &&
      results.every((c) => c?.decision !== 'warning' && c?.verdict?.level !== 'WARNING') &&
      metrics.every((m) => m?.status === 'satisfied'),
  };
}

export function TaskPreview(props: Props) {
  // Switching candidates must discard both the previous view and its pending request.
  const key = JSON.stringify([props.doc.id, props.doc.revision, props.taskId, props.candidateId]);
  return <CandidatePreview key={key} {...props} />;
}

function CandidatePreview({
  doc,
  taskId,
  candidateId,
  index,
  name,
  baseline,
  evaluation,
  cases,
}: Props) {
  const [changes, setChanges] = useState<TrialChange[]>();
  const [selection, setSelection] = useState<string>();
  const [error, setError] = useState('');
  const [attempt, setAttempt] = useState(0);
  useEffect(() => {
    let active = true;
    setError('');
    // Checkpoints list trials in insertion order against the same revision.
    request<{ trials: Patch[] }>('task.checkpoint', { document_id: doc.id, task_id: taskId })
      .then(({ trials }) => {
        if (!active) return;
        const patch = trials[index];
        if (patch?.name !== name) throw Error(t('请刷新方案列表', 'Refresh the candidate list'));
        setChanges(decode(patch, doc.data.objects));
      })
      .catch((reason) => {
        if (active) setError(String(reason));
      });
    return () => {
      active = false;
    };
  }, [doc.id, doc.data.objects, taskId, index, name, attempt]);

  if (error)
    return (
      <div role="alert">
        {error}{' '}
        <button type="button" onClick={() => setAttempt(attempt + 1)}>
          {t('重试', 'Retry')}
        </button>
      </div>
    );
  if (!changes) return <p role="status">{t('读取方案…', 'Reading trial…')}</p>;

  const parts = changes.filter((c) => c.before?.type === 'footprint');
  const touched = new Set(changes.map((c) => (c.before ?? c.after)?.net));
  if (parts.length) {
    const moved = new Set(parts.map((c) => c.id));
    for (const pad of doc.data.objects) {
      if (pad.type === 'pad' && typeof pad.parent === 'string' && moved.has(pad.parent))
        touched.add(pad.net);
    }
  }
  // Do not present a straight-line reconstruction of unsupported arcs as checked copper.
  const pairs =
    !baseline.pair_checks_complete || !evaluation.pair_checks_complete
      ? []
      : baseline.pair_analysis.flatMap((before) => {
          const after = evaluation.pair_analysis.find((pair) => pair.name === before.name);
          return before.complete && after?.complete ? [{ before, after }] : [];
        });
  const changed = pairs.find(({ before }) => before.nets.some(({ net }) => touched.has(net)));
  const scope = selection ?? (changed ? 'pair:' + changed.before.name : 'all');
  const pair = pairs.find(({ before }) => 'pair:' + before.name === scope);
  const visible =
    scope === 'all'
      ? changes
      : scope === 'parts'
        ? parts
        : parts.filter((c) => 'part:' + c.id === scope);
  const chooser = (
    <div className="dt-preview-scope">
      <Icon name="ui/route" size={16} />
      {parts.length || pairs.length ? (
        <select
          aria-label={t('预览范围', 'Preview scope')}
          value={scope}
          onChange={(event) => setSelection(event.target.value)}
        >
          <option value="all">{t('全部变更', 'All changes')}</option>
          {pairs.map(({ before }) => (
            <option key={before.name} value={'pair:' + before.name}>
              {before.nets.map((n) => n.net).join(' / ') || before.name}
            </option>
          ))}
          {!!parts.length && <option value="parts">{t('仅看器件布局', 'Placement only')}</option>}
          {parts.map((c) => (
            <option key={c.id} value={'part:' + c.id}>
              {c.before?.name}
            </option>
          ))}
        </select>
      ) : (
        <strong>{t('全部变更', 'All changes')}</strong>
      )}
    </div>
  );
  const names = pair?.before.nets.map((n) => n.net) ?? [];
  return (
    <div className="dt-routes">
      {pair ? (
        <TaskPairPreview
          key={pair.before.name}
          doc={doc}
          changes={changes}
          before={pair.before}
          after={pair.after}
          chooser={chooser}
          candidateId={candidateId}
          skews={[worstSkew(baseline, cases, names), worstSkew(evaluation, cases, names)]}
        />
      ) : (
        <>
          <div className="dt-route-head">
            {chooser}
            <span>
              {t('同一视口', 'Same viewport')}　/　
              {scope === 'all' ? t('各铜层叠加', 'All copper') : t('器件布局', 'Placement')}
            </span>
          </div>
          <ProposalPreview
            doc={doc}
            preview={{ changes: visible }}
            placementOnly={scope !== 'all'}
          />
          <p className="dt-route-note">
            {scope === 'all'
              ? t(
                  '显示变更的走线中心线、过孔和器件轮廓。',
                  'Only changed trace centerlines, vias and component outlines are shown.',
                )
              : t(
                  '仅显示调整的器件本体，三角标记指向器件自身的 +X 方向。',
                  'Changed component bodies only. Each triangle points along the local +X axis.',
                )}
          </p>
        </>
      )}
    </div>
  );
}
