import { useCallback, useEffect, useRef, useState } from 'react';
import { ArrowDownToLine, ArrowUpRight, Bell, Box, Check, ChevronDown, CircleHelp, Command, FolderGit2, GitBranch, Layers2, LayoutGrid, ListFilter, LoaderCircle, Monitor, Moon, Plus, Radio, RefreshCw, Search, Settings2, ShieldCheck, Sparkles, Sun, Terminal, Workflow, X } from 'lucide-react';
import { runtime } from './core/runtime';
import { createWorkspaceService } from './core/services/workspace';
import { WorkspaceContext } from './core/context';
import type { Snapshot } from './core/models';
import { Button, ErrorNote, Modal } from './components/ui';
import { Builds } from './features/Builds';
import { Artifacts } from './features/Artifacts';
import { Settings } from './features/Settings';
import { Activity } from './features/Activity';
import { Local } from './features/Local';
import { Targets } from './features/Targets';
import { Empty } from './components/ui';
import { setSessionToken } from './core/runtime/http';
const service = createWorkspaceService(runtime);
const initial: Snapshot = { accounts: [], projects: [], runs: [], artifacts: [], localTasks: [], targets: [], notificationRules: [], events: [], approvals: [], preferences: { theme: 'light', pollIntervalSeconds: 30, closeToTray: true, autostart: false, mcpEnabled: false, mcpAllowWrites: false, webEnabled: false } };
const navigation = [{ id: 'builds', label: '构建总览', en: 'Builds', icon: Workflow }, { id: 'artifacts', label: '产物中心', en: 'Artifacts', icon: Box }, { id: 'local', label: '本地构建', en: 'Local', icon: Terminal }, { id: 'targets', label: '发布目标', en: 'Targets', icon: Radio }, { id: 'activity', label: '活动记录', en: 'Activity', icon: Bell }];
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
  return <WorkspaceContext.Provider value={{ data, service, reload, notify, navigate: setPage }}><div className="app-shell">
    <aside className="sidebar">
      <a className="brand" href="#" onClick={e => { e.preventDefault(); setPage('builds'); }}><span className="brand-icon"><Layers2 size={23} strokeWidth={2.5} /></span><span>uniaction<span className="brand-caption">BUILD & RELEASE HUB</span></span></a>
      <div className="workspace-picker"><span className="workspace-avatar">U</span><span><strong>我的工作空间</strong><small>Personal workspace</small></span><ChevronDown size={14} /></div>
      <div className="sidebar-label">工作台 <span>WORKSPACE</span></div>
      <nav aria-label="主导航">{navigation.map(n => <button key={n.id} aria-label={n.label} className={'nav-link ' + (page === n.id ? 'active' : '')} onClick={() => { setPage(n.id); setSearch(''); }}><n.icon size={18} /><span>{n.label}</span>{n.id === 'builds' && running > 0 && <span className="nav-count">{running}</span>}{n.id === 'activity' && data.approvals.some(a => a.status === 'pending') && <i className="notification-dot" />}</button>)}</nav>
      <div className="sidebar-divider" /><div className="sidebar-label">连接的账号<button className="icon-btn" aria-label="管理账号" onClick={() => setPage('settings')}><Plus size={14} /></button></div>
      <div className="sidebar-accounts">{data.accounts.length ? data.accounts.map(a => <button key={a.id} onClick={() => setPage('settings')} className="account-link"><span className={'account-avatar provider-' + a.provider}>{a.name.slice(0, 1).toUpperCase()}</span><span>{a.name}<small>{a.provider}</small></span><i className={'health-dot ' + a.status} /></button>) : <button className="add-account-sidebar" onClick={() => setPage('settings')}><Plus size={15} />连接第一个账号</button>}</div>
      <div className="sidebar-spacer" /><div className="tip-card"><span><ShieldCheck size={16} />本机优先，安全常驻</span><p>凭据保存在系统钥匙串<br />构建与产物，尽在掌握。</p><button onClick={() => setHelp(true)}>了解工作台 <ArrowUpRight size={13} /></button></div>
      <div className="sidebar-bottom"><button className={'nav-link ' + (page === 'settings' ? 'active' : '')} onClick={() => setPage('settings')}><Settings2 size={18} /><span>设置</span></button><button className="nav-link" onClick={() => setHelp(true)}><CircleHelp size={18} /><span>帮助与快捷键</span></button></div>
      <div className="sidebar-footer"><span><i className="health-dot healthy" />{service.runtime.kind === 'desktop' ? '桌面工作台' : 'Web 工作台'}</span><span className="mono">v0.1.0</span></div>
    </aside>
    <main className="main-shell"><header className="topbar"><div className="breadcrumb"><span>工作空间</span><span>/</span><strong>{page === 'settings' ? '设置' : navigation.find(n => n.id === page)?.label}</strong></div><div className="topbar-actions"><div className="global-search"><Search size={15} /><input data-global-search value={search} onChange={e => setSearch(e.target.value)} placeholder="搜索构建、项目或产物…" aria-label="全局搜索" /><kbd>Ctrl K</kbd></div><button className="icon-btn" onClick={toggleTheme} aria-label="切换深浅主题">{data.preferences.theme === 'light' ? <Moon size={18} /> : <Sun size={18} />}</button><button className="icon-btn bell-btn" aria-label="查看活动" onClick={() => setPage('activity')}><Bell size={18} />{data.events.length > 0 && <i />}</button><span className="user-avatar">S</span></div></header>
    <div className="page-body">{error && <div className="connection-banner"><ErrorNote error={error} />{runtime.kind === 'web' && <form onSubmit={async e => { e.preventDefault(); setSessionToken(session); setSession(''); try { await reload(); } catch (e) { setError(String(e)); } }}><input type="password" aria-label="服务会话密钥" placeholder="本机服务会话密钥" value={session} onChange={e => setSession(e.target.value)} autoComplete="off" required /><Button type="submit">连接服务</Button></form>}</div>}
    {page === 'builds' && <Builds search={search} busy={busy} refresh={refresh} />}
    {page === 'artifacts' && <Artifacts search={search} />}
    {page === 'settings' && <Settings />}
    {page === 'activity' && <Activity search={search} />}
    {page === 'local' && <Local />}
    {page === 'targets' && <Targets />}
    </div><footer className="main-footer"><span><i className="health-dot healthy" />{data.accounts.length} 个账号已连接<span className="footer-divider">·</span>{data.projects.filter(p => p.enabled).length} 个项目正在监控</span><span>Crafted for your workflow <span className="footer-divider">/</span> uniaction</span></footer></main>
    {toast && <div role="status" className={'toast ' + (toast.error ? 'toast-error' : '')}>{toast.error ? <CircleHelp size={17} /> : <Check size={17} />}<span>{toast.message}</span><button className="icon-btn" aria-label="关闭提示" onClick={() => setToast(undefined)}><X size={14} /></button></div>}
    {help && <Modal title="把构建与发布，放在一起" description="Uniaction · 开源开发者工作台" onClose={() => setHelp(false)}><div className="help-content"><div className="help-mark"><Layers2 size={32} /></div><p>连接多个代码托管账号，选择要监控的项目，即可聚合构建状态、排查日志并管理产物。</p><div className="help-row"><span>全局搜索</span><kbd>Ctrl + K</kbd></div><div className="help-row"><span>关闭对话框</span><kbd>Esc</kbd></div><div className="help-row"><span>凭据存储</span><span>操作系统钥匙串</span></div><Button variant="primary" onClick={() => { setHelp(false); setPage('settings'); }}>管理连接 <ArrowUpRight size={14} /></Button></div></Modal>}
  </div></WorkspaceContext.Provider>;
}
