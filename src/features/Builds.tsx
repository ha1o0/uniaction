import { useMemo, useState } from 'react';
import { ArrowDown, ArrowRight, Clock3, GitBranch, GitCommitHorizontal, ListFilter, Play, Plus, RefreshCw, Search, Terminal, Workflow } from 'lucide-react';
import { useWorkspace } from '../core/context';
import type { BuildRun, Workflow as WorkflowType } from '../core/models';
import { Button, Empty, ErrorNote, Field, Modal, Status } from '../components/ui';
import { dateTime, duration, relative } from '../core/format';
import { RunDetail } from '../components/RunDetail';

export function Builds({ search, busy, refresh }: { search: string; busy: boolean; refresh: () => void }) {
  const { data, navigate } = useWorkspace();
  const [status, setStatus] = useState('all'), [account, setAccount] = useState('all'), [project, setProject] = useState('all'), [filter, setFilter] = useState(''), [detail, setDetail] = useState<string>(), [trigger, setTrigger] = useState(false), [priority, setPriority] = useState(true);
  const runs = useMemo(() => data.runs.filter(r => (status === 'all' || r.status === status) && (account === 'all' || r.accountId === account || account === 'local' && r.sourceType === 'local') && (project === 'all' || r.projectId === project) && (r.title + r.projectName + r.branch + r.commitSha).toLowerCase().includes((search || filter).toLowerCase())).sort((a, b) => { const rank = (r: BuildRun) => r.status === 'running' ? 0 : r.status === 'failed' ? 1 : r.status === 'queued' ? 2 : 3; return (priority ? rank(a) - rank(b) : 0) || Date.parse(b.startedAt) - Date.parse(a.startedAt); }), [data.runs, status, account, project, search, filter, priority]);
  const running = data.runs.filter(r => r.status === 'running').length, succeeded = data.runs.filter(r => r.status === 'success').length, failed = data.runs.filter(r => r.status === 'failed').length;
  const complete = succeeded + failed, ratio = complete ? Math.round(succeeded / complete * 100) : 0;
  const summary = [{ label: '全部', value: data.runs.length }, { label: '运行中', value: running }, { label: '失败', value: failed }, { label: '成功率', value: complete ? ratio + '%' : '—' }];
  const enabledProjects = data.projects.filter(p => p.enabled);
  const selected = data.runs.find(r => r.id === detail);

  return <div className="builds-layout">
    <div className="builds-header">
      <div className="builds-header-left">
        <h1>构建总览</h1>
        <dl className="build-summary-inline">{summary.map(item => <div key={item.label}><dt>{item.label}</dt><dd className="mono">{item.value}</dd></div>)}</dl>
      </div>
      <div className="heading-actions">
        <span className="subtle-action builds-poll-hint"><Clock3 size={13} />每 {data.preferences.pollIntervalSeconds} 秒</span>
        <Button onClick={refresh} busy={busy}><RefreshCw size={14} className={busy ? 'spin' : ''} />同步状态</Button>
        <Button variant="primary" onClick={() => setTrigger(true)}><Play size={13} />触发构建</Button>
      </div>
    </div>

    <section className="panel build-panel">
      <div className="builds-toolbar">
        <div className="build-tabs">
          {[{ id: 'all', label: '全部构建' }, { id: 'running', label: '运行中' }, { id: 'failed', label: '已失败' }, { id: 'success', label: '已成功' }, { id: 'queued', label: '等待中' }, { id: 'cancelled', label: '已取消' }].map(t =>
            <button key={t.id} onClick={() => setStatus(t.id)} className={status === t.id ? 'selected' : ''}>{t.label}{t.id === 'running' && running > 0 && <span>{running}</span>}{t.id === 'failed' && failed > 0 && <span>{failed}</span>}</button>
          )}
        </div>
        <div className="table-filters builds-filters">
          <div className="filter-search"><Search size={14} /><input value={filter} onChange={e => setFilter(e.target.value)} placeholder="搜索项目、分支或提交…" aria-label="筛选构建" /></div>
          <select aria-label="按账号筛选" value={account} onChange={e => setAccount(e.target.value)}><option value="all">所有账号</option>{data.accounts.map(a => <option key={a.id} value={a.id}>{a.name}</option>)}<option value="local">本地构建</option></select>
          <select aria-label="按项目筛选" value={project} onChange={e => setProject(e.target.value)}><option value="all">所有项目</option>{enabledProjects.map(p => <option key={p.id} value={p.id}>{p.fullName}</option>)}</select>
          <button title="运行中和失败优先" aria-label="运行中和失败优先" aria-pressed={priority} className={'icon-btn sort-button ' + (priority ? 'enabled' : '')} onClick={() => setPriority(!priority)}><ListFilter size={16} /></button>
        </div>
      </div>

      {runs.length ? <div className="table-scroll"><table className="runs-table"><thead><tr><th>构建任务</th><th>状态</th><th>分支 / 提交</th><th>耗时</th><th>开始时间 <ArrowDown size={12} /></th><th /></tr></thead><tbody>{runs.map(r => <tr key={r.id} onClick={() => setDetail(r.id)} tabIndex={0} onKeyDown={e => (e.key === 'Enter' || e.key === ' ') && setDetail(r.id)} aria-label={'查看构建 ' + r.title}><td><div className="run-title-cell"><span className={'run-platform ' + (r.sourceType === 'local' ? 'is-local' : '')}>{r.sourceType === 'local' ? <Terminal size={18} /> : <Workflow size={18} />}</span><span><strong title={r.title}>{r.title}</strong><small>{r.projectName}<span className="dot-sep">·</span>{data.accounts.find(a => a.id === r.accountId)?.name ?? '本机'}<span className="dot-sep">·</span><span className="mono">#{r.externalId.slice(-6)}</span></small></span></div></td><td><Status status={r.status} /></td><td><div className="branch-cell"><span><GitBranch size={12} /><span className="mono">{r.branch}</span></span><small className="mono"><GitCommitHorizontal size={12} />{r.commitSha.slice(0, 7) || '—'}</small></div></td><td className="mono muted">{duration(r.status === 'running' ? Date.now() - Date.parse(r.startedAt) : r.durationMs)}</td><td className="time-cell" title={r.startedAt}>{relative(r.startedAt)}<small className="mono">{dateTime(r.startedAt)}</small></td><td><ArrowRight size={15} className="row-arrow" /></td></tr>)}</tbody></table></div>
        : <Empty title="暂无构建记录" description={data.accounts.length ? '在设置中选择要监控的仓库，然后同步构建状态。' : '连接账号并选择项目，或创建本地构建任务。'} icon={<Workflow size={28} />} action={<Button variant="primary" onClick={() => navigate('settings')}><Plus size={15} />{data.accounts.length ? '选择监控项目' : '连接代码托管账号'}</Button>} />}
      <div className="table-footer"><span>显示 {runs.length} 条构建记录</span><span><span className="keyboard-key">↵</span>查看构建详情</span></div>
    </section>

    <div className="bottom-panels builds-bottom">
      <section className="panel compact-panel">
        <div className="builds-bottom-row">
          <span className="builds-bottom-label"><GitBranch size={13} />项目</span>
          <div className="project-chips">
            {enabledProjects.length ? enabledProjects.slice(0, 4).map(p => {
              const r = data.runs.find(r => r.projectId === p.id);
              return <button key={p.id} title={`${p.fullName} · ${p.defaultBranch}`} className={project === p.id ? 'active' : ''} onClick={() => setProject(project === p.id ? 'all' : p.id)}>
                <span>{p.fullName.split('/').slice(-1)}</span>
                {r && <Status status={r.status} label={false} />}
              </button>;
            }) : <span className="builds-bottom-empty">暂无监控项目</span>}
          </div>
          <button className="text-button" onClick={() => navigate('settings')}>管理 <ArrowRight size={12} /></button>
        </div>
      </section>
      <section className="panel compact-panel">
        <div className="builds-bottom-row">
          <span className="builds-bottom-label"><Clock3 size={13} />活动</span>
          {data.events.length ? <div className="recent-event-inline">
            <i className={'event-dot ' + data.events[0].level} />
            <strong>{data.events[0].title}</strong>
            <span>{data.events[0].detail}</span>
            <time>{relative(data.events[0].createdAt)}</time>
          </div> : <span className="builds-bottom-empty">暂无活动记录</span>}
          <button className="text-button" onClick={() => navigate('activity')}>全部 <ArrowRight size={12} /></button>
        </div>
      </section>
    </div>

    {selected && <RunDetail run={selected} onClose={() => setDetail(undefined)} />}{trigger && <TriggerDialog onClose={() => setTrigger(false)} />}
  </div>;
}

function TriggerDialog({ onClose }: { onClose: () => void }) {
  const { data, service, reload, notify } = useWorkspace(); const [pid, setPid] = useState(''), [workflows, setWorkflows] = useState<WorkflowType[]>([]), [workflow, setWorkflow] = useState(''), [branch, setBranch] = useState(''), [confirmed, setConfirmed] = useState(false), [busy, setBusy] = useState(false), [error, setError] = useState('');
  const p = data.projects.find(p => p.id === pid);
  async function choose(id: string) { setPid(id); setWorkflows([]); setWorkflow(''); setError(''); const p = data.projects.find(p => p.id === id); if (!p) return; setBranch(p.defaultBranch); setConfirmed(false); try { const w = await service.workflows(p.accountId, p.id); setWorkflows(w); setWorkflow(w[0]?.id ?? ''); } catch (e) { setError(String(e)); } }
  return <Modal title="触发远程构建" description="选择项目、工作流和分支。主分支操作需要确认。" onClose={onClose}><form onSubmit={async e => { e.preventDefault(); if (!p) return; setBusy(true); try { await service.trigger(p.accountId, p.id, workflow, branch, confirmed); notify('构建请求已提交，稍后同步状态'); await reload(); onClose(); } catch (e) { setError(String(e)); } finally { setBusy(false); } }} className="form-stack"><Field label="项目"><select required value={pid} onChange={e => choose(e.target.value)}><option value="">选择项目</option>{data.projects.filter(p => p.enabled).map(p => <option key={p.id} value={p.id}>{data.accounts.find(a => a.id === p.accountId)?.name} / {p.fullName}</option>)}</select></Field><Field label="工作流"><select required value={workflow} onChange={e => setWorkflow(e.target.value)}><option value="">选择工作流</option>{workflows.map(w => <option key={w.id} value={w.id}>{w.name}</option>)}</select></Field><Field label="分支"><input required value={branch} onChange={e => { setBranch(e.target.value); setConfirmed(false); }} placeholder="main" /></Field>{p && branch === p.defaultBranch && <label className="check-line warning-box"><input type="checkbox" checked={confirmed} onChange={e => setConfirmed(e.target.checked)} />我确认在默认分支 {p.defaultBranch} 上触发构建</label>}<ErrorNote error={error} /><div className="modal-actions"><Button type="button" onClick={onClose}>取消</Button><Button type="submit" variant="primary" busy={busy} disabled={!workflow || branch === p?.defaultBranch && !confirmed}><Play size={14} />触发构建</Button></div></form></Modal>;
}
