import { useEffect, useState } from 'react';
import { request } from './bridge';
import { t } from './i18n';
import { type Diagnostic, type Doc, docIcon, types } from './model';
import { Dialog, Diagnostics, Icon } from './shared';
import './PartLibrary.css';

export function safeFilename(id: string) {
  return id.replace(/[\\/:*?"<>|]/g, '_').replace(/^\.+/, '_');
}

export type LibraryIdentity = { library_id: string; revision: string; sha256: string };
export type LibraryState = {
  managed_by: 'github' | 'local';
  repository?: string;
  commit?: string;
  library: LibraryIdentity | null;
};

export function Repository({
  source,
  sync,
  busy,
  disabled,
  build,
  status,
}: {
  source?: LibraryState;
  sync?: () => void;
  busy?: boolean;
  disabled?: boolean;
  build?: () => void;
  status?: string;
}) {
  const local = source?.managed_by === 'local';
  if (local && !build) return null;
  return (
    <div className="part-library-remote" aria-busy={busy}>
      <Icon name={local ? 'ui/database' : 'ui/git-branch'} size={18} />
      {local ? (
        <div>{source.library?.library_id || t('本地器件库', 'Local library')}</div>
      ) : (
        <div>
          <span>{t('器件库仓库', 'Library repository')}</span>
          <code>{source?.repository || 'https://github.com/xingxingRealzyx/pcbcraft-library'}</code>
          {source?.commit && (
            <>
              <span>{t('提交', 'Commit')}</span>
              <code>{source.commit}</code>
            </>
          )}
        </div>
      )}
      {status && <strong role="status">{status}</strong>}
      {sync && !local && (
        <button disabled={busy || disabled} onClick={sync}>
          <Icon name="ui/git-branch" />
          {busy ? t('正在同步…', 'Syncing…') : t('同步器件库', 'Sync library')}
        </button>
      )}
      {build && (
        <button disabled={disabled || busy} onClick={build}>
          <Icon name="ui/boxes" />
          {t('制作候选库', 'Build candidate library')}
        </button>
      )}
    </div>
  );
}

export function Publication({ doc, notify }: { doc: Doc; notify: (text: string) => void }) {
  const [state, setState] = useState<LibraryState>();
  const [error, setError] = useState('');
  useEffect(() => {
    let active = true;
    queueMicrotask(() => {
      if (!active) return;
      request<LibraryState>('parts.list', { document_id: doc.id, expected_revision: doc.revision })
        .then((r) => {
          if (active) {
            setState(r);
            setError('');
          }
        })
        .catch((e) => {
          if (active) {
            setState(undefined);
            setError(String(e));
          }
        });
    });
    return () => {
      active = false;
    };
  }, [doc.id, doc.revision]);
  if (!state && !error) return <span role="status">{t('读取自有库…', 'Loading library…')}</span>;
  if (state?.managed_by === 'local')
    return doc.kind === 'intlib' ? <InstallLibrary path={doc.path} notify={notify} /> : null;
  return (
    <div className="part-library-candidate">
      <strong>{t('仅使用自有库', 'Only your own library')}</strong>
      <p>
        {t(
          '本地编译生成候选 .IntLib。请审核后发布到 GitHub，再从选件器同步。打开文件不会启用它。',
          'Local builds produce candidate .IntLib files. Review and publish to GitHub, then sync from the parts picker. Opening a file does not activate it.',
        )}
      </p>
      <Repository source={state} />
      {error && <p role="alert">{error}</p>}
    </div>
  );
}

type Preview = LibraryIdentity & {
  current_sha256: string;
  total: number;
  installed: boolean;
  diagnostics: Diagnostic[];
};
export type LibrarySetup = {
  build: () => void;
  create: (kind: 'schlib' | 'pcblib' | 'libpkg') => void;
  open: () => void;
  opened: Doc[];
  activate: (doc: Doc) => void;
};

export function SetupLibrary({
  setup,
  source,
  busy,
  sync,
}: {
  setup: LibrarySetup;
  source?: LibraryState;
  busy: boolean;
  sync: () => void;
}) {
  const local = source?.managed_by === 'local';
  return (
    <>
      <Repository source={source} sync={sync} busy={busy} build={setup.build} />
      <div className="dialog-body part-library-setup">
        <h3>
          <Icon name="ui/database" />
          <span>
            {source?.library
              ? t('自有库没有器件', 'The active library is empty')
              : local
                ? t('尚未配置自有库', 'No library configured')
                : t('暂无可用的自有库', 'No published library available')}
          </span>
        </h3>
        <p>
          {t(
            '仅使用自有库。也可从空白符号库和封装库开始设计。',
            'Only your own library is used. You can also author new symbols and footprints from scratch.',
          )}
        </p>
        {!local && (
          <p className="part-library-tip">
            {t(
              '所有项目共用已同步的发布版本。候选文件须审核发布后才能同步。',
              'All projects share the synced revision. Review and publish candidates before syncing.',
            )}
          </p>
        )}
        <h3>{t('从空白库开始', 'Author a library from scratch')}</h3>
        <ol>
          <li>
            <div>
              <b>{t('创建源库', 'Create source libraries')}</b>
              {t(
                '创建两种源库，绘制并保存符号和封装。',
                'Create and save the symbol and footprint libraries.',
              )}
            </div>
            <div className="part-library-actions">
              {(['schlib', 'pcblib'] as const).map((kind) => (
                <button key={kind} onClick={() => setup.create(kind)}>
                  <Icon name={docIcon(kind)} />
                  {t(types[kind].title)} · .{types[kind].ext}
                </button>
              ))}
            </div>
          </li>
          <li>
            <div>
              <b>{t('检查和编译', 'Validate and build')}</b>
              {t(
                '在库工程中添加源库，检查引脚映射，编译 .IntLib。',
                'Add both sources to a library project, check pin mappings and compile the .IntLib.',
              )}
            </div>
            <div className="part-library-actions">
              <button onClick={() => setup.create('libpkg')}>
                <Icon name={docIcon('libpkg')} />
                {t('新建集成库工程', 'New library project')} · .LibPkg
              </button>
            </div>
          </li>
          <li>
            <div>
              <b>{t('审核候选文件', 'Review candidates')}</b>
              {local
                ? t(
                    '打开集成库，选择「设为唯一器件库」，核对后确认。',
                    'Open the .IntLib, choose “Set as sole parts library” and confirm the preview.',
                  )
                : t(
                    '审核候选 .IntLib，发布到上面的 GitHub 仓库后再同步。打开本地文件只能查看。',
                    'Review the candidate .IntLib, publish it to the GitHub repository above, then sync. Local files open for inspection only.',
                  )}
            </div>
            <div className="part-library-actions">
              <button className={local ? 'primary' : undefined} onClick={setup.open}>
                <Icon name="ui/folder-open" />
                {t('打开集成库', 'Open integrated library')}
              </button>
              {setup.opened.map((doc) => (
                <button
                  key={doc.id}
                  title={doc.path || doc.name}
                  onClick={() => setup.activate(doc)}
                >
                  <Icon name={docIcon('intlib')} />
                  {doc.name}
                </button>
              ))}
            </div>
          </li>
        </ol>
      </div>
    </>
  );
}

function InstallLibrary({ path, notify }: { path: string | null; notify: (text: string) => void }) {
  const [preview, setPreview] = useState<Preview>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [opened, setOpened] = useState(false);
  const same = preview && preview.current_sha256 === preview.sha256;
  const replacing = preview && !same && preview.current_sha256 !== 'none';
  const blocked = !preview?.total || preview.diagnostics?.some((d) => d.severity === 'error');
  const title = t('设为唯一器件库', 'Set as sole parts library');
  async function install(plan?: Preview) {
    if (!path || busy) return;
    setOpened(true);
    setBusy(true);
    setError('');
    try {
      const result = await request<Preview>(
        'parts.install',
        plan
          ? {
              path,
              preview: false,
              expected_sha256: plan.sha256,
              expected_current: plan.current_sha256,
            }
          : { path, preview: true },
      );
      if (!plan) {
        setPreview(result);
      } else if (result.installed) {
        setOpened(false);
        setPreview(undefined);
        notify(
          t('已启用唯一器件库', 'Sole parts library activated') +
            ' · ' +
            plan.library_id +
            ' · ' +
            plan.revision,
        );
      } else {
        throw Error(
          t('未启用此库，请重新核对。', 'The library was not activated. Refresh the preview.'),
        );
      }
    } catch (e) {
      setPreview(undefined);
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }
  function close() {
    if (busy) return;
    setOpened(false);
    setPreview(undefined);
  }
  return (
    <>
      <button className="primary" disabled={busy || !path} onClick={() => void install()}>
        <Icon name="ui/list-checks" />
        {title}
      </button>
      {opened && (
        <Dialog title={title} close={close} wide>
          <div className="dialog-body part-library-confirm">
            <p>
              {t(
                '仅使用自有库。启用后，新增器件和替代料均来自此库。',
                'Only your own library is used. New placements and substitutions will use this library.',
              )}
            </p>
            {preview && (
              <>
                <dl>
                  <div>
                    <dt>{t('文件')}</dt>
                    <dd>{path}</dd>
                  </div>
                  <div>
                    <dt>{t('库标识', 'Library ID')}</dt>
                    <dd>{preview.library_id}</dd>
                  </div>
                  <div>
                    <dt>{t('库版本', 'Revision')}</dt>
                    <dd>{preview.revision}</dd>
                  </div>
                  <div>
                    <dt>{t('器件数', 'Parts')}</dt>
                    <dd>{preview.total}</dd>
                  </div>
                  <div>
                    <dt>{t('新库 SHA-256', 'New SHA-256')}</dt>
                    <dd>
                      <code>{preview.sha256}</code>
                    </dd>
                  </div>
                  {replacing && (
                    <div>
                      <dt>{t('当前库 SHA-256', 'Current SHA-256')}</dt>
                      <dd>
                        <code>{preview.current_sha256}</code>
                      </dd>
                    </div>
                  )}
                </dl>
                {same && <p>{t('当前已启用此版本。', 'This version is already active.')}</p>}
                {replacing && (
                  <p className="part-library-warning">
                    {t(
                      '将替换当前唯一器件库。现有文档中的模型保持原样，未匹配新库的器件将标为库外，需要重新核对。',
                      'This replaces the active library. Existing documents keep their models. Parts with no match in the new library will be marked outside the library for review.',
                    )}
                  </p>
                )}
                {!!preview.diagnostics?.length && <Diagnostics items={preview.diagnostics} />}
              </>
            )}
            {busy && <p role="status">{t('正在核对器件库…', 'Checking library…')}</p>}
            {error && <p role="alert">{error}</p>}
          </div>
          <footer>
            <button disabled={busy} onClick={close}>
              {same ? t('关闭') : t('取消')}
            </button>
            {error && (
              <button disabled={busy} onClick={() => void install()}>
                {t('重新预览', 'Refresh preview')}
              </button>
            )}
            {preview && !same && (
              <button
                disabled={busy || blocked}
                className="primary"
                onClick={() => void install(preview)}
              >
                {replacing
                  ? t('确认替换', 'Confirm replacement')
                  : t('确认启用', 'Confirm activation')}
              </button>
            )}
          </footer>
        </Dialog>
      )}
    </>
  );
}
