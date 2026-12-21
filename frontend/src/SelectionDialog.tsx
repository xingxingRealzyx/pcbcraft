import { t } from './i18n';
import { useState } from 'react';
import { boardLayers, trackOptions, type Doc, type Obj } from './model';
import { Dialog } from './shared';
export function SelectionDialog({
  doc,
  selected,
  mode,
  run,
  close,
}: {
  doc: Doc;
  selected: Obj[];
  mode: 'net' | 'layer';
  run: (updates: { id: string; changes: Record<string, unknown> }[]) => Promise<unknown>;
  close: () => void;
}) {
  const rows = selected.filter(o=>!o.locked).filter((o) =>
    mode === 'net'
      ? ['wire', 'pad', 'track', 'via', 'net_label', 'power', 'port'].includes(o.type)
      : 'layer' in o,
  );
  const mixed = new Set(rows.map(o=>o[mode]||'')).size>1;
  const [value, setValue] = useState(mixed?'':String(rows[0]?.[mode] || '')),
    [edited,setEdited] = useState(false),[busy,setBusy]=useState(false),
    [revision]=useState(doc.revision),
    [err, setErr] = useState('');
  const changes=rows.filter(o=>(o[mode]??'')!==value.trim());
  const stale=revision!==doc.revision;
  const change=(v:string)=>{setValue(v);setEdited(true);setErr('')};
  const ready=!busy&&!stale&&edited&&!!changes.length&&!!(mode==='net'||value.trim());
  const known = trackOptions(doc, mode);
  const options =
    known ??
    (mode === 'net'
      ? Array.from(new Set(doc.data.objects.flatMap((o) => (o.net ? [o.net] : []))))
      : boardLayers(doc).map((l) => (typeof l === 'string' ? l : l.name)));
  return (
    <Dialog title={mode === 'net' ? t('批量设置网络','Assign net to selection') : t('批量更改图层','Change layer of selection')} close={close}>
      <form
        onSubmit={async (e) => {
          e.preventDefault();
          if(!ready)return;
          setBusy(true);
          try {
            await run(changes.map((o) => ({ id: o.id, changes: { [mode]: value.trim() } })));
            close();
          } catch (e) {
            setErr(String(e));
          } finally {setBusy(false)}
        }}
      >
        <div className="dialog-body">
          <label>
            {mode === 'net' ? t('网络名称','Net name') : t('目标图层','Target layer')}
            {known ? (
              <select value={mixed&&!edited?'__mixed__':value} autoFocus onChange={(e) => change(e.target.value)}>
                {mixed&&!edited&&<option disabled value="__mixed__">{t('多个值','Mixed values')}</option>}
                {known.map((n) => (
                  <option key={n} value={n}>
                    {n || t('无网络','No net')}
                  </option>
                ))}
              </select>
            ) : (
              <>
                <input
                  value={value}
                  autoFocus
                  required={mode === 'layer'}
                  placeholder={mixed?t('多个值','Mixed values'):''}
                  list="selection-options"
                  onChange={(e) => change(e.target.value)}
                />
                <datalist id="selection-options">
                  {options.map((n) => (
                    <option key={n} value={n} />
                  ))}
                </datalist>
              </>
            )}
          </label>
          <small>{t('需修改','To change')} {edited?changes.length:0} / {rows.length}　·　{t('已排除','Excluded')} {selected.length-rows.length}</small>
          {stale&&<p role="alert">{t('文档已更改，请重新选择','Document changed. Select again.')}</p>}
          {err && <p className="alert">{err}</p>}
        </div>
        <footer>
          <button type="button" onClick={close}>
            {t('取消','Cancel')}
          </button>
          <button className="primary" disabled={!ready}>
            {t('应用','Apply')}
          </button>
        </footer>
      </form>
    </Dialog>
  );
}
