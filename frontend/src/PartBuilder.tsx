import { useState } from 'react';
import { openFile, request, saveFile } from './bridge';
import { t } from './i18n';
import type { Diagnostic } from './model';
import { Details, type Part } from './PartDetails';
import { blocksCandidate, LandReview } from './LandReview';
import { safeFilename } from './PartLibrary';
import { Dialog, Diagnostics, Icon } from './shared';
import { CorrectionFields, type Correction } from './Manufacturing';
import './PartBuilder.css';

type Format = 'pcbcraft' | 'easyeda' | 'kicad';
type Sources = {
  path?: string;
  symbol_path?: string;
  footprint_path?: string;
  land_reference_path?: string;
};
type Origin = {
  library_id?: string;
  revision?: string;
  manufacturer?: string;
  lcsc?: string;
  mpn?: string;
  assembly?: Correction & { mount?: 'smt' | 'exclude' };
};
type Draft = Sources & { format: Format; part_id: string; symbol_name?: string; origin?: Origin };
type Mapping = Record<string, string>;
type Item = Draft & { mapping?: Record<string, string[]>; expected_model_key: string };
type Output = { path: string; sha256: string; diagnostics?: Diagnostic[] };
const initial = (format: Format): Draft => ({ format, part_id: '' });
const basename = (path: string) => path.split(/[\\/]/).pop() || path;

