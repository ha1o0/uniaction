import { useCallback, useEffect, useRef, useState } from 'react';
import { ChevronLeft, ChevronRight, GitBranch, Lock, RefreshCw, Search } from 'lucide-react';
import type { Account, ProjectPage, ProjectScope, ProjectSort, ProjectVisibility } from '../core/models';
import { useWorkspace } from '../core/context';
import { relative } from '../core/format';
import { Button, CheckToggle, ErrorNote, Modal } from './ui';

interface QueryState {
  query: string;
  scope: ProjectScope;
  visibility: ProjectVisibility;
  sort: ProjectSort;
}

const DEFAULT_QUERY: QueryState = { query: '', scope: 'all', visibility: 'all', sort: 'updated' };

const SCOPE_OPTIONS: { id: ProjectScope; label: string }[] = [
  { id: 'all', label: '全部' },
  { id: 'owner', label: '我的' },
  { id: 'member', label: '协作与组织' },
  { id: 'enabled', label: '已监控' },
];

const JENKINS_SCOPE_OPTIONS: { id: ProjectScope; label: string }[] = [
  { id: 'all', label: '全部' },
  { id: 'enabled', label: '已监控' },
];

export function ProjectPicker({ account, onClose }: { account: Account; onClose: () => void }) {
  const { data, service, reload, notify } = useWorkspace();
  const [result, setResult] = useState<ProjectPage>();
  const [draft, setDraft] = useState('');
  const [filters, setFilters] = useState<QueryState>(DEFAULT_QUERY);
  const [busy, setBusy] = useState(true);
  const [error, setError] = useState('');
  const [saving, setSaving] = useState('');
  const request = useRef(0);

  const load = useCallback(async (nextFilters: QueryState, page: number, refresh = false) => {
    const current = ++request.current;
    setBusy(true); setError(''); setFilters(nextFilters);
    try {
      const next = await service.projectPage(account.id, { ...nextFilters, page, refresh });
      if (current !== request.current) return;
      setResult(next);
      await reload();
    } catch (e) {
      if (current === request.current) setError(String(e));
    } finally {
      if (current === request.current) setBusy(false);
    }
  }, [account.id, service, reload]);

  useEffect(() => {
    const timer = setTimeout(() => { void load(DEFAULT_QUERY, 1); }, 0);
    return () => { clearTimeout(timer); request.current += 1; };
  }, [load]);

  const isJenkins = account.provider === 'jenkins';
  const canSearch = !isJenkins || filters.scope === 'enabled';
  const scopeOptions = isJenkins ? JENKINS_SCOPE_OPTIONS : SCOPE_OPTIONS;
  const selected = data.projects.filter(p => p.accountId === account.id && p.enabled).length;
  const projectMap = new Map(data.projects.map(p => [p.id, p]));
  const hasActiveFilter = !!filters.query || filters.scope !== 'all' || filters.visibility !== 'all';

  const applyFilter = (patch: Partial<QueryState>) => {
    const next = { ...filters, ...patch };
    if (isJenkins && next.scope !== 'enabled') { next.query = ''; setDraft(''); }
    void load(next, 1);
  };

  const resetAll = () => {
    setDraft('');
    void load(DEFAULT_QUERY, 1);
  };

  return <Modal title="选择监控的项目" description={account.name + ' · 仅列出当前账号有权限的仓库'} onClose={onClose} wide>
    <form className="project-picker-search" onSubmit={e => { e.preventDefault(); void load({ ...filters, query: draft.trim() }, 1); }}>
      <div className="filter-search">
        <Search size={15} />
        <input aria-label="搜索仓库" value={draft} disabled={!canSearch} onChange={e => setDraft(e.target.value)} placeholder={canSearch ? '搜索当前账号有权限的仓库…' : 'Jenkins 请按目录分页或切到「已监控」'} />
      </div>
      <Button type="submit" busy={busy} disabled={!canSearch}>搜索</Button>
      {hasActiveFilter && <Button type="button" disabled={busy} onClick={resetAll}>重置</Button>}
      <Button type="button" aria-label="刷新当前仓库页" disabled={busy || !result} onClick={() => result && load(filters, result.page, true)}><RefreshCw size={14} />刷新本页</Button>
    </form>
    <div className="project-picker-controls">
      <div className="project-scope-group" role="group" aria-label="仓库范围">
        {scopeOptions.map(opt => <button key={opt.id} type="button" disabled={busy} aria-pressed={filters.scope === opt.id} className={filters.scope === opt.id ? 'active' : ''} onClick={() => applyFilter({ scope: opt.id })}>{opt.label}</button>)}
      </div>
      {!isJenkins && <div className="project-picker-selects">
        <select aria-label="可见性" disabled={busy} value={filters.visibility} onChange={e => applyFilter({ visibility: e.target.value as ProjectVisibility })}>
          <option value="all">全部可见性</option>
          <option value="private">私有</option>
          <option value="public">公开</option>
        </select>
        <select aria-label="排序方式" disabled={busy} value={filters.sort} onChange={e => applyFilter({ sort: e.target.value as ProjectSort })}>
          <option value="updated">最近更新</option>
          {account.provider === 'github' && <option value="pushed">最近推送</option>}
          <option value="name">名称 A–Z</option>
        </select>
      </div>}
    </div>
    <ErrorNote error={error} />
    {result?.notice && <p className="project-picker-notice">{result.notice}</p>}
    <div className="project-checks project-picker-list" aria-busy={busy}>
      {result?.items.map(item => {
        const project = projectMap.get(item.id) ?? item;
        const ts = filters.sort === 'pushed' ? project.pushedAt || project.updatedAt : project.updatedAt || project.pushedAt;
        const meta = [project.defaultBranch, ts ? relative(ts) : ''].filter(Boolean).join(' · ');
        return <div key={project.id}>
          {project.visibility === 'private' ? <Lock size={15} /> : <GitBranch size={16} />}
          <span><strong>{project.fullName}</strong><small>{meta}</small></span>
          <CheckToggle label={'监控 ' + project.fullName} checked={project.enabled} disabled={saving === project.id || busy} onChange={async enabled => {
            setSaving(project.id);
            try { await service.setProjectEnabled(project.id, enabled); await reload(); }
            catch (e) { notify(String(e), true); }
            finally { setSaving(''); }
          }} />
        </div>;
      })}
      {!result?.items.length && <p className="project-picker-empty">{busy ? '正在加载当前页…' : result?.hasNext ? '当前目录没有可监控项目，可以继续下一页。' : hasActiveFilter ? '没有匹配的仓库，请调整搜索或筛选条件。' : error ? '加载失败，可以重新打开列表重试。' : '该账号暂无可访问的仓库。'}</p>}
    </div>
    <div className="project-picker-status" role="status">{result ? <>第 {result.page} 页 · 本页 {result.items.length}{result.total !== null ? ` / ${result.total}` : ''} 项 · 已监控 {selected} 项<span>{result.fromCache ? '本地缓存' : '已更新'} · {new Date(result.fetchedAt).toLocaleString()}</span></> : '正在读取仓库列表'}</div>
    <div className="modal-actions project-picker-actions">
      <div><Button disabled={busy || !result || result.page <= 1} onClick={() => result && load(filters, result.page - 1)}><ChevronLeft size={14} />上一页</Button><Button disabled={busy || !result?.hasNext} onClick={() => result && load(filters, result.page + 1)}>下一页<ChevronRight size={14} /></Button></div>
      <Button variant="primary" onClick={onClose}>完成</Button>
    </div>
  </Modal>;
}
