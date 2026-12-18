import type { RunStatus } from './models';
export const statusLabels: Record<RunStatus, string> = { running: '运行中', queued: '等待中', success: '已成功', failed: '已失败', cancelled: '已取消' };
export function bytes(size: number) { if (!size) return '0 B'; const i = Math.min(Math.floor(Math.log(size) / Math.log(1024)), 3); return (size / 1024 ** i).toFixed(i ? 1 : 0) + ' ' + ['B', 'KB', 'MB', 'GB'][i]; }
export function duration(ms: number) { const s = Math.max(0, Math.floor(ms / 1000)); return s < 60 ? s + 's' : Math.floor(s / 60) + 'm ' + String(s % 60).padStart(2, '0') + 's'; }
export function relative(date: string) { const m = Math.max(0, Math.floor((Date.now() - Date.parse(date)) / 60000)); if (!Number.isFinite(m)) return '—'; return m < 1 ? '刚刚' : m < 60 ? m + ' 分钟前' : m < 1440 ? Math.floor(m / 60) + ' 小时前' : Math.floor(m / 1440) + ' 天前'; }
export function dateTime(date: string) { return new Date(date).toLocaleString('zh-CN', { month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit' }); }
export function isErrorLine(line: string) { return /(?:\berror\b|\bfatal\b|\bfailed\b|exception|错误|失败)/i.test(line) && !/\b0 errors?\b|\b0 failed\b/i.test(line); }
