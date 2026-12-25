import { useCallback, useEffect, useRef, useState } from 'react';
import { ChevronLeft, ChevronRight, GitBranch, RefreshCw, Search } from 'lucide-react';
import type { Account, ProjectPage } from '../core/models';
import { useWorkspace } from '../core/context';
import { Button, CheckToggle, ErrorNote, Modal } from './ui';

export function ProjectPicker({ account, onClose }: { account: Account; onClose: () => void }) {
  const { data, service, reload, notify } = useWorkspace();
  const [result, setResult] = useState<ProjectPage>(), [draft, setDraft] = useState('');
  const [busy, setBusy] = useState(true), [error, setError] = useState(''), [saving, setSaving] = useState('');
  const request = useRef(0);
  const load = useCallback(async (query: string, page: number, refresh = false) => {
    const current = ++request.current;
    setBusy(true); setError('');
    try {
      const next = await service.projectPage(account.id, { query, page, refresh });
      if (current !== request.current) return;
      setResult(next);
      await reload();
    } catch (e) { if (current === request.current) setError(String(e)); }
    finally { if (current === request.current) setBusy(false); }
  }, [account.id, service, reload]);
  useEffect(() => {
    const timer = setTimeout(() => { void load('', 1); }, 0);
    return () => { clearTimeout(timer); request.current += 1; };
  }, [load]);
  const selected = data.projects.filter(p => p.accountId === account.id && p.enabled).length;
  const projectMap = new Map(data.projects.map(p => [p.id, p]));
  const canSearch = account.provider !== 'jenkins';
  return <Modal title="选择监控的项目" description={account.name + ' · 只有启用的项目会自动同步构建状态。'} onClose={onClose} wide>
    <form className="project-picker-search" onSubmit={e => { e.preventDefault(); void load(draft.trim(), 1); }}>
      <div className="filter-search"><Search size={15} /><input aria-label="搜索仓库" value={draft} disabled={!canSearch} onChange={e => setDraft(e.target.value)} placeholder={account.provider === 'github' ? '仓库名、org:组织名 或 user:用户名…' : canSearch ? '输入仓库名称或路径…' : 'Jenkins 请使用分页浏览目录'} /></div>
      <Button type="submit" busy={busy} disabled={!canSearch}>搜索</Button>
      {!!result?.query && <Button type="button" disabled={busy} onClick={() => { setDraft(''); void load('', 1); }}>返回仓库列表</Button>}
      <Button type="button" aria-label="刷新当前仓库页" disabled={busy || !result} onClick={() => result && load(result.query, result.page, true)}><RefreshCw size={14} />刷新本页</Button>
    </form>
    <p className="project-picker-hint">输入时不会请求接口，按 Enter 或点击搜索后查询。已访问的页面优先使用本地缓存，刷新本页只更新当前页。</p>
    <ErrorNote error={error} />
    {result?.notice && <p className="project-picker-notice">{result.notice}</p>}
    <div className="project-checks project-picker-list" aria-busy={busy}>
      {result?.items.map(item => {
        const project = projectMap.get(item.id) ?? item;
        return <div key={project.id}><GitBranch size={16} /><span><strong>{project.fullName}</strong><small>{project.defaultBranch}</small></span><CheckToggle label={'监控 ' + project.fullName} checked={project.enabled} disabled={saving === project.id || busy} onChange={async enabled => {
          setSaving(project.id);
          try { await service.setProjectEnabled(project.id, enabled); await reload(); }
          catch (e) { notify(String(e), true); }
          finally { setSaving(''); }
        }} /></div>;
      })}
      {!result?.items.length && <p className="project-picker-empty">{busy ? '正在加载当前页…' : result?.hasNext ? '当前目录没有可监控项目，可以继续下一页。' : result?.query ? '没有匹配的仓库，请调整搜索条件。' : error ? '加载失败，可以重新打开列表重试。' : '该账号暂无可访问的仓库。'}</p>}
    </div>
    <div className="project-picker-status" role="status">{result ? <>第 {result.page} 页 · 本页 {result.items.length} 项 · 已监控 {selected} 项<span>{result.fromCache ? '本地缓存' : '已更新'} · {new Date(result.fetchedAt).toLocaleString()}</span></> : '正在读取仓库列表'}</div>
    <div className="modal-actions project-picker-actions">
      <div><Button disabled={busy || !result || result.page <= 1} onClick={() => result && load(result.query, result.page - 1)}><ChevronLeft size={14} />上一页</Button><Button disabled={busy || !result?.hasNext} onClick={() => result && load(result.query, result.page + 1)}>下一页<ChevronRight size={14} /></Button></div>
      <Button variant="primary" onClick={onClose}>完成</Button>
    </div>
  </Modal>;
}
