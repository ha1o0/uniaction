import type { RuntimeAdapter } from '../contracts';
let token = sessionStorage.getItem('uniaction-session') ?? '';
export function setSessionToken(value: string) { token = value.trim(); sessionStorage.setItem('uniaction-session', token); }
export const httpRuntime: RuntimeAdapter = {
  kind: 'web',
  async invoke<T>(operation: string, args = {}) {
    const response = await fetch('/api/execute', { method: 'POST', headers: { 'Content-Type': 'application/json', Authorization: 'Bearer ' + token }, body: JSON.stringify({ operation, args }) });
    if (response.status === 401) throw new Error('请连接工作台服务：在设置中输入本机服务会话密钥');
    const data = await response.json();
    if (!response.ok || data.error) throw new Error(data.error ?? '请求失败 (' + response.status + ')');
    return data.result as T;
  },
  async subscribe() { return () => {}; },
  async chooseDirectory() { return null; }, async chooseFile() { return null; },
  async reveal(path) { await this.invoke('reveal', { path }); },
  async openUrl(url) { if (!/^https?:\/\//i.test(url)) throw new Error('无效的网页地址'); window.open(url, '_blank', 'noopener,noreferrer'); },
  async copy(text) { await navigator.clipboard.writeText(text); },
  async requestNotifications() { /* Native notifications are emitted on the server's desktop. */ },
};
