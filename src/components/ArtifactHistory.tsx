import type { Artifact } from '../core/models';
import { bytes, dateTime } from '../core/format';
import { useWorkspace } from '../core/context';
import { Button, Modal } from './ui';
export function ArtifactHistory({ artifact, onClose }: { artifact: Artifact; onClose: () => void }) {
  const { data } = useWorkspace();
  const series = data.artifacts.filter(a => a.name === artifact.name && (a.projectId ?? a.projectName) === (artifact.projectId ?? artifact.projectName)).sort((a, b) => Date.parse(a.createdAt) - Date.parse(b.createdAt)).slice(-20);
  const max = Math.max(1, ...series.map(a => a.sizeBytes));
  return <Modal title="产物体积对比" description={artifact.projectName + ' · ' + artifact.name + ' · 最近 ' + series.length + ' 个版本'} onClose={onClose} wide><div className="size-chart">{series.map((a, i) => <div key={a.id} className="size-chart-column"><strong className="mono">{bytes(a.sizeBytes)}</strong><div><span style={{ height: Math.max(2, a.sizeBytes / max * 100) + '%' }} /></div><small className="mono">{dateTime(a.createdAt)}</small></div>)}</div><div className="table-scroll"><table><thead><tr><th>创建时间</th><th>大小</th><th>与上一版本对比</th><th>SHA-256</th></tr></thead><tbody>{series.map((a, i) => { const previous = series[i - 1];const change = previous?.sizeBytes ? (a.sizeBytes - previous.sizeBytes) / previous.sizeBytes * 100 : null;return <tr key={a.id}><td className="mono">{dateTime(a.createdAt)}</td><td className="mono">{bytes(a.sizeBytes)}</td><td className={'mono ' + (change && change > 0 ? 'red' : 'green')}>{change === null ? '—' : (change > 0 ? '+' : '') + change.toFixed(1) + '%'}</td><td className="mono muted">{a.sha256.slice(0, 16) || '尚未下载'}</td></tr>; })}</tbody></table></div><div className="modal-actions"><Button onClick={onClose}>关闭</Button></div></Modal>;
}
