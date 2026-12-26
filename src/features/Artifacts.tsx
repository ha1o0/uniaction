import { useState } from 'react';
import { ArrowDownToLine, ArrowUpRight, ChartNoAxesColumn, ExternalLink, FileArchive, FolderOpen, Plus, Rocket, Search, ShieldCheck, Trash2 } from 'lucide-react';
import { useWorkspace } from '../core/context';
import type { Artifact } from '../core/models';
import { bytes, dateTime } from '../core/format';
import { Button, Empty, ErrorNote, Field, Modal } from '../components/ui';
import { DeployDialog as ReleaseDialog } from '../components/DeployDialog';
import { ArtifactHistory } from '../components/ArtifactHistory';

export function Artifacts({ search }: { search: string }) {
  const { data, service, reload, notify, navigate } = useWorkspace();
  const [query, setQuery] = useState(''), [source, setSource] = useState('all'), [busy, setBusy] = useState('');
  const [release, setRelease] = useState<Artifact>(), [importing, setImporting] = useState(false);
  const [path, setPath] = useState(''), [error, setError] = useState('');
  const [history, setHistory] = useState<Artifact>(), [clearing, setClearing] = useState<Artifact>();
  const items = data.artifacts.filter(a => (a.name + a.projectName + (a.platform ?? '')).toLowerCase().includes((search || query).toLowerCase()) && (source === 'all' || source === 'downloaded' && !!a.localPath && a.storageState !== 'runner' || a.origin === source));
  const localItems = data.artifacts.filter(a => a.localPath);
  const summary = [
    { label: '全部', value: data.artifacts.length },
    { label: '本地', value: localItems.length },
    { label: '体积', value: bytes(localItems.reduce((n, a) => n + a.sizeBytes, 0)) },
  ];

  async function download(id: string) { setBusy(id); try { await service.downloadArtifact(id); await reload(); notify('产物已下载并通过 SHA-256 校验'); } catch (e) { notify(String(e), true); } finally { setBusy(''); } }
  async function importPath(path: string) { setBusy('import'); try { await service.importArtifact(path); await reload(); notify('产物已导入并计算 SHA-256'); setImporting(false); setPath(''); } catch (e) { setError(String(e)); notify(String(e), true); } finally { setBusy(''); } }

  return <div className="builds-layout">
    <div className="builds-header">
      <div className="builds-header-left">
        <h1>产物中心</h1>
        <dl className="build-summary-inline">{summary.map(item => <div key={item.label}><dt>{item.label}</dt><dd className="mono">{item.value}</dd></div>)}</dl>
      </div>
      <div className="heading-actions">
        <span className="subtle-action builds-poll-hint"><ShieldCheck size={13} />SHA-256 校验</span>
        <Button variant="primary" onClick={async () => { if (service.runtime.kind === 'desktop') { const path = await service.runtime.chooseFile(); if (path) await importPath(path); } else setImporting(true); }}><Plus size={15} />导入本地产物</Button>
      </div>
    </div>

    <section className="panel build-panel">
      <div className="builds-toolbar">
        <div className="build-tabs">
          {[{ id: 'all', label: '所有来源' }, { id: 'remote', label: '云端产物' }, { id: 'local', label: '本地产物' }, { id: 'downloaded', label: '已保存' }].map(t =>
            <button key={t.id} onClick={() => setSource(t.id)} className={source === t.id ? 'selected' : ''}>{t.label}</button>
          )}
        </div>
        <div className="table-filters builds-filters">
          <div className="filter-search"><Search size={14} /><input aria-label="筛选产物" value={query} onChange={e => setQuery(e.target.value)} placeholder="搜索产物名称或项目…" /></div>
        </div>
      </div>

      {items.length ? <div className="table-scroll"><table className="runs-table"><thead><tr><th>产物名称</th><th>项目</th><th>大小</th><th>创建时间</th><th>操作</th></tr></thead><tbody>{items.map(a => {
        const canUseLocal = !!a.localPath && a.storageState !== 'runner';
        const isPackage = !a.role || a.role === 'package';
        return <tr key={a.id} className="artifact-row"><td><div className="artifact-name"><span className="file-icon"><FileArchive size={20} /></span><div><strong>{a.name}</strong><small title={a.sha256 || '下载后计算哈希'}>{a.platform ? `${a.platform}` : a.origin === 'local' ? '本地构建' : '远程构建'}{a.role && a.role !== 'package' ? ` · ${a.role}` : ''}<span className="dot-sep">·</span><span className="mono">{a.sha256 ? a.sha256.slice(0, 12) : a.kind}</span></small></div></div></td><td className="muted">{a.projectName}</td><td className="mono">{bytes(a.sizeBytes)}</td><td className="mono muted">{dateTime(a.createdAt)}</td><td><div className="row-actions"><button className="icon-btn" aria-label={a.name + '体积对比'} onClick={() => setHistory(a)}><ChartNoAxesColumn size={15} /></button>{canUseLocal && a.origin === 'remote' && <button className="icon-btn" aria-label={a.name + '清理缓存'} onClick={() => setClearing(a)}><Trash2 size={14} /></button>}{canUseLocal ? <><Button onClick={() => service.runtime.reveal(a.localPath!).catch(e => notify(String(e), true))}><FolderOpen size={14} />位置</Button>{isPackage && <Button onClick={() => setRelease(a)}><Rocket size={14} />发布</Button>}</> : a.externalUrl ? <Button onClick={() => service.runtime.openUrl(a.externalUrl!).catch(e => notify(String(e), true))}><ExternalLink size={14} />打开</Button> : a.storageState === 'runner' ? <span className="soft-badge">执行器本地</span> : <Button busy={busy === a.id} disabled={!!busy} onClick={() => download(a.id)}><ArrowDownToLine size={14} />下载</Button>}</div></td></tr>;
      })}</tbody></table></div> : <Empty title="暂无产物" description="在构建详情中加载远程产物，或完成一次本地构建。" action={<Button onClick={() => navigate('builds')}>查看构建 <ArrowUpRight size={14} /></Button>} />}
      <div className="table-footer"><span>显示 {items.length} 个产物</span><span>共 {data.artifacts.length} 个</span></div>
    </section>

    {release && <ReleaseDialog artifact={release} onClose={() => setRelease(undefined)} />}
    {history && <ArtifactHistory artifact={history} onClose={() => setHistory(undefined)} />}
    {clearing && <Modal title="清理下载缓存？" description={clearing.name + ' · 仅删除工作台管理目录中的下载文件，远端产物会保留。'} onClose={() => setClearing(undefined)}><div className="modal-actions"><Button onClick={() => setClearing(undefined)}>取消</Button><Button variant="danger" onClick={async () => { try { await service.clearArtifactCache(clearing.id); await reload(); setClearing(undefined); notify('下载缓存已清理'); } catch (e) { notify(String(e), true); } }}>清理缓存</Button></div></Modal>}
    {importing && <Modal title="导入本地产物" description="文件路径相对于运行服务的本机，可使用绝对路径。" onClose={() => setImporting(false)}><form className="form-stack" onSubmit={e => { e.preventDefault(); importPath(path); }}><Field label="文件路径"><input autoFocus required value={path} onChange={e => setPath(e.target.value)} /></Field><ErrorNote error={error} /><div className="modal-actions"><Button type="button" onClick={() => setImporting(false)}>取消</Button><Button variant="primary" type="submit" busy={busy === 'import'}>导入产物</Button></div></form></Modal>}
  </div>;
}
