import { t } from './i18n';
import { maxCopper } from './stackup';

export function LayerCount({
  count,
  resize,
  disabled,
}: {
  count: number;
  resize: (n: number) => void;
  disabled?: boolean;
}) {
  return (
    <label>
      {t('铜层数', 'Copper layers')}
      <select disabled={disabled} value={count} onChange={(e) => resize(Number(e.target.value))}>
        {count % 2 !== 0 && (
          <option disabled value={count}>
            {count} · {t('原文件', 'Original')}
          </option>
        )}
        {Array.from({ length: maxCopper / 2 }, (_, i) => (
          <option key={i} value={2 * i + 2}>
            {2 * i + 2}
          </option>
        ))}
      </select>
    </label>
  );
}
