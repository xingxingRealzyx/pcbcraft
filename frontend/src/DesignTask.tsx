import { useEffect, useRef, useState } from 'react';
import { TaskSetup, useTaskSetup } from './TaskSetup';
import { onDesignTaskChanged, request } from './bridge';
import { markHistoryEdit } from './HistoryRecorderData';
import { t } from './i18n';
import type { Doc } from './model';
import { Dialog, Icon } from './shared';
import { candidateName, type Progress, type Search, type Task, type TaskState } from './taskModel';
import { TaskResults, SearchSummary } from './TaskResults';
import './DesignTask.css';

function baselineSignal(task?: Task) {
  if (!task || task.candidates.length) return;
  const { acceptance, simulation } = task.baseline;
  if (!simulation || simulation.inferred || !acceptance?.physical) return;
  if (simulation.cases.some((c) => c.action === 'block'))
    return { tone: 'blocked', title: t('需要改进', 'Needs improvement') };
  if (acceptance.status === 'warning' && simulation.cases.some((c) => c.action === 'optimize'))
    return { tone: 'warning', title: t('建议优化，复核信号', 'Optimization suggested') };
}

function stageTitle(stage: Task['stage']) {
  return {
    explore: t('等待候选方案', 'Awaiting candidates'),
    review: t('待评审', 'Ready for review'),
    ready: t('有推荐方案，待你确认', 'Recommendation ready for your review'),
    satisfied: t('原板已达标，无需修改', 'Baseline meets the targets. No changes needed.'),
    warning: t('保留原板，警告待复核', 'Keep board · Review warnings'),
    exhausted: t('已达到试算上限', 'Trial limit reached'),
    stale: t('板图已变动，原评审已失效', 'Board changed. Review is out of date.'),
    no_improvement: t('未找到更优方案', 'No improvement found'),
  }[stage];
}

function SearchProgress({ progress, pause }: { progress: Progress; pause: () => void }) {
  const [seconds, setSeconds] = useState(0);
  useEffect(() => {
    const start = Date.now();
    const timer = setInterval(() => setSeconds(Math.floor((Date.now() - start) / 1000)), 1000);
    return () => clearInterval(timer);
  }, []);
  return (
    <div className="dt-progress">
      <span role="status">
        {progress.stopping
          ? t('本次试算结束后暂停', 'Pausing after this trial')
          : t('自主探索中', 'Exploring')}{' '}
        {progress.current}/{progress.total}
      </span>
      <progress aria-label={t('探索进度', 'Search progress')} />
      <span>{seconds} s</span>
      <button disabled={progress.stopping} onClick={pause}>
        {t('暂停探索', 'Pause search')}
      </button>
    </div>
  );
}

