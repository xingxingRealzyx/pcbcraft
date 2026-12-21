import { useState } from 'react';
import { t } from './i18n';
import type { Summary } from './PartDetails';
import { Icon } from './shared';

type Folder = {
  path: string;
  name: string;
  count: number;
  children: Map<string, Folder>;
};

// null selects the whole library. An empty path contains legacy, uncategorised parts.
export function categoryOf(item: Summary) {
  return (item.category ?? '')
    .split('/')
    .map((name) => name.trim())
    .filter(Boolean)
    .join('/');
}

export function foldersFor(items: Summary[]) {
  const root: Folder = { path: '', name: '', count: items.length, children: new Map() };
  const paths = new Set<string>();
  for (const item of items) {
    let folder = root;
    for (const name of categoryOf(item).split('/')) {
      const path = folder.path ? folder.path + '/' + name : name;
      if (!folder.children.has(name)) {
        folder.children.set(name, { path, name, count: 0, children: new Map() });
        paths.add(path);
      }
      folder = folder.children.get(name)!;
      folder.count++;
    }
  }
  return { root, paths };
}

export function PartFolders({
  root,
  selected,
  select,
}: {
  root: Folder;
  selected: string | null;
  select: (path: string | null) => void;
}) {
  const [opened, setOpened] = useState(new Set<string>());
  const expand = (path: string, on: boolean) => {
    setOpened((prev) => {
      const next = new Set(prev);
      if (on) next.add(path);
      else next.delete(path);
      return next;
    });
  };
  function branch(folder: Folder, depth: number) {
    const { path, count, children } = folder;
    const name = folder.name ? t(folder.name) : t('未分类', 'Uncategorized');
    const open = opened.has(path);
    const active = selected === path;
    return (
      <li key={path}>
        <div
          className="parts-folder"
          data-active={active}
          style={{ paddingLeft: Math.min(depth, 4) * 14 }}
        >
          {children.size > 0 && (
            <button
              className="parts-disclosure"
              aria-expanded={open}
              aria-label={(open ? t('收起', 'Collapse') : t('展开', 'Expand')) + ' ' + name}
              onClick={() => expand(path, !open)}
            >
              <Icon name={open ? 'ui/chevron-down' : 'ui/chevron-right'} size={12} />
            </button>
          )}
          <button
            aria-pressed={active}
            title={path || name}
            onClick={() => {
              if (children.size) expand(path, true);
              select(path);
            }}
          >
            <Icon name={active || open ? 'ui/folder-open' : 'ui/folder'} size={15} />
            <span>{name}</span>
            <small>{count}</small>
          </button>
        </div>
        {open && children.size > 0 && (
          <ul>{Array.from(children.values(), (child) => branch(child, depth + 1))}</ul>
        )}
      </li>
    );
  }
  return (
    <nav className="parts-folders" aria-label={t('器件分类', 'Categories')}>
      <h3>{t('器件分类', 'Categories')}</h3>
      <div className="parts-folder" data-active={selected === null}>
        <button aria-pressed={selected === null} onClick={() => select(null)}>
          <Icon name="ui/boxes" size={15} />
          <span>{t('全部器件', 'All parts')}</span>
          <small>{root.count}</small>
        </button>
      </div>
      <ul>{Array.from(root.children.values(), (child) => branch(child, 0))}</ul>
    </nav>
  );
}
