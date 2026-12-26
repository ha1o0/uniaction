import { useState } from 'react';
import { Bell, CheckCircle2, CircleAlert, Clock3, Search, ShieldCheck } from 'lucide-react';
import { useWorkspace } from '../core/context';
import { dateTime, relative } from '../core/format';
import { Button, Empty } from '../components/ui';

export function Activity({ search }: { search: string }) {
  const { data, service, reload, notify } = useWorkspace();
  const [kind, setKind] = useState('all');
  const [query, setQuery] = useState('');
  const pending = data.approvals.filter(a => a.status === 'pending');
  const needle = (search || query).toLowerCase();
  const events = data.events.filter(e =>
    (kind === 'all' || e.kind === kind)
    && (e.title + e.detail + e.kind).toLowerCase().includes(needle)
  );
  const summary = [
    { label: '动态', value: data.events.length },
    ...(pending.length ? [{ label: '待审批', value: pending.length }] : []),
  ];

  return <div className="builds-layout">
    <div className="builds-header">
      <div className="builds-header-left">
        <h1>活动记录</h1>
        <dl className="build-summary-inline">{summary.map(item => <div key={item.label}><dt>{item.label}</dt><dd className="mono">{item.value}</dd></div>)}</dl>
      </div>
      <div className="heading-actions">
        <span className="subtle-action builds-poll-hint"><Clock3 size={13} />保留最近 500 条</span>
      </div>
    </div>

    {pending.length > 0 && <div className="activity-approvals">
      {pending.map(a => <section className="panel approval-panel" key={a.id}><ShieldCheck size={20} /><div><h3>AI 操作请求 · {a.operation}</h3><p>{a.summary}</p><small>{dateTime(a.createdAt)}</small></div>{[true, false].map(approve => <Button key={String(approve)} variant={approve ? 'primary' : 'secondary'} onClick={async () => { try { await service.resolveApproval(a.id, approve); await reload(); notify(approve ? '已授权并执行请求' : '已拒绝请求'); } catch (e) { notify(String(e), true); } }}>{approve ? '批准执行' : '拒绝'}</Button>)}</section>)}
    </div>}

    <section className="panel build-panel">
      <div className="builds-toolbar">
        <div className="build-tabs">
          {[{ id: 'all', label: '全部动态' }, { id: 'build', label: '构建' }, { id: 'artifact', label: '产物' }, { id: 'deploy', label: '发布' }, { id: 'approval', label: '授权' }, { id: 'account', label: '账号' }].map(t =>
            <button key={t.id} onClick={() => setKind(t.id)} className={kind === t.id ? 'selected' : ''}>{t.label}</button>
          )}
        </div>
        <div className="table-filters builds-filters">
          <div className="filter-search"><Search size={14} /><input aria-label="筛选活动" value={query} onChange={e => setQuery(e.target.value)} placeholder="搜索标题或详情…" /></div>
        </div>
      </div>

      {events.length ? <div className="timeline activity-timeline">{events.map(e => <div className="timeline-row" key={e.id}><span className={'timeline-icon ' + e.level}>{e.level === 'error' || e.level === 'warning' ? <CircleAlert size={16} /> : e.level === 'success' ? <CheckCircle2 size={16} /> : <Bell size={16} />}</span><div className="timeline-content"><h3>{e.title}</h3><p>{e.detail}</p></div><div className="timeline-meta"><small>{dateTime(e.createdAt)} · {e.kind}</small><time>{relative(e.createdAt)}</time></div></div>)}</div>
        : <Empty title="暂无活动记录" description="连接账号或运行构建后，工作空间的动态将在这里出现。" icon={<Bell size={27} />} />}
      <div className="table-footer"><span>显示 {events.length} 条动态</span><span>共 {data.events.length} 条</span></div>
    </section>
  </div>;
}
