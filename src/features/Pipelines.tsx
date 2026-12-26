import { useEffect, useMemo, useState } from 'react';
import {
  CheckCircle2,
  Copy,
  Cpu,
  ExternalLink,
  GitBranch,
  GitCommitHorizontal,
  Laptop,
  Layers,
  Monitor,
  Pencil,
  Play,
  Plus,
  Rocket,
  RotateCw,
  Server,
  Smartphone,
  Square,
  Tag,
  Trash2,
  Tv,
  XCircle,
} from 'lucide-react';
import { useWorkspace } from '../core/context';
import type {
  AgentServerStatus,
  Artifact,
  BuildProfile,
  BuildProfileKind,
  BuildRunner,
  LogLine,
  PipelineExecutor,
  PipelineJob,
  PipelineMode,
  PipelineRun,
  PipelineStatus,
  TargetPlatform,
} from '../core/models';
import { Button, CheckToggle, Empty, ErrorNote, Field, Modal } from '../components/ui';
import { DeployDialog } from '../components/DeployDialog';
import { bytes, dateTime, relative } from '../core/format';

const platformLabels: Record<TargetPlatform, string> = {
  windows: 'Windows',
  macos: 'macOS',
  linux: 'Linux',
  ios: 'iOS',
  android: 'Android',
  tvos: 'tvOS',
  'android-tv': 'Android TV',
  web: 'Web',
  other: '其他',
};

const statusLabels: Record<PipelineStatus, string> = {
  draft: '待启动',
  preparing: '准备中',
  preparation_failed: '准备失败',
  held: '等待门禁',
  queued: '排队中',
  dispatching: '调度中',
  dispatch_unknown: '待核对',
  running: '构建中',
  waiting_approval: '等待确认',
  succeeded: '成功',
  failed: '失败',
  canceled: '已取消',
  canceling: '取消中',
  interrupted: '已中断',
};

const modeLabels: Record<PipelineMode, string> = {
  app: '应用包',
  dependency: '原生依赖',
  chain: '依赖 → 应用',
};

const actionLabels: Record<string, string> = {
  created: '创建计划',
  start: '开始构建',
  resume: '重新准备',
  approve: '确认采用依赖',
  cancel: '请求取消',
  retry: '重试任务',
};

function platformIcon(platform: TargetPlatform) {
  switch (platform) {
    case 'macos':
    case 'linux':
      return Laptop;
    case 'windows':
      return Monitor;
    case 'ios':
    case 'android':
      return Smartphone;
    case 'tvos':
    case 'android-tv':
      return Tv;
    case 'web':
      return Layers;
    default:
      return Cpu;
  }
}

function statusClass(status: PipelineStatus) {
  if (status === 'succeeded') return 'status-success';
  if (status === 'failed' || status === 'preparation_failed' || status === 'interrupted') return 'status-failed';
  if (status === 'running' || status === 'preparing' || status === 'dispatching') return 'status-running';
  if (status === 'waiting_approval' || status === 'dispatch_unknown' || status === 'canceling') return 'status-pending';
  return 'status-queued';
}

function PipelineBadge({ status }: { status: PipelineStatus }) {
  return <span className={'status ' + statusClass(status)}>{statusLabels[status] ?? status}</span>;
}