export function DesignTask({
  doc,
  unconnected,
  close,
  notify,
  refresh,
}: {
  doc: Doc;
  unconnected?: number;
  close: () => void;
  notify: (message: string) => void;
  refresh: () => Promise<void>;
}) {
  const [state, setState] = useState<TaskState>();
  const [compact, setCompact] = useState(false);
  const settings = useTaskSetup(doc);
  const { valid, limit, scope } = settings;
  const [steps, setSteps] = useState(4);
  const [progress, setProgress] = useState<Progress>();
  const pause = useRef(false);
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  const [selected, setSelected] = useState('');
  const serial = useRef(0);
  const target = { document_id: doc.id };
  const task = state?.active ? state : undefined;
  useEffect(() => {
    setSelected('');
  }, [task?.task_id]);
  const recommendation = task?.candidates.find((c) => c.id === task.recommended_id);
  const candidate =
    selected === 'baseline'
      ? undefined
      : (task?.candidates.find((c) => c.id === selected) ??
        recommendation ??
        task?.candidates.at(-1));
  const repairPours = task?.next_actions.includes('repair_pours');
  const conflict = task?.next_actions.includes('sync_requirements');
  const trialOnly = conflict || task?.next_actions.includes('confirm_requirements');
  const stale = task && (task.stage === 'stale' || task.revision !== doc.revision);
  async function read() {
    const seq = ++serial.current;
    try {
      const result = await request<TaskState>('task.next', target);
      if (seq === serial.current) {
        setState(result);
        setError('');
      }
    } catch (e) {
      if (seq === serial.current) setError(String(e));
    }
  }
  useEffect(() => {
    const off = onDesignTaskChanged(doc.id, () => void read()).catch(() => null);
    void read();
    return () => {
      serial.current++;
      void off.then((stop) => stop?.()).catch(() => {});
    };
  }, [doc.id, doc.revision]);

  async function explore(seq: number) {
    // Release the desktop session lock after each trial. Pausing preserves
    // completed results, and each subsequent step must match the same task.
    const total = Math.min(steps, task?.remaining_budget ?? limit);
    const search: Search = {
      attempted: 0,
      recorded: 0,
      strategies: [],
      skipped: [],
      stop_reason: '',
    };
    let taskId = task?.task_id;
    pause.current = false;
    for (let current = 1; current <= total; current++) {
      setProgress({ current, total, stopping: false });
      const result = await request<Task & { search: Search }>('task.auto', {
        ...target,
        expected_revision: doc.revision,
        steps: 1,
        ...(taskId ? { task_id: taskId } : scope(true)),
      });
      if (seq !== serial.current) return;
      taskId = result.task_id;
      search.attempted += result.search.attempted;
      search.recorded += result.search.recorded;
      search.strategies = [...new Set([...search.strategies, ...result.search.strategies])];
      search.skipped = [...search.skipped, ...result.search.skipped];
      search.stop_reason =
        pause.current && result.search.stop_reason === 'step_limit'
          ? 'paused'
          : result.search.stop_reason;
      const done =
        current === total || search.stop_reason !== 'step_limit' || !result.remaining_budget;
      setState({ ...result, search: { ...result.search, ...search } });
      setSelected('');
      if (done) break;
    }
  }

  async function run(action: 'create' | 'auto' | 'review' | 'adopt' | 'cancel') {
    if (busy) return;
    const seq = ++serial.current;
    setBusy(true);
    setError('');
    try {
      if (action === 'auto') {
        await explore(seq);
      } else if (action === 'create' && valid) {
        const result = await request<Task>('task.create', {
          ...target,
          expected_revision: doc.revision,
          ...scope(false),
        });
        if (seq === serial.current) setState(result);
      } else if (task) {
        const base = { ...target, task_id: task.task_id };
        if (action === 'review') {
          const result = await request<Task>('task.review', base);
          setSelected('');
          if (seq === serial.current) setState(result);
        } else if (action === 'cancel') {
          await request('task.cancel', base);
          notify(t('已结束设计任务并保留当前板图', 'Task ended. The current board was retained.'));
          close();
        } else if (
          action === 'adopt' &&
          task.stage === 'ready' &&
          recommendation &&
          candidate === recommendation &&
          !stale &&
          !repairPours &&
          task.review_fingerprint
        ) {
          const result = await request<{ committed: boolean; revision: number }>('task.adopt', {
            ...base,
            expected_revision: task.revision,
            candidate_id: recommendation.id,
            expected_fingerprint: task.review_fingerprint,
          });
          if (!result.committed)
            throw Error(t('未采纳方案，请刷新后重试', 'Not adopted. Refresh and try again.'));
          markHistoryEdit(doc.id, result.revision, 'task.adopt');
          await refresh();
          notify(t('已采纳方案', 'Adopted') + ' · ' + candidateName(task, recommendation));
          close();
        }
      }
    } catch (e) {
      await read();
      setError(String(e));
    } finally {
      setProgress(undefined);
      setBusy(false);
    }
  }

  const title = t('AI 设计任务', 'AI design task');
  const stage = stale ? 'stale' : task?.stage;
  const signal = stage === 'explore' && !trialOnly ? baselineSignal(task) : undefined;
  const met = stage === 'ready' && recommendation?.evaluation.acceptance?.satisfied;
  const review = stage === 'ready' && recommendation?.evaluation.acceptance?.status === 'warning';
  const status = progress
    ? t('正在探索', 'Exploring')
    : trialOnly && !stale
      ? conflict
        ? t('硬约束与工程不同，仅供试算', 'Project requirements differ · Trial only')
        : t('需求未确认，仅供试算', 'Draft brief · Trial only')
      : repairPours && !stale
        ? t('请先修复覆铜', 'Repair copper pours first')
        : met
          ? t('已达标，待确认', 'Targets met, awaiting confirmation')
          : review
            ? t('有推荐方案，警告待复核', 'Recommendation ready · Review warnings')
            : stage === 'satisfied'
              ? t('已达标', 'Targets met')
              : stage
                ? (signal?.title ?? stageTitle(stage))
                : '';
  return (
    <Dialog
      title={title}
      close={() => !busy && close()}
      wide
      header={
        <>
          <div className="dt-symbol">
            <Icon name="ui/workflow" size={19} />
          </div>
          <div className="dt-title">
            <h2>{title}</h2>
            <span>
              {doc.name}　/　r{task?.revision ?? doc.revision}
            </span>
          </div>
          {task && (
            <button
              className="icon-button dt-size"
              aria-pressed={compact}
              aria-label={t('紧凑视图', 'Compact view')}
              title={t('紧凑视图', 'Compact view')}
              onClick={() => setCompact(!compact)}
            >
              <Icon name="ui/panels-top-left" />
            </button>
          )}
          {status && (
            <strong
              role="status"
              className="dt-status"
              data-stage={
                progress ? 'explore' : repairPours ? 'blocked' : review ? 'warning' : (signal?.tone ?? stage)
              }
            >
              {status}
            </strong>
          )}
        </>
      }
    >
      <div className="design-task" data-compact={compact}>
        {state && !state.active && !progress && (
          <TaskSetup doc={doc} unconnected={unconnected} settings={settings} />
        )}
        {!task && progress && (
          <div className="dt-pane dt-loading">
            <SearchSummary progress={progress} />
          </div>
        )}
        {task && (
          <TaskResults
            key={task.task_id}
            doc={doc}
            task={task}
            candidate={candidate}
            progress={progress}
            stale={!!stale}
            setSelected={setSelected}
          />
        )}
        {!state && !error && (
          <p className="dt-loading empty" role="status">
            {t('正在检查…', 'Checking…')}
          </p>
        )}
      </div>
      {error && (
        <div role="alert" className="dt-error">
          {error}
        </div>
      )}
      <footer>
        {progress ? (
          <SearchProgress
            progress={progress}
            pause={() => {
              pause.current = true;
              setProgress({ ...progress, stopping: true });
            }}
          />
        ) : (
          <>
            {task && (
              <button className="dt-end" disabled={busy} onClick={() => run('cancel')}>
                {stale
                  ? t('结束任务，保留当前板图', 'End task and keep current board')
                  : t('结束任务，保留原板', 'End task and keep board')}
              </button>
            )}
            <button className={task ? '' : 'dt-end'} disabled={busy} onClick={read}>
              <Icon name="ui/redo-2" size={15} />
              {t('刷新', 'Refresh')}
            </button>
            {!task && settings.brief.enabled && !settings.brief.confirmed && (
              <small className="dt-select-hint">
                {settings.brief.valid
                  ? t('确认前仅供试算', 'Trial only until confirmed')
                  : t('请先检查设计需求', 'Check requirements')}
              </small>
            )}
            {state &&
              !stale &&
              !repairPours &&
              (!task ||
                (task.stage !== 'satisfied' &&
                  task.stage !== 'warning' &&
                  task.search?.stop_reason !== 'satisfied' &&
                  task.search?.stop_reason !== 'warning' &&
                  task.remaining_budget > 0 &&
                  task.search?.stop_reason !== 'no_more_candidates')) && (
                <>
                  <label className="dt-steps">
                    {t('本批试算上限', 'Batch limit')}
                    <input
                      type="number"
                      min="1"
                      max="12"
                      value={Number.isNaN(steps) ? '' : steps}
                      onChange={(e) => setSteps(e.target.valueAsNumber)}
                    />
                  </label>
                  {state && !state.active && (
                    <button
                      disabled={busy || !valid || doc.read_only}
                      onClick={() => run('create')}
                    >
                      {t('创建设计任务', 'Create design task')}
                    </button>
                  )}
                  <button
                    className={task?.stage === 'ready' || task?.stage === 'review' ? '' : 'primary'}
                    disabled={
                      busy ||
                      (!task && !valid) ||
                      doc.read_only ||
                      !Number.isInteger(steps) ||
                      steps < 1 ||
                      steps > 12
                    }
                    onClick={() => run('auto')}
                  >
                    <Icon name="ui/play" size={15} />
                    {task
                      ? t('继续探索', 'Continue search')
                      : t('自主探索', 'Explore automatically')}
                  </button>
                </>
              )}
            {task && !stale && !repairPours && task.next_actions.includes('review') && (
              <button className="primary" disabled={busy} onClick={() => run('review')}>
                {t('评审候选方案', 'Review candidates')}
              </button>
            )}
            {task?.stage === 'ready' &&
              recommendation &&
              !trialOnly &&
              !stale &&
              !repairPours &&
              task.review_fingerprint && (
                <>
                  {candidate !== recommendation && (
                    <small className="dt-select-hint">
                      {t('请先选择推荐方案', 'Select the recommendation first')} {recommendation.id}
                    </small>
                  )}
                  <button
                    className="primary"
                    disabled={busy || doc.read_only || candidate !== recommendation}
                    aria-label={t('采纳', 'Adopt') + ' · ' + candidateName(task, recommendation)}
                    title={
                      candidate !== recommendation
                        ? t('请先选择推荐方案', 'Select the recommendation first') +
                          ' ' +
                          recommendation.id
                        : recommendation.name
                    }
                    onClick={() => run('adopt')}
                  >
                    <Icon name="ui/check" size={16} />
                    {t('采纳', 'Adopt')} {recommendation.id}
                  </button>
                </>
              )}
          </>
        )}
      </footer>
    </Dialog>
  );
}
