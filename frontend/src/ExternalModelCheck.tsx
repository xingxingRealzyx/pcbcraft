import { useRef, useState } from 'react';
import { request } from './bridge';
import { t } from './i18n';
import type { Doc } from './model';

type Check = {
  sha256: string;
  entry_point: string;
  subcircuit_count: number;
  matched: number;
  pins_matched: boolean;
  symbol_pin_count: number;
  ports: {
    name: string;
    symbol_pin: string | null;
    symbol_name: string | null;
    net: string | null;
  }[];
  issue: { line: number; code: string } | null;
};
function describe(code: string) {
  const issues: Record<string, string> = {
    call_parameters: t('带参数的子电路调用', 'Parameterized subcircuit call'),
    call: t('子电路调用格式错误', 'Malformed subcircuit call'),
    unknown_call: t('未定义的子电路', 'Undefined subcircuit'),
    arity: t('调用端口数不匹配', 'Call pin count mismatch'),
    model: t('检查模型声明、类型与引用', 'Check model declaration, type and reference'),
    header: t('检查子电路名称和端口', 'Check the subcircuit name and ports'),
    duplicate: t('子电路重名', 'Duplicate subcircuit'),
    entry: t('未找到入口', 'Entry point not found'),
    identifier: t('器件名无效或重复', 'Invalid or duplicate element'),
    end: t('子电路结束标记不匹配', 'Unmatched subcircuit end'),
    forbidden: t('不支持该指令或激励源', 'Unsupported directive or source'),
    primitive: t('不支持该元件写法', 'Unsupported primitive syntax'),
    recursion: t('递归调用', 'Recursive call'),
    unused: t('包含与入口无关的子电路', 'Unreachable subcircuit'),
    limit: t('展开规模超限', 'Expansion limit exceeded'),
    continuation: t('续行缺少前文', 'Orphan continuation'),
    empty: t('空子电路', 'Empty subcircuit'),
  };
  return issues[code] ?? code;
}

export function ExternalModelCheck({ doc, references }: { doc: Doc; references: string[] }) {
  const parts = doc.data.objects.filter((o) => o.type === 'component' && o.name);
  const picker = useRef<HTMLInputElement>(null);
  const [ref, choose] = useState(references[0] || parts[0]?.name || '');
  const [entry, setEntry] = useState('');
  const [fileName, setName] = useState('');
  const [busy, wait] = useState(false);
  const [error, fail] = useState('');
  const [report, show] = useState<Check>();
  function clear() {
    fail('');
    show(undefined);
  }
  async function inspect(file: File) {
    clear();
    setName(file.name);
    if (file.size > 2 * 1024 * 1024) {
      fail(t('模型文件超过 2 MiB', 'The model exceeds 2 MiB'));
      return;
    }
    wait(true);
    try {
      const source = new TextDecoder('utf-8', { fatal: true, ignoreBOM: true }).decode(
        await file.arrayBuffer(),
      );
      show(
        await request<Check>('sheet.model_preflight', {
          document_id: doc.id,
          expected_revision: doc.revision,
          reference: ref,
          entry_point: entry.trim(),
          source,
        }),
      );
    } catch (e) {
      const message = e instanceof Error ? e.message : String(e);
      fail(
        e instanceof TypeError
          ? t('请使用 UTF-8 文本模型', 'Use a UTF-8 text model')
          : message === '器件位号不唯一'
            ? t(message, 'Duplicate component reference')
            : message,
      );
    } finally {
      wait(false);
    }
  }
  return (
    <details className="cs-external">
      <summary>{t('外部模型预检', 'External model preflight')}</summary>
      <p>
        {t(
          '只读取模型结构并与符号引脚核对。文件不会执行或入库。',
          'Checks structure and symbol pins only. No execution or library changes.',
        )}
      </p>
      <div className="cs-external-inputs">
        <label>
          {t('器件', 'Component')}
          <select
            value={ref}
            disabled={busy}
            onChange={(e) => {
              clear();
              choose(e.target.value);
            }}
          >
            {parts.map((p) => (
              <option key={p.id} value={p.name}>
                {p.name} · {String(p.value ?? '')}
              </option>
            ))}
          </select>
        </label>
        <label>
          {t('入口名称', 'Entry point')}
          <input
            value={entry}
            disabled={busy}
            placeholder={t('默认首个子电路', 'First subcircuit')}
            onChange={(e) => {
              clear();
              setEntry(e.target.value);
            }}
          />
        </label>
        <input
          type="file"
          ref={picker}
          hidden
          accept=".lib,.cir,.sp,.spice,.mod,.sub,.txt"
          disabled={busy}
          onChange={(e) => {
            const f = e.target.files?.[0];
            e.target.value = '';
            if (f) void inspect(f);
          }}
        />
        <button
          type="button"
          className="primary"
          disabled={!ref || busy}
          onClick={() => picker.current?.click()}
        >
          {busy ? t('核对中…', 'Checking…') : t('选择模型文件', 'Choose model')}
        </button>
      </div>
      {error && <p role="alert">{error}</p>}
      {report && (
        <div className="cs-model-check" aria-live="polite">
          <strong>
            {fileName} · {report.entry_point} · {report.subcircuit_count}{' '}
            {t('个子电路', 'subcircuits')}
          </strong>
          <div className={report.pins_matched ? 'ok' : 'issue'}>
            {t('引脚匹配', 'Pins matched')} {report.matched} / {report.ports.length}
            {report.ports.length !== report.symbol_pin_count &&
              ' · ' + t('符号引脚', 'Symbol pins') + ' ' + report.symbol_pin_count}
          </div>
          {report.issue ? (
            <div className="issue">
              {t('模型不兼容', 'Incompatible model')} ·{' '}
              {t('第 ' + report.issue.line + ' 行', 'Line ' + report.issue.line)} ·{' '}
              {describe(report.issue.code)}
            </div>
          ) : (
            <div className="ok">{t('结构支持', 'Structure supported')}</div>
          )}
          {!!report.ports.length && (
            <div className="cs-model-ports">
              <table>
                <thead>
                  <tr>
                    <th>{t('模型端口', 'Port')}</th>
                    <th>{t('符号引脚', 'Symbol pin')}</th>
                    <th>{t('网络', 'Net')}</th>
                  </tr>
                </thead>
                <tbody>
                  {report.ports.map((port, i) => (
                    <tr key={i}>
                      <td>{port.name}</td>
                      <td>
                        {port.symbol_pin ? (
                          [port.symbol_pin, port.symbol_name].filter(Boolean).join(' · ')
                        ) : (
                          <span className="issue">{t('需复核', 'Review')}</span>
                        )}
                      </td>
                      <td>{port.net || '—'}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
          <small>SHA-256　{report.sha256}</small>
          <small>
            {t(
              '仍需器件库复核与电路检查，未运行仿真。',
              'Library review and circuit checks required. No simulation run.',
            )}
          </small>
        </div>
      )}
    </details>
  );
}