export function Pipelines({ search }: { search: string }) {
  const { data } = useWorkspace();
  const pipelines = data.pipelines ?? { profiles: [], runners: [], runs: [], events: [] };
  const [tab, setTab] = useState<'overview' | 'runs' | 'config'>('overview');
  const [planOpen, setPlanOpen] = useState<{ mode?: PipelineMode; profileIds?: string[] } | null>(null);
  const [detailId, setDetailId] = useState<string>();
  const [editProfile, setEditProfile] = useState<BuildProfile | 'new' | null>(null);
  const [runnerModal, setRunnerModal] = useState(false);

  const q = search.trim().toLowerCase();
  const filteredRuns = useMemo(
    () =>
      pipelines.runs.filter(r =>
        (r.version + r.buildNumber + r.mode + r.status + r.jobs.map(j => j.platform + j.sourceSha).join(' '))
          .toLowerCase()
          .includes(q),
      ),
    [pipelines.runs, q],
  );

  const platformGroups = useMemo(() => {
    const map = new Map<TargetPlatform, BuildProfile[]>();
    for (const p of pipelines.profiles) {
      const list = map.get(p.platform) ?? [];
      list.push(p);
      map.set(p.platform, list);
    }
    return [...map.entries()];
  }, [pipelines.profiles]);

  const activeRuns = pipelines.runs.filter(r => ['preparing', 'running', 'waiting_approval', 'canceling'].includes(r.status)).length;
  const enabledProfiles = pipelines.profiles.filter(p => p.enabled).length;
  const selectedRun = pipelines.runs.find(r => r.id === detailId);

  return (
    <>
      <div className="page-heading">
        <div>
          <h1>构建矩阵</h1>
        </div>
        <div className="heading-actions">
          <Button onClick={() => setTab('config')}>
            <Plus size={14} />
            配置配方
          </Button>
          <Button variant="primary" onClick={() => setPlanOpen({})} disabled={enabledProfiles === 0}>
            <Play size={13} />
            新建构建计划
          </Button>
        </div>
      </div>

      <dl className="build-summary">
        <div><dt>已启用配方</dt><dd className="mono">{enabledProfiles}</dd></div>
        <div><dt>执行器</dt><dd className="mono">{pipelines.runners.filter(r => !r.disabled).length}</dd></div>
        <div><dt>活跃计划</dt><dd className="mono">{activeRuns}</dd></div>
        <div><dt>历史计划</dt><dd className="mono">{pipelines.runs.length}</dd></div>
      </dl>

      <div className="settings-tabs">
        <button className={tab === 'overview' ? 'active' : ''} onClick={() => setTab('overview')}>平台总览</button>
        <button className={tab === 'runs' ? 'active' : ''} onClick={() => setTab('runs')}>构建记录</button>
        <button className={tab === 'config' ? 'active' : ''} onClick={() => setTab('config')}>配方与执行器</button>
      </div>

      {tab === 'overview' && (
        platformGroups.length ? (
          <div className="pipeline-grid">
            {platformGroups.map(([platform, profiles]) => {
              const Icon = platformIcon(platform);
              const latestJob = pipelines.runs
                .flatMap(r => r.jobs.map(j => ({ job: j, run: r })))
                .find(item => item.job.platform === platform);
              const primary = profiles.find(p => p.enabled && p.kind === 'app') ?? profiles.find(p => p.enabled) ?? profiles[0];
              return (
                <article key={platform} className="panel pipeline-card">
                  <div className="local-card-heading">
                    <span className="local-icon"><Icon size={18} /></span>
                    <div>
                      <h3>{platformLabels[platform]}</h3>
                      <p className="mono">{primary.defaultRef}</p>
                    </div>
                    {latestJob && <PipelineBadge status={latestJob.job.status} />}
                  </div>
                  <div className="pipeline-chips">
                    {profiles.map(p => (
                      <span key={p.id} className={'soft-badge ' + (p.enabled ? '' : 'is-disabled')}>
                        {p.kind === 'app' ? '应用' : '依赖'} · {p.executor === 'github' ? 'GitHub' : p.runnerLabel}
                      </span>
                    ))}
                  </div>
                  <div className="local-card-footer">
                    <button
                      className="text-button"
                      onClick={() => latestJob ? setDetailId(latestJob.run.id) : setEditProfile(primary)}
                    >
                      {latestJob ? `v${latestJob.run.version}+${latestJob.run.buildNumber}` : '编辑配方'}
                    </button>
                    <Button
                      variant="primary"
                      disabled={!primary.enabled}
                      onClick={() => setPlanOpen({ mode: primary.kind, profileIds: [primary.id] })}
                    >
                      <Play size={12} />
                      构建
                    </Button>
                  </div>
                </article>
              );
            })}
          </div>
        ) : (
          <section className="panel">
            <Empty
              title="暂无平台配方"
              description="添加平台配方后即可解析固定提交并生成多端构建计划。"
              icon={<Layers size={26} />}
              action={
                <Button variant="primary" onClick={() => setEditProfile('new')}>
                  <Plus size={14} />
                  添加配方
                </Button>
              }
            />
          </section>
        )
      )}

      {tab === 'runs' && (
        <section className="panel build-panel">
          {filteredRuns.length ? (
            <div className="table-scroll">
              <table className="runs-table">
                <thead>
                  <tr>
                    <th>版本</th>
                    <th>模式</th>
                    <th>状态</th>
                    <th>任务</th>
                    <th>创建时间</th>
                  </tr>
                </thead>
                <tbody>
                  {filteredRuns.map(run => (
                    <tr
                      key={run.id}
                      tabIndex={0}
                      onClick={() => setDetailId(run.id)}
                      onKeyDown={e => (e.key === 'Enter' || e.key === ' ') && setDetailId(run.id)}
                      aria-label={`查看计划 v${run.version}+${run.buildNumber}`}
                    >
                      <td className="mono"><strong>v{run.version}</strong><small className="dot-sep">+</small><small>{run.buildNumber}</small></td>
                      <td>{modeLabels[run.mode]}</td>
                      <td><PipelineBadge status={run.status} /></td>
                      <td className="pipeline-job-pills">
                        {run.jobs.map(j => (
                          <span key={j.id} className="soft-badge">{platformLabels[j.platform]}</span>
                        ))}
                      </td>
                      <td className="time-cell" title={run.createdAt}>
                        {relative(run.createdAt)}
                        <small className="mono">{dateTime(run.createdAt)}</small>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          ) : (
            <Empty
              title="暂无构建计划"
              description="选择平台配方并固定提交 SHA，生成第一份构建计划。"
              icon={<Layers size={26} />}
              action={
                enabledProfiles > 0 && (
                  <Button variant="primary" onClick={() => setPlanOpen({})}>
                    <Plus size={14} />
                    新建构建计划
                  </Button>
                )
              }
            />
          )}
        </section>
      )}

      {tab === 'config' && (
        <div className="pipeline-config-stack">
          <section className="panel">
            <div className="section-heading">
              <h2>构建配方 <span className="count-badge">{pipelines.profiles.length}</span></h2>
              <Button variant="primary" onClick={() => setEditProfile('new')}>
                <Plus size={14} />
                添加配方
              </Button>
            </div>
            {pipelines.profiles.length ? (
              <div className="table-scroll">
                <table>
                  <thead>
                    <tr><th>名称</th><th>平台</th><th>类型</th><th>仓库 / 分支</th><th>执行器</th><th>状态</th><th /></tr>
                  </thead>
                  <tbody>
                    {pipelines.profiles.map(p => <ProfileRow key={p.id} profile={p} onEdit={() => setEditProfile(p)} />)}
                  </tbody>
                </table>
              </div>
            ) : (
              <div className="compact-empty">暂无配方。</div>
            )}
          </section>

          <section className="panel">
            <div className="section-heading">
              <h2>执行器 <span className="count-badge">{pipelines.runners.length}</span></h2>
              <Button onClick={() => setRunnerModal(true)}>
                <Server size={14} />
                注册执行器
              </Button>
            </div>
            <AgentLanBar />
            {pipelines.runners.length ? (
              <div className="table-scroll">
                <table>
                  <thead>
                    <tr><th>名称</th><th>标签</th><th>系统</th><th>最近连接</th><th>状态</th><th /></tr>
                  </thead>
                  <tbody>
                    {pipelines.runners.map(r => <RunnerRow key={r.id} runner={r} />)}
                  </tbody>
                </table>
              </div>
            ) : (
              <div className="compact-empty">尚未注册执行器。</div>
            )}
          </section>
        </div>
      )}

      {planOpen && (
        <PlanModal
          profiles={pipelines.profiles.filter(p => p.enabled)}
          runs={pipelines.runs}
          initialMode={planOpen.mode}
          initialProfileIds={planOpen.profileIds}
          onClose={() => setPlanOpen(null)}
          onCreated={run => {
            setPlanOpen(null);
            setDetailId(run.id);
            setTab('runs');
          }}
        />
      )}
      {selectedRun && <PipelineDetailModal runId={selectedRun.id} onClose={() => setDetailId(undefined)} />}
      {editProfile && (
        <ProfileModal
          profile={editProfile === 'new' ? undefined : editProfile}
          onClose={() => setEditProfile(null)}
        />
      )}
      {runnerModal && <RunnerModal onClose={() => setRunnerModal(false)} />}
    </>
  );
}

function ProfileRow({ profile, onEdit }: { profile: BuildProfile; onEdit: () => void }) {
  const { service, reload, notify } = useWorkspace();
  async function toggle(enabled: boolean) {
    try { await service.saveBuildProfile({ ...profile, enabled }); await reload(); }
    catch (e) { notify(String(e), true); }
  }
  async function remove() {
    try { await service.removeBuildProfile(profile.id); await reload(); notify('已删除配方'); }
    catch (e) { notify(String(e), true); }
  }
  return (
    <tr>
      <td><strong>{profile.name}</strong></td>
      <td>{platformLabels[profile.platform]}</td>
      <td>{profile.kind === 'app' ? '应用' : '依赖'}</td>
      <td className="mono">{profile.repository}<small className="dot-sep">·</small><small>{profile.defaultRef}</small></td>
      <td className="mono">{profile.executor === 'github' ? 'GitHub' : 'Agent'}<small className="dot-sep">·</small><small>{profile.runnerLabel}</small></td>
      <td><CheckToggle checked={profile.enabled} onChange={toggle} label={`启用 ${profile.name}`} /></td>
      <td className="row-actions">
        <button className="icon-btn" aria-label={`编辑 ${profile.name}`} onClick={onEdit}><Pencil size={14} /></button>
        <button className="icon-btn" aria-label={`删除 ${profile.name}`} onClick={remove}><Trash2 size={14} /></button>
      </td>
    </tr>
  );
}

function AgentLanBar() {
  const { data, service, reload, notify } = useWorkspace();
  const [status, setStatus] = useState<AgentServerStatus>();
  const [port, setPort] = useState(String(data.preferences.agentLanPort ?? 19422));
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    service.agentServerStatus().then(s => {
      setStatus(s);
      setPort(String(s.port));
    }).catch(() => {});
  }, [data.preferences.agentLanEnabled, data.preferences.agentLanPort]);

  async function toggle(enabled: boolean) {
    setBusy(true);
    try {
      const parsedPort = Math.min(65535, Math.max(1024, Number(port) || 19422));
      await service.savePreferences({ ...data.preferences, agentLanEnabled: enabled, agentLanPort: parsedPort });
      await reload();
      const s = await service.agentServerStatus();
      setStatus(s);
      notify(enabled ? '已开启局域网执行器监听' : '已关闭局域网执行器监听');
    } catch (e) {
      notify(String(e), true);
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="pipeline-lan-bar">
      <div className="pipeline-lan-toggle">
        <CheckToggle checked={data.preferences.agentLanEnabled === true} disabled={busy} onChange={toggle} label="允许局域网执行器连接" />
        <span>局域网执行器监听</span>
        <input
          className="mono"
          aria-label="执行器监听端口"
          type="number"
          min={1024}
          max={65535}
          value={port}
          disabled={data.preferences.agentLanEnabled === true || busy}
          onChange={e => setPort(e.target.value)}
        />
      </div>
      {status?.enabled && status.urls.length > 0 && (
        <div className="pipeline-lan-urls">
          {status.urls.map(url => (
            <button
              key={url}
              type="button"
              className="soft-badge mono"
              onClick={async () => { await service.runtime.copy(url); notify('已复制监听地址'); }}
            >
              {url} <Copy size={11} />
            </button>
          ))}
        </div>
      )}
    </div>
  );
}

function RunnerRow({ runner }: { runner: BuildRunner }) {
  const { service, reload, notify } = useWorkspace();
  const online = !runner.disabled && !!runner.lastSeenAt && Date.now() - Date.parse(runner.lastSeenAt) < 60000;
  async function toggle(enabled: boolean) {
    try { await service.updateBuildRunner(runner.id, !enabled); await reload(); }
    catch (e) { notify(String(e), true); }
  }
  async function remove() {
    try { await service.removeBuildRunner(runner.id); await reload(); notify('已删除执行器'); }
    catch (e) { notify(String(e), true); }
  }
  return (
    <tr>
      <td><span className="row-actions"><i className={'health-dot ' + (online ? 'healthy' : '')} /><strong>{runner.name}</strong></span></td>
      <td className="mono">{runner.label}</td>
      <td>{platformLabels[runner.platform]}</td>
      <td className="mono">{runner.lastSeenAt ? relative(runner.lastSeenAt) : '—'}</td>
      <td><CheckToggle checked={!runner.disabled} onChange={toggle} label={`启用 ${runner.name}`} /></td>
      <td className="row-actions">
        <button className="icon-btn" aria-label={`删除 ${runner.name}`} onClick={remove}><Trash2 size={14} /></button>
      </td>
    </tr>
  );
}

function ProfileModal({ profile, onClose }: { profile?: BuildProfile; onClose: () => void }) {
  const { data, service, reload, notify } = useWorkspace();
  const [form, setForm] = useState({
    id: profile?.id,
    accountId: profile?.accountId ?? data.accounts[0]?.id ?? '',
    projectId: profile?.projectId ?? '',
    name: profile?.name ?? '',
    kind: (profile?.kind ?? 'app') as BuildProfileKind,
    platform: (profile?.platform ?? 'macos') as TargetPlatform,
    repository: profile?.repository ?? '',
    defaultRef: profile?.defaultRef ?? 'main',
    executor: (profile?.executor ?? 'agent') as PipelineExecutor,
    runnerLabel: profile?.runnerLabel ?? 'mac-local',
    recipeKey: profile?.recipeKey ?? '',
    workflowRepo: profile?.workflowRepo ?? '',
    workflow: profile?.workflow ?? '',
    workflowRef: profile?.workflowRef ?? 'main',
    enabled: profile?.enabled ?? true,
  });
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');

  const accountProjects = data.projects.filter(p => !form.accountId || p.accountId === form.accountId);

  function pickProject(projectId: string) {
    const project = data.projects.find(p => p.id === projectId);
    setForm(f => ({
      ...f,
      projectId,
      accountId: project?.accountId ?? f.accountId,
      repository: project?.fullName ?? f.repository,
      defaultRef: project?.defaultBranch ?? f.defaultRef,
    }));
  }

  async function submit(e: React.FormEvent) {
    e.preventDefault();
    setBusy(true);
    setError('');
    try {
      await service.saveBuildProfile({
        ...form,
        accountId: form.accountId || null,
        projectId: form.projectId || null,
        workflowRepo: form.executor === 'github' && form.workflowRepo ? form.workflowRepo : null,
        workflow: form.executor === 'github' && form.workflow ? form.workflow : null,
        workflowRef: form.executor === 'github' && form.workflowRef ? form.workflowRef : null,
      });
      await reload();
      notify('配方已保存');
      onClose();
    } catch (err) {
      setError(String(err));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Modal title={profile ? '编辑配方' : '添加配方'} description="配置平台、仓库与执行器" onClose={onClose}>
      <form className="form-stack" onSubmit={submit}>
        <Field label="配方名称"><input required value={form.name} onChange={e => setForm({ ...form, name: e.target.value })} placeholder="例如：macOS App" /></Field>
        <div className="form-columns">
          <Field label="目标平台">
            <select value={form.platform} onChange={e => setForm({ ...form, platform: e.target.value as TargetPlatform })}>
              {(Object.keys(platformLabels) as TargetPlatform[]).map(k => <option key={k} value={k}>{platformLabels[k]}</option>)}
            </select>
          </Field>
          <Field label="构建类型">
            <select value={form.kind} onChange={e => setForm({ ...form, kind: e.target.value as BuildProfileKind })}>
              <option value="app">应用包</option>
              <option value="dependency">原生依赖</option>
            </select>
          </Field>
        </div>
        <div className="form-columns">
          <Field label="托管账号">
            <select value={form.accountId} onChange={e => setForm({ ...form, accountId: e.target.value, projectId: '' })}>
              <option value="">不关联</option>
              {data.accounts.map(a => <option key={a.id} value={a.id}>{a.name} ({a.provider})</option>)}
            </select>
          </Field>
          <Field label="关联项目">
            <select value={form.projectId} onChange={e => pickProject(e.target.value)}>
              <option value="">手动填写仓库</option>
              {accountProjects.map(p => <option key={p.id} value={p.id}>{p.fullName}</option>)}
            </select>
          </Field>
        </div>
        <div className="form-columns">
          <Field label="代码仓库"><input required value={form.repository} onChange={e => setForm({ ...form, repository: e.target.value })} placeholder="owner/repo" /></Field>
          <Field label="默认分支 / 引用"><input required value={form.defaultRef} onChange={e => setForm({ ...form, defaultRef: e.target.value })} placeholder="main" /></Field>
        </div>
        <div className="form-columns">
          <Field label="执行方式">
            <select value={form.executor} onChange={e => setForm({ ...form, executor: e.target.value as PipelineExecutor })}>
              <option value="agent">本地 / 局域网执行器</option>
              <option value="github">GitHub Actions</option>
            </select>
          </Field>
          <Field label="队列标签"><input required value={form.runnerLabel} onChange={e => setForm({ ...form, runnerLabel: e.target.value })} placeholder="mac-local" /></Field>
        </div>
        <Field label="本机配方标识"><input required value={form.recipeKey} onChange={e => setForm({ ...form, recipeKey: e.target.value })} placeholder="app-macos" /></Field>
        {form.executor === 'github' && (
          <div className="form-columns">
            <Field label="工作流仓库"><input value={form.workflowRepo} onChange={e => setForm({ ...form, workflowRepo: e.target.value })} placeholder="留空则同代码仓库" /></Field>
            <Field label="工作流文件"><input required value={form.workflow} onChange={e => setForm({ ...form, workflow: e.target.value })} placeholder="build.yml" /></Field>
            <Field label="工作流分支"><input required value={form.workflowRef} onChange={e => setForm({ ...form, workflowRef: e.target.value })} placeholder="main" /></Field>
          </div>
        )}
        <label className="check-line"><input type="checkbox" checked={form.enabled} onChange={e => setForm({ ...form, enabled: e.target.checked })} />启用此配方</label>
        <ErrorNote error={error} />
        <div className="modal-actions">
          <Button type="button" onClick={onClose}>取消</Button>
          <Button type="submit" variant="primary" busy={busy}>保存</Button>
        </div>
      </form>
    </Modal>
  );
}

function RunnerModal({ onClose }: { onClose: () => void }) {
  const { service, reload, notify } = useWorkspace();
  const [name, setName] = useState('');
  const [label, setLabel] = useState('windows-local');
  const [platform, setPlatform] = useState<TargetPlatform>('windows');
  const [token, setToken] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');

  async function submit(e: React.FormEvent) {
    e.preventDefault();
    setBusy(true);
    setError('');
    try {
      const res = await service.registerBuildRunner({ name, label, platform });
      setToken(res.token);
      await reload();
    } catch (err) {
      setError(String(err));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Modal title="注册执行器" description="执行器使用令牌主动连接工作台" onClose={onClose}>
      {token ? (
        <div className="form-stack">
          <div className="warning-box">此令牌仅显示一次，请立即保存至执行器环境变量。</div>
          <div className="input-with-button">
            <input readOnly className="mono" aria-label="执行器令牌" value={token} />
            <Button onClick={async () => { await service.runtime.copy(token); notify('已复制'); }}>
              <Copy size={14} />
              复制
            </Button>
          </div>
          <div className="modal-actions">
            <Button variant="primary" onClick={onClose}>完成</Button>
          </div>
        </div>
      ) : (
        <form className="form-stack" onSubmit={submit}>
          <Field label="机器名称"><input required value={name} onChange={e => setName(e.target.value)} placeholder="例如：Windows 构建机" /></Field>
          <div className="form-columns">
            <Field label="队列标签"><input required value={label} onChange={e => setLabel(e.target.value)} placeholder="windows-local" /></Field>
            <Field label="机器系统">
              <select value={platform} onChange={e => setPlatform(e.target.value as TargetPlatform)}>
                {(Object.keys(platformLabels) as TargetPlatform[]).map(k => <option key={k} value={k}>{platformLabels[k]}</option>)}
              </select>
            </Field>
          </div>
          <ErrorNote error={error} />
          <div className="modal-actions">
            <Button type="button" onClick={onClose}>取消</Button>
            <Button type="submit" variant="primary" busy={busy}>注册</Button>
          </div>
        </form>
      )}
    </Modal>
  );
}

function PlanModal({
  profiles,
  runs,
  initialMode,
  initialProfileIds,
  onClose,
  onCreated,
}: {
  profiles: BuildProfile[];
  runs: PipelineRun[];
  initialMode?: PipelineMode;
  initialProfileIds?: string[];
  onClose: () => void;
  onCreated: (run: PipelineRun) => void;
}) {
  const { service, reload, notify } = useWorkspace();
  const [mode, setMode] = useState<PipelineMode>(initialMode ?? 'app');
  const [version, setVersion] = useState('0.1.0');
  const [buildNumber, setBuildNumber] = useState('1');
  const [selected, setSelected] = useState<string[]>(initialProfileIds ?? []);
  const [refs, setRefs] = useState<Record<string, string>>({});
  const [dependencyRunId, setDependencyRunId] = useState('');
  const [createTags, setCreateTags] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');

  const available = profiles.filter(p => mode === 'chain' || p.kind === mode);
  const depRuns = runs.filter(r => r.jobs.some(j => j.kind === 'dependency' && j.status === 'succeeded'));

  function toggleProfile(id: string) {
    setSelected(prev => prev.includes(id) ? prev.filter(x => x !== id) : [...prev, id]);
  }

  async function submit(e: React.FormEvent) {
    e.preventDefault();
    setBusy(true);
    setError('');
    try {
      const requestId = crypto.randomUUID();
      const created = await service.createPipelinePlan({
        requestId,
        mode,
        version,
        buildNumber,
        createTags,
        dependencyRunId: mode === 'app' && dependencyRunId ? dependencyRunId : undefined,
        profileIds: selected,
        refs,
      });
      await reload();
      notify('构建计划已生成');
      onCreated(created);
    } catch (err) {
      setError(String(err));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Modal title="新建构建计划" description="解析并固定提交 SHA，核对后再启动" onClose={onClose}>
      <form className="form-stack" onSubmit={submit}>
        <Field label="构建模式">
          <select
            value={mode}
            onChange={e => {
              const next = e.target.value as PipelineMode;
              setMode(next);
              setSelected([]);
            }}
          >
            <option value="app">应用包</option>
            <option value="dependency">原生依赖</option>
            <option value="chain">依赖 → 确认采用 → 应用</option>
          </select>
        </Field>
        <div className="form-columns">
          <Field label="版本号"><input required value={version} onChange={e => setVersion(e.target.value)} placeholder="1.0.0" /></Field>
          <Field label="构建号"><input required value={buildNumber} onChange={e => setBuildNumber(e.target.value)} placeholder="100" /></Field>
        </div>
        {mode === 'app' && depRuns.length > 0 && (
          <Field label="复用已有依赖构建">
            <select value={dependencyRunId} onChange={e => setDependencyRunId(e.target.value)}>
              <option value="">沿用源码锁定依赖</option>
              {depRuns.map(r => <option key={r.id} value={r.id}>v{r.version}+{r.buildNumber}</option>)}
            </select>
          </Field>
        )}
        <div className="field">
          <span>选择平台配方</span>
          <div className="pipeline-picker">
            {available.map(p => (
              <div key={p.id} className="pipeline-picker-row">
                <label className="check-line">
                  <input type="checkbox" checked={selected.includes(p.id)} onChange={() => toggleProfile(p.id)} />
                  <span>{p.name}</span>
                  <small className="mono">{platformLabels[p.platform]} · {p.kind === 'app' ? '应用' : '依赖'}</small>
                </label>
                {selected.includes(p.id) && (
                  <input
                    className="mono"
                    aria-label={`${p.name} 分支`}
                    value={refs[p.id] ?? ''}
                    onChange={e => setRefs(prev => ({ ...prev, [p.id]: e.target.value }))}
                    placeholder={p.defaultRef}
                  />
                )}
              </div>
            ))}
          </div>
        </div>
        <label className="check-line"><input type="checkbox" checked={createTags} onChange={e => setCreateTags(e.target.checked)} />创建不可变构建 tag（builds/ 命名空间）</label>
        <ErrorNote error={error} />
        <div className="modal-actions">
          <Button type="button" onClick={onClose}>取消</Button>
          <Button type="submit" variant="primary" busy={busy} disabled={selected.length === 0}>生成构建计划</Button>
        </div>
      </form>
    </Modal>
  );
}

function PipelineDetailModal({ runId, onClose }: { runId: string; onClose: () => void }) {
  const { data, service, reload, notify } = useWorkspace();
  const [run, setRun] = useState<PipelineRun>();
  const [jobId, setJobId] = useState<string>();
  const [tab, setTab] = useState<'logs' | 'provenance' | 'events'>('logs');
  const [logs, setLogs] = useState<LogLine[]>([]);
  const [deploying, setDeploying] = useState<Artifact>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');

  async function refresh() {
    try {
      const detail = await service.pipelineDetail(runId);
      setRun(detail);
      setJobId(prev => prev && detail.jobs.some(j => j.id === prev) ? prev : detail.jobs[0]?.id);
    } catch (e) {
      setError(String(e));
    }
  }

  useEffect(() => { refresh(); }, [runId]);

  const selectedJob: PipelineJob | undefined = run?.jobs.find(j => j.id === jobId);
  const jobArtifacts = selectedJob
    ? data.artifacts.filter(a => a.jobId === selectedJob.id && (a.attempt ?? 1) === selectedJob.attempt)
    : [];

  useEffect(() => {
    if (!selectedJob) { setLogs([]); return; }
    service.pipelineLogs(selectedJob.id, selectedJob.attempt).then(setLogs).catch(() => {});
  }, [selectedJob?.id, selectedJob?.attempt]);

  async function act(action: 'start' | 'resume' | 'approve' | 'cancel') {
    setBusy(true);
    setError('');
    try {
      const updated = await service.pipelineAction(runId, action);
      setRun(updated);
      await reload();
      notify(actionLabels[action]);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }

  async function retry(id: string) {
    setBusy(true);
    setError('');
    try {
      const updated = await service.retryPipelineJob(runId, id);
      setRun(updated);
      await reload();
      notify('已重新入队');
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Modal title={run ? `构建计划 v${run.version}+${run.buildNumber}` : '构建计划'} description={run ? `${modeLabels[run.mode]} · ${run.jobs.length} 个任务` : '查看构建计划详情'} onClose={onClose} wide>
      {run ? (
        <div className="form-stack">
          <div className="run-detail-meta">
            <PipelineBadge status={run.status} />
            <span>{modeLabels[run.mode]}</span>
            <span className="mono">{dateTime(run.createdAt)}</span>
            <div className="row-actions" style={{ marginLeft: 'auto' }}>
              {run.status === 'draft' && <Button variant="primary" busy={busy} onClick={() => act('start')}><Play size={13} />开始构建</Button>}
              {run.status === 'preparation_failed' && <Button variant="primary" busy={busy} onClick={() => act('resume')}><RotateCw size={13} />重新准备</Button>}
              {run.status === 'waiting_approval' && <Button variant="primary" busy={busy} onClick={() => act('approve')}><CheckCircle2 size={13} />采用依赖并继续</Button>}
              {!['draft', 'succeeded', 'failed', 'canceled', 'canceling', 'interrupted'].includes(run.status) && (
                <Button busy={busy} onClick={() => act('cancel')}><Square size={12} />取消</Button>
              )}
            </div>
          </div>

          <div className="pipeline-job-list">
            {run.jobs.map(job => (
              <button
                key={job.id}
                type="button"
                className={'pipeline-job-card ' + (job.id === jobId ? 'active' : '')}
                onClick={() => setJobId(job.id)}
              >
                <div className="pipeline-job-head">
                  <strong>{platformLabels[job.platform]} · {job.kind === 'app' ? '应用' : '依赖'}</strong>
                  <PipelineBadge status={job.status} />
                </div>
                <div className="pipeline-job-meta mono">
                  <span><GitCommitHorizontal size={12} />{job.sourceSha.slice(0, 8)}</span>
                  <span>#{job.attempt}</span>
                </div>
              </button>
            ))}
          </div>

          <ErrorNote error={error || run.error || ''} />

          <div className="detail-tabs">
            <button className={tab === 'logs' ? 'active' : ''} onClick={() => setTab('logs')}>日志</button>
            <button className={tab === 'provenance' ? 'active' : ''} onClick={() => setTab('provenance')}>来源与依赖</button>
            <button className={tab === 'events' ? 'active' : ''} onClick={() => setTab('events')}>操作记录</button>
            {selectedJob && (selectedJob.status === 'failed' || selectedJob.status === 'interrupted') && (
              <Button style={{ marginLeft: 'auto' }} busy={busy} onClick={() => retry(selectedJob.id)}>
                <RotateCw size={12} />重试此平台
              </Button>
            )}
          </div>

          {tab === 'logs' && (
            <div className="deployment-output mono">
              {logs.length ? logs.map(l => <div key={l.seq}>{l.text}</div>) : <span className="muted">暂无日志。</span>}
            </div>
          )}

          {tab === 'provenance' && selectedJob && (
            <div className="pipeline-provenance">
              <div><span>仓库</span><code className="mono">{selectedJob.profileSnapshot.repository}</code></div>
              <div><span>分支</span><code className="mono"><GitBranch size={12} /> {selectedJob.profileSnapshot.defaultRef}</code></div>
              <div><span>提交</span><code className="mono">{selectedJob.sourceSha}</code></div>
              <div><span>配方</span><code className="mono">{selectedJob.profileSnapshot.recipeKey}</code></div>
              <div><span>Tag</span><code className="mono">{selectedJob.tag ? <><Tag size={12} /> {selectedJob.tag}</> : '—'}</code></div>
              {selectedJob.externalUrl && (
                <div><span>远端任务</span><button type="button" className="text-button mono" onClick={() => service.runtime.openUrl(selectedJob.externalUrl!)}>{selectedJob.externalUrl} <ExternalLink size={12} /></button></div>
              )}
              <div><span>依赖产物</span><code className="mono">{selectedJob.dependencies.length ? selectedJob.dependencies.map(d => d.name).join('、') : '—'}</code></div>
              {selectedJob.error && <div><span>错误</span><code className="danger-text"><XCircle size={12} /> {selectedJob.error}</code></div>}
              {jobArtifacts.length > 0 && (
                <div>
                  <span>归档产物</span>
                  <div className="pipeline-artifacts">
                    {jobArtifacts.map(a => {
                      const canPublish = (!a.role || a.role === 'package') && !!a.localPath && a.storageState !== 'runner';
                      return (
                        <div key={a.id} className="pipeline-artifact-row">
                          <span className="mono">{a.name}</span>
                          <small className="muted">{bytes(a.sizeBytes)}{a.role ? ` · ${a.role}` : ''}</small>
                          {a.externalUrl ? (
                            <Button onClick={() => service.runtime.openUrl(a.externalUrl!).catch(e => notify(String(e), true))}>
                              <ExternalLink size={12} />打开
                            </Button>
                          ) : canPublish ? (
                            <Button onClick={() => setDeploying(a)}>
                              <Rocket size={12} />发布
                            </Button>
                          ) : a.storageState === 'runner' ? (
                            <span className="soft-badge">执行器本地</span>
                          ) : null}
                        </div>
                      );
                    })}
                  </div>
                </div>
              )}
            </div>
          )}

          {tab === 'events' && (
            <div className="timeline">
              {(run.events ?? []).length ? (run.events ?? []).map(ev => (
                <div key={ev.id} className="timeline-row">
                  <div>
                    <h3>{actionLabels[ev.action] ?? ev.action}</h3>
                    <p>{ev.detail}</p>
                  </div>
                  <time>{relative(ev.createdAt)}</time>
                </div>
              )) : <div className="compact-empty">暂无操作记录。</div>}
            </div>
          )}
        </div>
      ) : (
        <ErrorNote error={error} />
      )}
      {deploying && <DeployDialog artifact={deploying} onClose={() => setDeploying(undefined)} />}
    </Modal>
  );
}