export function PartBuilder({
  close,
  inspect,
}: {
  close: () => void;
  inspect: (path: string) => void;
}) {
  const [libraryId, setLibraryId] = useState('');
  const [items, setItems] = useState<Item[]>([]);
  const [draft, setDraft] = useState<Draft>(initial('pcbcraft'));
  const [names, setNames] = useState<string[]>([]);
  const [model, setModel] = useState<Part>();
  const [mapping, setMapping] = useState<Mapping>({});
  const [changed, setChanged] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [result, setResult] = useState<Output>();
  const formats = {
    pcbcraft: t('原生器件', 'Native part'),
    easyeda: t('立创 EDA', 'EasyEDA'),
    kicad: 'KiCad',
  };
  const native = draft.format === 'pcbcraft';
  const easy = draft.format === 'easyeda';
  const archive = easy && draft.symbol_path?.toLowerCase().endsWith('.elibz');
  const pro =
    easy &&
    [draft.symbol_path, draft.footprint_path].some((path) => path && /\.(esym|efoo)$/i.test(path));
  const proPair =
    draft.symbol_path?.toLowerCase().endsWith('.esym') &&
    draft.footprint_path?.toLowerCase().endsWith('.efoo');
  const id = draft.part_id.trim();
  const duplicate = items.some((item) => item.part_id === id);
  const easyReady = archive ? !draft.footprint_path : pro ? proPair : draft.symbol_path;
  const ready = id && !duplicate && (native ? draft.path : easy ? easyReady : draft.footprint_path);
  const pending = !!(
    draft.origin ||
    id ||
    draft.path ||
    draft.footprint_path ||
    draft.symbol_path ||
    draft.land_reference_path
  );
  const review = changed ? undefined : model?.land_review;
  const conflict = blocksCandidate(review);
  const addable = ready && model?.model_key && !model.mapping_error && !changed && !conflict;
  const pendingNote = conflict
    ? t('请复核原厂尺寸或清空输入。', 'Review the land differences or clear the input.')
    : addable && review?.status === 'review'
      ? t(
          '可加入候选，正式发布仍需审核。',
          'You can add this part as a candidate. Publication still requires review.',
        )
      : t('请加入当前器件或清空输入。', 'Add the current part or clear its input.');
  const buildable = !busy && !pending && libraryId.trim() && items.length;
  function update(next: Draft, keepMapping = false) {
    setDraft(next);
    setResult(undefined);
    setError('');
    if (!keepMapping) setMapping({});
    setChanged(false);
    setModel(undefined);
    if (next.symbol_path !== draft.symbol_path || next.format !== draft.format) setNames([]);
  }
  async function run(action: () => Promise<void>) {
    if (busy) return;
    setBusy(true);
    setError('');
    try {
      await action();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }
  function source(key: keyof Sources, label: string, extension: string) {
    function change(path?: string) {
      const next = { ...draft, [key]: path };
      if (key === 'symbol_path') delete next.symbol_name;
      if (!path) delete next[key];
      update(next, key === 'land_reference_path');
    }
    return (
      <div className="candidate-source">
        <span>{label}</span>
        <button
          aria-label={label}
          title={draft[key]}
          onClick={() =>
            run(async () => {
              const file = await openFile(label + ' · ' + extension);
              if (file) change(file);
            })
          }
        >
          <span>{draft[key] ? basename(draft[key]) : extension}</span>
          <Icon name="ui/folder-open" />
        </button>
        {draft[key] && (
          <button aria-label={t('移除') + ' · ' + label} onClick={() => change()}>
            <Icon name="ui/x" />
          </button>
        )}
      </div>
    );
  }
  function updateOrigin(origin: Origin) {
    const data = Object.fromEntries(
      Object.entries(origin).filter(([, v]) => v !== undefined && v !== ''),
    );
    const next = { ...draft };
    if (Object.keys(data).length) next.origin = data;
    else delete next.origin;
    setDraft(next);
    setError('');
    setChanged(true);
    setResult(undefined);
  }
  function inputs() {
    const fields = { ...draft, part_id: id };
    if (native || !Object.keys(mapping).length) return fields;
    return {
      ...fields,
      mapping: Object.fromEntries(
        Object.entries(mapping).map(([pin, value]) => [
          pin,
          value
            .split(/[,，]/)
            .map((s) => s.trim())
            .filter(Boolean),
        ]),
      ),
    };
  }
  async function preview() {
    if (!ready) return;
    setChanged(true);
    const out = await request<Part | { symbol_names: string[] }>('parts.import', {
      ...inputs(),
      preview: true,
    });
    if ('symbol_names' in out) {
      setNames(out.symbol_names);
      update({ ...draft, symbol_name: out.symbol_names[0] });
      return;
    }
    setModel(out);
    setChanged(false);
    if (out.mapping_error) setError(out.mapping_error);
    else if (!out.model_key)
      setError(
        t('缺少候选模型标识，请重新预览。', 'Preview the part again to obtain a model key.'),
      );
  }
  function add() {
    if (!model || !addable) return;
    setItems([...items, { ...inputs(), expected_model_key: model.model_key }]);
    update(initial(draft.format));
  }
  async function build(ext: 'IntLib' | 'PcbPart') {
    if (!buildable || (ext === 'PcbPart' && items.length !== 1)) return;
    const name = ext === 'PcbPart' ? items[0].part_id : libraryId.trim();
    const path = await saveFile(safeFilename(name) + '.' + ext);
    if (!path) return;
    if (!path.toLowerCase().endsWith('.' + ext.toLowerCase()))
      throw Error(t('请使用文件扩展名', 'Use file extension') + ' .' + ext);
    setResult(undefined);
    setResult(await request<Output>('parts.build', { path, library_id: libraryId.trim(), items }));
  }
  return (
    <Dialog
      title={t('制作候选库', 'Build candidate library')}
      wide
      variant="parts"
      badge={t('候选文件　/　未启用', 'Candidate file　/　Inactive')}
      close={() => !busy && close()}
    >
      <div className="part-builder" aria-busy={busy}>
        <fieldset disabled={busy}>
          <legend>
            <Icon name="ui/files" /> {t('器件来源', 'Part source')}
          </legend>
          <div className="candidate-formats">
            {(Object.keys(formats) as Format[]).map((format) => (
              <button
                key={format}
                aria-pressed={format === draft.format}
                onClick={() => {
                  if (format !== draft.format)
                    update({ ...initial(format), part_id: draft.part_id });
                }}
              >
                {formats[format]}
              </button>
            ))}
          </div>
          <p className="candidate-instructions">
            {native
              ? t(
                  '填写文件内原有的器件标识。集成库按标识提取单件。',
                  'Use the original part ID. An integrated library supplies one matching component.',
                )
              : easy
                ? t(
                    '标准版使用单器件 JSON，含 packageDetail 时可省略封装文件。专业版选择 .elibz 库归档，或配套的 .esym 和 .efoo。',
                    'Use Standard single-part JSON, with a separate footprint unless packageDetail is included. For Pro, select one .elibz library or matching .esym and .efoo files.',
                  )
                : t(
                    '选择封装与符号库。省略符号时根据焊盘生成引脚，需核对电气属性。',
                    'Choose a footprint and symbol library. If the symbol is omitted, review the generated pins and electrical types.',
                  )}
          </p>
          {native ? (
            source('path', t('选择原生器件', 'Choose native part'), '.PcbPart / .IntLib')
          ) : (
            <>
              {source(
                'symbol_path',
                t('选择符号库'),
                easy ? '.json / .esym / .elibz' : '.kicad_sym',
              )}
              {(!archive || draft.footprint_path) &&
                source('footprint_path', t('选择封装'), easy ? '.json / .efoo' : '.kicad_mod')}
            </>
          )}
          {source(
            'land_reference_path',
            t('原厂尺寸（可选）', 'Land reference (optional)'),
            archive || draft.path?.toLowerCase().endsWith('.intlib')
              ? t('选择 .land.json', 'Choose .land.json')
              : t('自动匹配同名 .land.json', 'Auto-detect matching .land.json'),
          )}
          {archive && draft.footprint_path && (
            <p className="part-library-warning">
              {t(
                '请移除单独的封装文件，.elibz 只读取归档内的封装。',
                'Remove the separate footprint. An .elibz library uses its own footprints.',
              )}
            </p>
          )}
          {!archive && pro && !proPair && (
            <p className="part-library-warning">
              {t(
                '专业版需要符号 .esym 和封装 .efoo。',
                'Pro requires a .esym symbol and a .efoo footprint.',
              )}
            </p>
          )}
          {names.length > 0 && (
            <label>
              {t('库内符号')}
              <select
                value={draft.symbol_name}
                onChange={(e) => update({ ...draft, symbol_name: e.target.value })}
              >
                {names.map((name) => (
                  <option key={name}>{name}</option>
                ))}
              </select>
            </label>
          )}
          <label>
            {t('器件标识', 'Part ID')}
            <input
              value={draft.part_id}
              onChange={(e) => update({ ...draft, part_id: e.target.value })}
            />
          </label>
          {!native && (
            <details className="candidate-smt">
              <summary>{t('物料与贴装', 'Part and assembly')}</summary>
              <small>
                {t(
                  '声明物料时请填写来源库标识和版本。核对原厂尺寸还需制造商和制造商料号。',
                  'Include the source library and revision with part or placement data. For a land reference, also enter the manufacturer and MPN.',
                )}
              </small>
              {(['library_id', 'revision', 'manufacturer', 'mpn', 'lcsc'] as const).map((k, i) => (
                <label key={k}>
                  {
                    [
                      t('来源库标识', 'Source library ID'),
                      t('来源版本', 'Source revision'),
                      t('制造商', 'Manufacturer'),
                      t('制造商料号', 'MPN'),
                      t('立创料号', 'LCSC part number'),
                    ][i]
                  }
                  <input
                    value={draft.origin?.[k] ?? ''}
                    placeholder={k === 'lcsc' ? 'C…' : undefined}
                    onChange={(e) => updateOrigin({ ...draft.origin, [k]: e.target.value })}
                  />
                </label>
              ))}
              <label>
                {t('贴装方式', 'Mounting')}
                <select
                  value={draft.origin?.assembly?.mount ?? ''}
                  onChange={(e) => {
                    const assembly = { ...draft.origin?.assembly };
                    if (e.target.value === 'exclude')
                      updateOrigin({ ...draft.origin, assembly: { mount: 'exclude' } });
                    else {
                      if (e.target.value === 'smt') assembly.mount = 'smt';
                      else delete assembly.mount;
                      updateOrigin({
                        ...draft.origin,
                        assembly: Object.keys(assembly).length ? assembly : undefined,
                      });
                    }
                  }}
                >
                  <option value="">{t('跟随焊盘与钢网', 'Follow lands and stencil')}</option>
                  <option value="smt">SMT</option>
                  <option value="exclude">{t('不贴装', 'Do not place')}</option>
                </select>
              </label>
              {draft.origin?.assembly?.mount !== 'exclude' && (
                <CorrectionFields
                  value={draft.origin?.assembly ?? {}}
                  change={(assembly) =>
                    updateOrigin({
                      ...draft.origin,
                      assembly: Object.keys(assembly).length ? assembly : undefined,
                    })
                  }
                />
              )}
            </details>
          )}
          {duplicate && (
            <p role="alert">
              {t('此标识已在候选列表中。', 'This ID is already in the candidate list.')}
            </p>
          )}
          <div className="candidate-actions">
            <button className="primary" disabled={!ready} onClick={() => run(preview)}>
              <Icon name="ui/eye" />
              {t('预览映射')}
            </button>
            <button disabled={!pending} onClick={() => update(initial(draft.format))}>
              {t('清空输入', 'Clear input')}
            </button>
          </div>
        </fieldset>
        <fieldset disabled={busy} className="candidate-preview">
          <legend>
            <Icon name="ui/component" />
            {t('封装与引脚映射', 'Footprint and pin mapping')}
          </legend>
          {model ? (
            <>
              {review && <LandReview key={review.reference_sha256} review={review} />}
              <Details
                part={model}
                edit={
                  native
                    ? undefined
                    : {
                        mapping,
                        change: (pin, value) => {
                          setMapping({ ...mapping, [pin]: value });
                          setChanged(true);
                          setError('');
                        },
                      }
                }
              />
              {changed && (
                <p className="candidate-warning" role="status">
                  <Icon name="ui/triangle-alert" />
                  {t('映射已修改，请重新预览。', 'Mapping changed. Preview again.')}
                </p>
              )}
              <button className="primary candidate-add" disabled={!addable} onClick={add}>
                <Icon name="ui/plus" />
                {t('加入候选', 'Add to candidates')}
              </button>
            </>
          ) : (
            <div className="candidate-empty">
              <Icon name="ui/component" size={44} />
              {t(
                '预览映射后，在此核对封装与引脚。',
                'Preview the mapping to inspect the footprint and pins.',
              )}
            </div>
          )}
        </fieldset>
        <fieldset disabled={busy}>
          <legend>
            <Icon name="ui/list-checks" />
            {t('待审核器件', 'Candidates')} · {items.length}
          </legend>
          <label>
            {t('库标识', 'Library ID')}
            <input
              value={libraryId}
              onChange={(e) => {
                setLibraryId(e.target.value);
                setResult(undefined);
              }}
            />
          </label>
          <div className="candidate-list">
            {!items.length && (
              <p className="parts-note">
                {pending
                  ? pendingNote
                  : t(
                      '先预览引脚和焊盘，再将器件加入列表。',
                      'Preview pins and pads before adding each part.',
                    )}
              </p>
            )}
            {items.map((item, i) => (
              <div key={item.part_id}>
                <div>
                  <strong>{item.part_id}</strong>
                  <span>
                    {formats[item.format]} ·{' '}
                    {item.symbol_name ||
                      basename(item.path || item.symbol_path || item.footprint_path || '')}
                  </span>
                </div>
                <button
                  aria-label={t('移除') + ' · ' + item.part_id}
                  onClick={() => {
                    setItems(items.filter((_, j) => i !== j));
                    setResult(undefined);
                    setError('');
                  }}
                >
                  <Icon name="ui/x" />
                </button>
              </div>
            ))}
          </div>
          <p className="parts-note">
            {t(
              '写入时会重读源文件并核对指纹。单个器件可以另存为 .PcbPart。',
              'Files are read and fingerprints checked again on write. Save one component as a .PcbPart.',
            )}
          </p>
          <p>
            {t(
              '候选文件不会启用。请复核 .IntLib 并发布到自有 GitHub 仓库，再从选件器同步。',
              'Candidates stay inactive. Review and publish the .IntLib to your GitHub repository, then sync in the parts picker.',
            )}
          </p>
          {!!items.length && pending && <p className="part-library-warning">{pendingNote}</p>}
          {result && (
            <div className="candidate-result">
              <strong role="status">{t('已写入候选文件', 'Candidate file saved')}</strong>
              <code>{result.path}</code>
              <code>SHA-256 · {result.sha256}</code>
              {result.path.toLowerCase().endsWith('.intlib') && (
                <button onClick={() => inspect(result.path)}>
                  {t('查看候选库', 'Inspect candidate library')}
                </button>
              )}
              {!!result.diagnostics?.length && <Diagnostics items={result.diagnostics} />}
            </div>
          )}
        </fieldset>
      </div>
      {error && (
        <div role="alert" className="parts-error candidate-error">
          {error}
        </div>
      )}
      <footer>
        <button onClick={close} disabled={busy}>
          {t('关闭')}
        </button>
        <button
          disabled={!buildable || items.length !== 1}
          onClick={() => run(() => build('PcbPart'))}
        >
          <Icon name="ui/file" />
          {t('另存单件', 'Save part')} · .PcbPart
        </button>
        <button
          className="primary"
          disabled={!buildable}
          onClick={() => run(() => build('IntLib'))}
        >
          <Icon name="ui/boxes" />
          {t('生成候选库', 'Build library')} · .IntLib
        </button>
      </footer>
    </Dialog>
  );
}
