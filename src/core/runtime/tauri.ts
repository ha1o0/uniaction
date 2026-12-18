import type { RuntimeAdapter } from '../contracts';
export const tauriRuntime: RuntimeAdapter = {
  kind: 'desktop',
  async invoke<T>(operation: string, args = {}) {
    const { invoke } = await import('@tauri-apps/api/core');
    return invoke<T>('execute', { operation, args });
  },
  async subscribe(listener) { const { listen } = await import('@tauri-apps/api/event'); return listen('workspace-changed', listener); },
  async chooseDirectory() { const { open } = await import('@tauri-apps/plugin-dialog'); return open({ directory: true, multiple: false }); },
  async chooseFile() { const { open } = await import('@tauri-apps/plugin-dialog'); return open({ multiple: false }); },
  async reveal(path) { const { revealItemInDir } = await import('@tauri-apps/plugin-opener'); await revealItemInDir(path); },
  async openUrl(url) { const { openUrl } = await import('@tauri-apps/plugin-opener'); await openUrl(url); },
  async copy(text) { await navigator.clipboard.writeText(text); },
  async requestNotifications() { const { isPermissionGranted, requestPermission } = await import('@tauri-apps/plugin-notification');if (!await isPermissionGranted() && await requestPermission() !== 'granted') throw new Error('系统通知权限未授予'); },
};
