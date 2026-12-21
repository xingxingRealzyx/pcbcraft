import { t } from './i18n';
import { MM } from './model';
import './LandReview.css';

type Finding = {
  pad_id: string;
  field: string;
  message: string;
  actual_nm?: number | null;
  expected_nm?: number;
  actual?: string | null;
  expected?: string;
};

export type LandComparison = {
  status: 'match' | 'partial' | 'review' | 'unverified';
  blocking?: boolean;
  checked_pads: number;
  total_pads: number;
  findings: Finding[];
  source?: string | null;
  revision?: string | null;
  tolerance_nm?: number | null;
  reference_sha256?: string | null;
  unreferenced_pads?: string[];
  incomplete_pads?: string[];
};

// Older previews do not distinguish recommendations from blocking differences.
export function blocksCandidate(review?: LandComparison) {
  return review?.status === 'review' && review.blocking !== false;
}

function Differences({ findings }: { findings: Finding[] }) {
  const dimensions = findings.every((row) => row.actual_nm != null || row.expected_nm != null);
  const numericReference = findings.every((row) => row.expected_nm != null);
  const label: Record<string, string> = {
    length: t('单盘长', 'Pad length'),
    width: t('单盘宽', 'Pad width'),
    gap: t('内间隙', 'Inner gap'),
    span: t('外跨距', 'Outer span'),
    axis: t('排列方向', 'Pad axis'),
    pair_mm: t('双焊盘', 'Pad pair'),
    'size_mm[0]': t('焊盘宽', 'Pad width'),
    'size_mm[1]': t('焊盘高', 'Pad height'),
    'drill_mm[0]': t('孔宽', 'Hole width'),
    'drill_mm[1]': t('孔高', 'Hole height'),
    'xy_mm[0]': t('中心 X', 'Center X'),
    'xy_mm[1]': t('中心 Y', 'Center Y'),
    shape: t('形状', 'Shape'),
    mount: t('安装方式', 'Mount'),
    id: t('物理编号', 'Physical ID'),
  };
  return (
    <div className="parts-pins" tabIndex={0}>
      <table aria-label={t('封装差异', 'Land differences')}>
        <thead>
          <tr>
            <th>{t('焊盘')}</th>
            <th>{t('项目', 'Field')}</th>
            <th>
              {t('实际', 'Actual')}
              {dimensions && ' mm'}
            </th>
            <th>
              {t('原厂', 'Reference')}
              {numericReference && ' mm'}
            </th>
          </tr>
        </thead>
        <tbody>
          {findings.map((row) => (
            <tr key={row.pad_id + '/' + row.field} title={row.message}>
              <td>{row.pad_id}</td>
              <td>
                {label[row.field] ?? row.field}
                {!dimensions && (row.actual_nm != null || row.expected_nm != null) && ' (mm)'}
              </td>
              <td>
                {row.actual_nm == null ? (row.actual ?? t('缺失', 'Missing')) : row.actual_nm / MM}
              </td>
              <td>{row.expected_nm == null ? row.expected : row.expected_nm / MM}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

export function LandReview({ review }: { review: LandComparison }) {
  const { status, findings } = review;
  const count = findings.length;
  const outcome = {
    unverified: t('缺少参考，未核对', 'No reference, unchecked'),
    match: t('参考项一致', 'Reference matches'),
    partial: t('仅核对部分尺寸', 'Partial comparison'),
    review: blocksCandidate(review)
      ? t(
          `${count} 项差异，待复核`,
          `${count} ${count === 1 ? 'difference' : 'differences'} to review`,
        )
      : t(
          `${count} 项推荐尺寸差异`,
          `${count} ${count === 1 ? 'dimension differs' : 'dimensions differ'} from recommendations`,
        ),
  };
  return (
    <section className="land-review" data-status={status}>
      <header role="status">
        <strong>{t('原厂尺寸', 'Land reference')}</strong>
        <strong>{outcome[status]}</strong>
      </header>
      {status !== 'unverified' && (
        <>
          <div>
            {t('已核对', 'Checked')} {review.checked_pads} / {review.total_pads}{' '}
            {t('个焊盘及孔位', 'pads and holes')}
            {review.tolerance_nm != null && review.tolerance_nm > 0 && (
              <>
                {' '}
                · {t('公差', 'Tolerance')} ±{review.tolerance_nm / MM} mm
              </>
            )}
          </div>
          <details>
            <summary>
              {t('图纸', 'Drawing')} {review.revision} · {t('来源与摘要', 'Source and digest')}
            </summary>
            {review.source}
            <code>SHA-256 · {review.reference_sha256}</code>
            {!!review.unreferenced_pads?.length && (
              <div>
                {t('未列入参考的焊盘', 'Unreferenced pads')} · {review.unreferenced_pads.join(', ')}
              </div>
            )}
            {!!review.incomplete_pads?.length && (
              <div>
                {t('参考尺寸不全', 'Incomplete dimensions')} · {review.incomplete_pads.join(', ')}
              </div>
            )}
          </details>
          {count > 0 && <Differences findings={findings} />}
        </>
      )}
    </section>
  );
}
