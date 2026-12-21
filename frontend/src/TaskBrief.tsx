import { useRef, useState } from 'react';
import { t } from './i18n';
import { copperNames } from './stackup';
import type { Doc } from './model';
import {
  type Brief,
  type BriefCheck,
  type Domain,
  type Level,
  type useBrief,
  domainInfo,
  domains,
  levelLabel,
  levels,
  saveBrief,
} from './briefModel';
import './TaskBrief.css';

type Controller = ReturnType<typeof useBrief>;

function fields(): Record<Domain, [string, string, string?][]> {
  return {
    function: [['nets', t('网络', 'Nets'), t('多个名称用逗号分隔', 'Separate names with commas')]],
    mechanical: [
      ['width_mm', t('宽', 'W'), t('板宽 (mm)', 'Board width (mm)')],
      ['height_mm', t('高', 'H'), t('板高 (mm)', 'Board height (mm)')],
      ['thickness_mm', t('厚', 'T'), t('板厚 (mm)', 'Board thickness (mm)')],
    ],
    electrical: [['max_drop_mv', t('压降上限 mV', 'Max drop mV')]],
    manufacturing: [
      ['layer_count', t('层数', 'Layers')],
      [
        'min_via_mm',
        t('最小孔 mm', 'Min via mm'),
        t('最小过孔钻孔直径 (mm)', 'Minimum via drill (mm)'),
      ],
    ],
    cost: [
      ['quantity', t('数量', 'Qty'), t('裸板数量', 'Bare board quantity')],
      ['total', t('总预算', 'Budget'), t('整批裸板总预算', 'Total bare board budget')],
      ['currency', t('币种', 'Currency'), t('三位币种代码', 'Three-letter currency code')],
    ],
    environment: [['max_temp_c', t('最高温度 °C', 'Max temp °C')]],
    appearance: [['min_score', t('最低分', 'Min score')]],
    acceptance: [['max_vias', t('过孔上限', 'Via limit')]],
  };
}

function BriefRow({ domain, model }: { domain: Domain; model: Controller }) {
  const item = model.draft.items[domain];
  const [label, prompt] = domainInfo()[domain];
  const query = model.report?.questions.find((q) => q.domain === domain);
  return (
    <div className="brief-row" data-domain={domain}>
      <b>{label}</b>
      <select
        aria-label={label + t('约束级别', ' priority')}
        value={item.state}
        data-level={item.state}
        onChange={(e) => {
          const state = e.currentTarget.value as Level;
          model.update(
            domain,
            state === 'missing' || state === 'unrestricted' ? { state } : { ...item, state },
          );
        }}
      >
        {levels.map((s) => (
          <option key={s} value={s}>
            {levelLabel(s)}
          </option>
        ))}
      </select>
      {item.state === 'missing' ? (
        <span data-result="warning">{query ? t(query.question, prompt) : prompt}</span>
      ) : item.state === 'unrestricted' ? (
        <span>{t('交由设计者决定', 'Delegated to designer')}</span>
      ) : (
        <div className="brief-values">
          <textarea
            rows={1}
            aria-label={label + t('说明', ' note')}
            title={item.note}
            placeholder={t('说明或右侧指标', 'Note or metric')}
            value={item.note || ''}
            onChange={(e) => model.update(domain, { ...item, note: e.target.value })}
          />
          {fields()[domain].map(([key, text, hint]) => {
            const value = item[key];
            return (
              <label key={key} title={hint ?? text}>
                {text}
                <input
                  aria-label={hint ?? text}
                  title={Array.isArray(value) ? value.join(', ') : undefined}
                  data-key={key}
                  inputMode={['currency', 'nets'].includes(key) ? 'text' : 'decimal'}
                  placeholder={key === 'currency' ? 'CNY' : domain === 'mechanical' ? 'mm' : '—'}
                  value={Array.isArray(value) ? value.join(', ') : (value ?? '')}
                  onChange={(e) => model.update(domain, { ...item, [key]: e.target.value })}
                />
              </label>
            );
          })}
        </div>
      )}
    </div>
  );
}

