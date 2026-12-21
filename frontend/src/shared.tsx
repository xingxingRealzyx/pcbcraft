import { t } from './i18n';
import { useEffect, useRef, type ReactNode } from 'react';
import type { Diagnostic } from './model';
export function Icon({ name, size = 17 }: { name: string; size?: number }) {
  return (
    <img
      className="icon"
      aria-hidden="true"
      draggable="false"
      alt=""
      width={size}
      height={size}
      src={'/icons/' + name + '.svg'}
    />
  );
}
export function ToolButton({
  icon,
  label,
  onClick,
  disabled,
  active,
  shortcut,
}: {
  icon: string;
  label: string;
  onClick: () => void;
  disabled?: boolean;
  active?: boolean;
  shortcut?: string;
}) {
  return (
    <button
      className={'tool-button' + (active ? ' active' : '')}
      type="button"
      aria-pressed={active}
      aria-label={t(label)}
      title={t(label) + (shortcut ? '  ' + shortcut : '')}
      onClick={onClick}
      disabled={disabled}
    >
      <Icon name={icon} />
      <span>{t(label)}</span>
    </button>
  );
}
export function Dialog({
  title,
  children,
  close,
  wide = false,
  header,
  variant,
  badge,
  icon = 'ui/boxes',
}: {
  title: string;
  children: ReactNode;
  close: () => void;
  wide?: boolean;
  header?: ReactNode;
  variant?: 'parts';
  badge?: ReactNode;
  icon?: string;
}) {
  const ref = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    const d = ref.current;
    d?.showModal();
    return () => d?.close();
  }, []);
  return (
    <dialog
      className={'dialog' + (wide ? ' wide' : '') + (variant ? ' dialog-' + variant : '')}
      ref={ref}
      onCancel={(e) => {
        e.preventDefault();
        close();
      }}
      aria-label={t(title)}
    >
      <div className="dialog-head">
        {variant === 'parts' && (
          <span className="parts-symbol">
            <Icon name={icon} size={19} />
          </span>
        )}
        {header ?? <h2>{t(title)}</h2>}
        {badge && <div className="parts-badge">{badge}</div>}
        <button className="icon-button" aria-label={t('关闭')} onClick={close}>
          <Icon name="ui/x" />
        </button>
      </div>
      {children}
    </dialog>
  );
}
export function Diagnostics({
  items,
  onSelect,
  onLocate,
  canLocate,
  locateDisabled,
}: {
  items: (Diagnostic & { original?: string })[];
  onSelect?: (id: string) => void;
  onLocate?: (diagnostic: Diagnostic) => void;
  canLocate?: (diagnostic: Diagnostic) => boolean;
  locateDisabled?: boolean;
}) {
  if (!items.length)
    return (
      <div className="check-pass">
        <Icon name="ui/circle-check" />
        {t('检查通过')}
      </div>
    );
  return (
    <ul className="diagnostics">
      {items.map((d, i) => (
        <li
          key={i}
          className={d.severity === 'info' ? 'note' : d.severity === 'warning' ? 'warn' : 'error'}
        >
          {d.severity !== 'info' && (
            <Icon name={'ui/' + (d.severity === 'warning' ? 'triangle-alert' : 'circle-alert')} />
          )}
          <div>
            <code>{d.code}</code>
            <div title={d.original !== d.message ? d.original : undefined}>{d.message}</div>
            {d.path && <small>{d.path}</small>}
          </div>
          {onLocate && canLocate?.(d) ? (
            <button disabled={locateDisabled} onClick={() => onLocate(d)}>
              {t('定位')}
            </button>
          ) : d.object_id && onSelect ? (
            <button onClick={() => onSelect(d.object_id!)}>{t('定位')}</button>
          ) : null}
        </li>
      ))}
    </ul>
  );
}
export function DataRow({ name, value }: { name: string; value: ReactNode }) {
  return (
    <div className="data-row">
      <span>{t(name)}</span>
      <div>{value}</div>
    </div>
  );
}
