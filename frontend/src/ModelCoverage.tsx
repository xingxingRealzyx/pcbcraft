import { ExternalModelCheck } from './ExternalModelCheck';
import { useState } from 'react';
import { request } from './bridge';
import { t } from './i18n';
import type { Doc } from './model';

type Item = {
  id: string;
  reference: string;
  value: string;
  status: 'nominal' | 'spice' | 'review' | 'dnp';
  nets?: string[];
  reason?: string;
  model?: { entry_point: string; ports: { name: string; symbol_pin: string }[] };
};
type Coverage = {
  items: Item[];
  counts: Record<Item['status'], number>;
  configured: boolean;
  library_error?: string;
};
export function ModelCoverage({
  doc,
  references,
  locate,
}: {
  doc: Doc;
  references: string[];
  locate: (id: string, name: string) => void;
}) {
  const [busy, wait] = useState(false);
  const [error, fail] = useState('');
  const [report, show] = useState<Coverage>();
  async function check() {
    wait(true);
    fail('');
    show(undefined);
    try {
      show(
        await request<Coverage>('sheet.model_coverage', {
          document_id: doc.id,
          expected_revision: doc.revision,
          references,
        }),
      );
    } catch (e) {
      fail(String(e));
    } finally {
      wait(false);
    }
  }
  const labels = {
    nominal: t('标称值', 'Nominal'),
    spice: 'SPICE',
    review: t('需复核', 'Review'),
    dnp: t('不装', 'DNP'),
  };
  return (
    <div className="cs-coverage">
      <div className="cs-heading">
        <strong>{t('模型覆盖', 'Model coverage')}</strong>
        <button type="button" disabled={busy} onClick={check}>
          {t('检查器件模型', 'Check component models')}
        </button>
      </div>
      <ExternalModelCheck doc={doc} references={references} />
      {error && <p role="alert">{error}</p>}
      {report && (
        <>
          <p role="status">
            {(Object.keys(labels) as Item['status'][])
              .map((k) => labels[k] + ' ' + report.counts[k])
              .join('   ·   ')}
          </p>
          {report.library_error && <p className="cs-note">{report.library_error}</p>}
          {!report.configured && <p>{t('未配置 SPICE 模型库', 'SPICE library not configured')}</p>}
          {report.items.map((item) => (
            <button
              key={item.id}
              className={'cs-binding ' + item.status}
              onClick={() => locate(item.id, item.reference)}
            >
              <strong>
                {item.reference} · {item.value}
              </strong>
              <span>
                {labels[item.status]} {item.model?.entry_point}
              </span>
              {item.model && (
                <small>
                  {item.model.ports
                    .map((p, i) => p.name + ' → ' + p.symbol_pin + ' (' + item.nets?.[i] + ')')
                    .join('   ·   ')}
                </small>
              )}
              {item.reason && <small>{item.reason}</small>}
            </button>
          ))}
          <p>
            {t(
              '选择器件以定位。模型检查不替代电路预检。',
              'Select a part to locate it. Run circuit preflight separately.',
            )}
          </p>
        </>
      )}
    </div>
  );
}