export function BriefInputs({
  model,
  doc,
  next,
}: {
  model: Controller;
  doc?: Doc;
  next?: () => void;
}) {
  const input = useRef<HTMLInputElement>(null);
  const { report, draft, missing, enabled, busy, confirmed, inspect, summary, error, message } =
    model;
  const target = draft.items.manufacturing.layer_count;
  const layers = doc && copperNames(doc.data).length;
  const mismatch = doc && target != null && target !== '' && layers !== Number(target);
  const hint = !doc
    ? !enabled
      ? t(
          '编辑需求或导入文件后，模板将按需求设置初始板框和叠层。',
          'Edit or import a brief to set the initial outline and stackup.',
        )
      : !report
        ? t('创建工程前请先检查需求。', 'Check the brief before creating the project.')
        : !confirmed
          ? t(
              '未确认的需求可随工程保存，AI 设计任务仅能试算。',
              'Drafts can be saved with the project. AI tasks remain trial only.',
            )
          : t(
              '已确认。需求将随原理图和板图保存。',
              'Confirmed. The brief will be saved with the schematic and board.',
            )
    : !enabled
      ? t(
          '编辑后会自动随任务提交。未启用时沿用原有任务设置。',
          'Editing includes this brief in the task. Leave off to use the existing task settings.',
        )
      : !report
        ? t(
            '请先检查需求。修改后需要重新确认。',
            'Check requirements before starting. Edits require confirmation again.',
          )
        : !confirmed
          ? t(
              '确认前仅可试算。请补全需求并由你确认，文字说明需另行复核。',
              'Trials only until you complete and confirm the brief. Notes need separate review.',
            )
          : t(
              '已应用到任务。修改后需重新确认，文字说明需另行复核。',
              'Applied to this task. Edits require reconfirmation. Notes need separate review.',
            );
  return (
    <div className="brief-inputs">
      <div className="brief-heading">
        <h3>{t('设计需求', 'Design requirements')}</h3>
        <label>
          <input
            type="checkbox"
            checked={enabled}
            disabled={busy || model.fromProject}
            onChange={(e) => model.toggle(e.target.checked)}
          />
          {!doc
            ? t('写入工程', 'Include in project')
            : model.fromProject
              ? t('来自工程', 'Project brief')
              : t('随任务提交', 'Include in task')}
        </label>
        <input
          hidden
          type="file"
          accept=".json,application/json"
          ref={input}
          aria-label={t('需求文件', 'Requirements file')}
          onChange={(e) => {
            const file = e.target.files?.[0];
            e.target.value = '';
            if (file) void inspect(file);
          }}
        />
        <button disabled={busy} onClick={() => input.current?.click()}>
          {t('导入', 'Import')}
        </button>
        <button disabled={busy} onClick={() => inspect('export')}>
          {t('导出', 'Export')}
        </button>
      </div>
      <p>
        {t(
          '硬约束必须满足，偏好允许权衡。没有要求的项目请明确选择“无限制”。',
          'Hard limits are binding. Preferences allow trade-offs. Choose Unrestricted to delegate a decision.',
        )}
      </p>
      <div className="brief-row brief-columns" aria-hidden="true">
        <span>{t('类别', 'Category')}</span>
        <span>{t('约束级别', 'Priority')}</span>
        <span>{t('设计条件', 'Requirement')}</span>
      </div>
      {domains.map((d) => (
        <BriefRow key={d} domain={d} model={model} />
      ))}
      <div
        role="status"
        className="brief-status"
        data-kind={
          error
            ? 'error'
            : !enabled || missing.length || model.changed
              ? 'warning'
              : confirmed
                ? 'ok'
                : 'draft'
        }
      >
        <b>
          {busy ? t('正在检查…', 'Checking…') : summary}
          {!missing.length && ' · 8 / 8'}
          {confirmed && ' · ' + report?.sha256.slice(0, 12)}
        </b>
        <span>{hint}</span>
        {model.fromProject && (
          <span>
            {t(
              '此处的改动仅用于本次任务，工程原始需求不变。',
              'Task edits leave the original project brief intact.',
            )}
          </span>
        )}
        {mismatch && (
          <span data-result="warning">
            {t('当前板图铜层数与需求不同', 'Layer mismatch')} · {layers} → {String(target)}
          </span>
        )}
        {message && <span>{message}</span>}
        {error && <span role="alert">{error}</span>}
      </div>
      <div className="brief-actions">
        <button disabled={busy} onClick={() => inspect('check')}>
          {t('检查需求', 'Check brief')}
        </button>
        {confirmed && enabled ? (
          next && (
            <button className="primary" onClick={next}>
              {t('继续设置目标', 'Continue to goals')}
            </button>
          )
        ) : (
          <button
            className="primary"
            disabled={!enabled || !report || busy || missing.length > 0}
            onClick={() => inspect('confirm')}
          >
            {t('确认需求', 'Confirm brief')}
          </button>
        )}
      </div>
    </div>
  );
}

