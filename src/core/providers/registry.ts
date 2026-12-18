import type { PlatformProvider, RuntimeAdapter } from '../contracts';
import type { Account } from '../models';
export function createProvider(kind: Account['provider'], r: RuntimeAdapter): PlatformProvider {
  return {
    kind,
    checkAccount: accountId => r.invoke('check_account', { accountId }),
    listProjects: accountId => r.invoke('discover_projects', { accountId }),
    listRuns: (accountId, projectId) => r.invoke('list_runs', { accountId, projectId }),
    listWorkflows: (accountId, projectId) => r.invoke('list_workflows', { accountId, projectId }),
    trigger: (accountId, projectId, workflowId, branch, confirmed) => r.invoke('trigger', { accountId, projectId, workflowId, branch, confirmed }),
    rerun: (runId, confirmed) => r.invoke('run_action', { runId, action: 'rerun', confirmed }),
    cancel: runId => r.invoke('run_action', { runId, action: 'cancel' }),
    fetchLogs: runId => r.invoke('fetch_run_details', { runId }),
    listArtifacts: async runId => { await r.invoke('fetch_run_details', { runId }); return (await r.invoke<import('../models').Snapshot>('snapshot')).artifacts.filter(a => a.runId === runId); },
    download: id => r.invoke('download_artifact', { id }),
  };
}
