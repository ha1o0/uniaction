import { useCallback, useEffect, useRef, useState } from 'react';
import { ArrowUpRight, Bell, Box, Check, CircleHelp, FolderGit2, GitBranch, Layers, Layers2, Moon, Plus, Radio, Search, Settings2, Sun, Terminal, Workflow, X } from 'lucide-react';
import { runtime } from './core/runtime';
import { createWorkspaceService } from './core/services/workspace';
import { WorkspaceContext } from './core/context';
import type { Snapshot } from './core/models';
import { Button, ErrorNote, Modal } from './components/ui';
import { Builds } from './features/Builds';
import { Pipelines } from './features/Pipelines';
import { Artifacts } from './features/Artifacts';
import { Settings } from './features/Settings';
import { Activity } from './features/Activity';
import { Local } from './features/Local';
import { Targets } from './features/Targets';
import { setSessionToken } from './core/runtime/http';
const service = createWorkspaceService(runtime);
const initial: Snapshot = { accounts: [], projects: [], runs: [], artifacts: [], localTasks: [], targets: [], notificationRules: [], events: [], approvals: [], preferences: { theme: 'light', pollIntervalSeconds: 60, closeToTray: true, autostart: false, mcpEnabled: false, mcpAllowWrites: false, webEnabled: false } };
const navigation = [{ id: 'builds', label: '构建总览', en: 'Builds', icon: Workflow }, { id: 'pipelines', label: '构建矩阵', en: 'Pipelines', icon: Layers }, { id: 'artifacts', label: '产物中心', en: 'Artifacts', icon: Box }, { id: 'local', label: '本地构建', en: 'Local', icon: Terminal }, { id: 'targets', label: '发布目标', en: 'Targets', icon: Radio }, { id: 'activity', label: '活动记录', en: 'Activity', icon: Bell }];
export default function App() {
  const [data, setData] = useState(initial), [page, setPage] = useState('builds'), [error, setError] = useState(''), [busy, setBusy] = useState(false);
  const [toast, setToast] = useState<{ message: string; error: boolean }>(), [search, setSearch] = useState(''), [help, setHelp] = useState(false), [session, setSession] = useState('');
  const refreshLock = useRef(false), themeReady = useRef(false);
  const notify = useCallback((message: string, error = false) => { setToast({ message, error }); }, []);
  const reload = useCallback(async () => { const s = await service.snapshot(); setData(s); setError(''); themeReady.current = true; }, []);
  const refresh = useCallback(async () => {
    if (refreshLock.current) return;
    refreshLock.current = true; setBusy(true);
    try { const result = await service.refresh(); await reload(); if (result.errors.length) notify(result.errors.map(e => e.message).join('；'), true); }
    catch (e) { notify(String(e), true); } finally { setBusy(false); refreshLock.current = false; }
  }, [reload, notify]);
  useEffect(() => { reload().catch(e => setError(String(e))); let dispose: (() => void) | undefined; let stopped = false; service.runtime.subscribe(() => reload().catch(() => {})).then(fn => { if (stopped) fn(); else dispose = fn; }); return () => { stopped = true; dispose?.(); }; }, [reload]);
  useEffect(() => { const timer = setInterval(() => reload().catch(() => {}), 2500); return () => clearInterval(timer); }, [reload]);
  useEffect(() => { document.documentElement.dataset.theme = data.preferences.theme; }, [data.preferences.theme]);
  useEffect(() => { if (!toast) return; const t = setTimeout(() => setToast(undefined), 6500); return () => clearTimeout(t); }, [toast]);
  useEffect(() => { const handler = (e: KeyboardEvent) => { if ((e.ctrlKey || e.metaKey) && e.key === 'k') { e.preventDefault(); document.querySelector<HTMLInputElement>('[data-global-search]')?.focus(); } }; window.addEventListener('keydown', handler); return () => window.removeEventListener('keydown', handler); }, []);
  async function toggleTheme() { const preferences = { ...data.preferences, theme: data.preferences.theme === 'light' ? 'dark' as const : 'light' as const }; setData(d => ({ ...d, preferences })); try { await service.savePreferences(preferences); } catch (e) { notify(String(e), true); } }
  const running = data.runs.filter(r => r.status === 'running').length;
  const waitingGates = (data.pipelines?.runs ?? []).filter(r => r.status === 'waiting_approval').length;
  return <WorkspaceContext.Provider value={{ data, service, reload, notify, navigate: setPage }}><div className="app-shell">
    <aside className="sidebar">
      <a className="brand" href="#" onClick={e => { e.preventDefault(); setPage('builds'); }}><span className="brand-icon"><Layers2 size={18} strokeWidth={1.8} /></span><span>Uniaction</span></a>
      <nav aria-label="主导航">{navigation.map(n => <button key={n.id} aria-label={n.label} aria-current={page === n.id ? 'page' : undefined} className={'nav-link ' + (page === n.id ? 'active' : '')} onClick={() => { setPage(n.id); setSearch(''); }}><n.icon size={16} /><span>{n.label}</span>{n.id === 'builds' && running > 0 && <span className="nav-count">{running}</span>}{n.id === 'pipelines' && waitingGates > 0 && <span className="nav-count">{waitingGates}</span>}{n.id === 'activity' && data.approvals.some(a => a.status === 'pending') && <i className="notification-dot" />}</button>)}</nav>
      <div className="sidebar-section"><div className="sidebar-label">工作空间</div><div className="workspace-picker"><FolderGit2 size={15} /><strong>我的工作空间</strong><span>{data.projects.filter(p => p.enabled).length} 个项目</span></div></div>
      <div className="sidebar-section sidebar-connections"><div className="sidebar-label">账号 <span>{data.accounts.length || ''}</span><button className="icon-btn" aria-label="管理账号" onClick={() => setPage('settings')}><Plus size={14} /></button></div>
      <div className="sidebar-accounts">{data.accounts.length ? data.accounts.map(a => <button key={a.id} onClick={() => setPage('settings')} className="account-link"><GitBranch size={15} /><span>{a.name}<small>{a.provider}</small></span><i className={'health-dot ' + a.status} /></button>) : <button className="add-account-sidebar" onClick={() => setPage('settings')}><Plus size={15} />连接账号</button>}</div></div>
      <div className="sidebar-spacer" />
      <div className="sidebar-bottom"><button aria-current={page === 'settings' ? 'page' : undefined} className={'nav-link ' + (page === 'settings' ? 'active' : '')} onClick={() => setPage('settings')}><Settings2 size={16} /><span>设置</span></button><button className="nav-link" onClick={() => setHelp(true)}><CircleHelp size={16} /><span>帮助与快捷键</span></button></div>
      <div className="sidebar-footer"><span><i className="health-dot healthy" />{service.runtime.kind === 'desktop' ? '桌面工作台' : 'Web 工作台'}</span><span className="mono">v0.1.0</span></div>
    </aside>
    <main className="main-shell"><header className="topbar"><div className="breadcrumb"><span>我的工作空间</span><span>/</span><strong>{page === 'settings' ? '设置' : navigation.find(n => n.id === page)?.label}</strong></div><div className="topbar-actions"><div className="global-search"><Search size={14} /><input data-global-search value={search} onChange={e => setSearch(e.target.value)} placeholder="搜索…" aria-label="全局搜索" /><kbd>Ctrl K</kbd></div><button className="icon-btn" onClick={toggleTheme} aria-label="切换深浅主题">{data.preferences.theme === 'light' ? <Moon size={16} /> : <Sun size={16} />}</button><button className="icon-btn bell-btn" aria-label="查看活动" onClick={() => setPage('activity')}><Bell size={16} />{data.events.length > 0 && <i />}</button></div></header>
    <div className={'page-body' + (['builds', 'artifacts', 'activity'].includes(page) ? ' page-body-fixed' : '')}>{error && <div className="connection-banner"><ErrorNote error={error} />{runtime.kind === 'web' && <form onSubmit={async e => { e.preventDefault(); setSessionToken(session); setSession(''); try { await reload(); } catch (e) { setError(String(e)); } }}><input type="password" aria-label="服务会话密钥" placeholder="本机服务会话密钥" value={session} onChange={e => setSession(e.target.value)} autoComplete="off" required /><Button type="submit">连接服务</Button></form>}</div>}
    {page === 'builds' && <Builds search={search} busy={busy} refresh={refresh} />}
    {page === 'pipelines' && <Pipelines search={search} />}
    {page === 'artifacts' && <Artifacts search={search} />}
    {page === 'settings' && <Settings />}
    {page === 'activity' && <Activity search={search} />}
    {page === 'local' && <Local />}
    {page === 'targets' && <Targets />}
    </div></main>
    {toast && <div role="status" className={'toast ' + (toast.error ? 'toast-error' : '')}>{toast.error ? <CircleHelp size={17} /> : <Check size={17} />}<span>{toast.message}</span><button className="icon-btn" aria-label="关闭提示" onClick={() => setToast(undefined)}><X size={14} /></button></div>}
    {help && <Modal title="帮助与快捷键" description="Uniaction · 构建与发布工作台" onClose={() => setHelp(false)}><div className="help-content"><p>连接代码托管账号并选择项目，或添加本地任务，开始查看构建日志和管理产物。</p><div className="help-row"><span>全局搜索</span><kbd>Ctrl + K</kbd></div><div className="help-row"><span>关闭对话框</span><kbd>Esc</kbd></div><div className="help-row"><span>凭据存储</span><span>操作系统钥匙串</span></div><Button variant="primary" onClick={() => { setHelp(false); setPage('settings'); }}>管理连接 <ArrowUpRight size={14} /></Button></div></Modal>}
  </div></WorkspaceContext.Provider>;
}