function display(value: unknown): string {
  if (value == null) return '—';
  if (Array.isArray(value)) return value.map(display).join(', ');
  if (typeof value === 'object' && 'quantity' in value && 'currency' in value && 'total' in value) {
    return String(value.quantity) + t(' 片 · ', ' boards · ') + value.currency + ' ' + value.total;
  }
  if (typeof value === 'object') return JSON.stringify(value);
  return String(value);
}

function netList(value: unknown, expected?: unknown) {
  if (!Array.isArray(value)) return display(value);
  const actual = new Set(value);
  const missing = Array.isArray(expected) ? expected.filter((net) => !actual.has(net)) : [];
  if (!missing.length && value.length <= 4) return display(value);
  return (
    <details>
      <summary>
        {missing.length
          ? t('缺少 ', 'Missing ') + missing.length
          : value.length + t(' 个网络', ' nets')}
      </summary>
      {display(missing.length ? missing : value)}
    </details>
  );
}

function measurement(c: BriefCheck['checks'][number]) {
  if (c.key === 'nets') return netList(c.actual, c.target);
  if (c.actual == null) {
    if (c.key === 'min_via_mm' && c.status === 'PASS') return t('无过孔', 'No vias');
    if (['max_drop_mv', 'max_temp_c'].includes(c.key)) {
      return t('缺少仿真值', 'Simulation needed');
    }
  }
  return display(c.actual);
}

export function BriefEvidence({ brief, review }: { brief: Brief; review?: BriefCheck }) {
  const [message, setMessage] = useState('');
  const labels = domainInfo();
  const status = {
    PASS: t('通过', 'Pass'),
    HOLD: t('未通过', 'Hold'),
    WARNING: t('警告', 'Warning'),
    PENDING: t('待复核', 'Pending'),
  };
  const names = Object.fromEntries(
    Object.values(fields())
      .flat()
      .map(([key, name, hint]) => [key, key === 'nets' ? name : (hint ?? name)]),
  );
  return (
    <section className="brief-evidence">
      <div className="brief-heading">
        <h4>
          {t('设计需求', 'Design requirements')} ·{' '}
          {review?.confirmed
            ? t('已确认', 'Confirmed')
            : t('未确认，仅供试算', 'Unconfirmed · Trial only')}
        </h4>
        <button onClick={() => saveBrief(brief).then(setMessage, (e) => setMessage(String(e)))}>
          {t('导出需求', 'Export brief')}
        </button>
      </div>
      {message && <p role="status">{message}</p>}
      {review?.checks?.some((c) => c.status === 'PENDING') && (
        <p>
          {t('待核对的说明与预算保留在工程验收中。', 'Notes and budgets await project review.')}
        </p>
      )}
      {!!review?.questions?.length && (
        <p data-result="warning">
          {t('待补充', 'Unanswered')} ·{' '}
          {review.questions.map(({ domain }) => labels[domain]?.[0] ?? domain).join(' / ')}
        </p>
      )}
      {!!review?.checks?.length && (
        <table aria-label={t('需求核对', 'Requirement checks')}>
          <thead>
            <tr>
              <th>{t('条件', 'Requirement')}</th>
              <th>{t('约束', 'Priority')}</th>
              <th>{t('目标', 'Target')}</th>
              <th>{t('实测', 'Actual')}</th>
              <th>{t('结果', 'Status')}</th>
            </tr>
          </thead>
          <tbody>
            {review.checks.map((c, i) => (
              <tr key={i}>
                <td>
                  {labels[c.domain]?.[0] ?? c.domain} ·{' '}
                  {c.key === 'note' ? t('说明', 'Note') : names[c.key] || c.key}
                </td>
                <td>{levelLabel(c.state) || c.state}</td>
                <td>{c.key === 'nets' ? netList(c.target) : display(c.target)}</td>
                <td>{measurement(c)}</td>
                <td
                  data-result={
                    c.status === 'PASS' ? 'satisfied' : c.status === 'HOLD' ? 'failed' : 'warning'
                  }
                >
                  {status[c.status] || c.status}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </section>
  );
}
