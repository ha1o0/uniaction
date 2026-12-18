import { useState } from 'react';
import { Rocket, ShieldCheck } from 'lucide-react';
import { useWorkspace } from '../core/context';
import type { Artifact, DeployTarget } from '../core/models';
import { bytes } from '../core/format';
import { Button, ErrorNote, Field, Modal } from './ui';
import { ReleaseDialog } from './ReleaseDialog';
export function DeployDialog({ artifact, onClose }: { artifact: Artifact; onClose: () => void }) {
  const { data, service, reload, notify } = useWorkspace();const [targetId, setTargetId] = useState('github-release'), [confirmed, setConfirmed] = useState(false), [busy, setBusy] = useState(false), [error, setError] = useState(''), [release, setRelease] = useState<DeployTarget | 'default'>();
  const target = data.targets.find(t => t.id === targetId);const needsConfirmation = target?.env === 'prod' || target?.requireConfirm;
  if (release) return <ReleaseDialog artifact={artifact} target={release === 'default' ? undefined : release} onClose={onClose} />;
  return <Modal title="发布构建产物" description="核对产物与发布目标，部署前会再次校验文件哈希。" onClose={onClose}><form className="form-stack" onSubmit={async e => { e.preventDefault();if (targetId === 'github-release' || target?.type === 'release') { setRelease(target ?? 'default');return; }setBusy(true);try { await service.deploy(artifact.id, targetId, confirmed);await reload();notify('部署已完成');onClose(); } catch (e) { setError(String(e));await reload(); } finally { setBusy(false); } }}><div className="deploy-artifact-summary"><ShieldCheck size={23} /><div><strong>{artifact.name}</strong><small className="mono">{bytes(artifact.sizeBytes)} · SHA-256 {artifact.sha256.slice(0, 12)}</small></div></div><Field label="发布到"><select value={targetId} onChange={e => { setTargetId(e.target.value);setConfirmed(false); }}><option value="github-release">GitHub Release · 选择仓库与版本</option>{data.targets.map(t => <option key={t.id} value={t.id}>{t.name} · {t.env}</option>)}</select></Field>{needsConfirmation && <label className="check-line warning-box"><input type="checkbox" checked={confirmed} onChange={e => setConfirmed(e.target.checked)} />确认将此产物部署到 {target?.name}（{target?.env}）</label>}<ErrorNote error={error} /><div className="modal-actions"><Button type="button" disabled={busy} onClick={onClose}>取消</Button><Button type="submit" variant="primary" busy={busy} disabled={needsConfirmation && !confirmed}><Rocket size={14} />{targetId === 'github-release' || target?.type === 'release' ? '下一步：版本信息' : '执行部署'}</Button></div></form></Modal>;
}
