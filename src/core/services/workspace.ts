import type { RuntimeAdapter, WorkspaceService } from '../contracts';
export function createWorkspaceService(runtime: RuntimeAdapter): WorkspaceService {
  const invoke = runtime.invoke.bind(runtime);
  return {
    runtime,
    snapshot: () => invoke('snapshot'), refresh: () => invoke('refresh'),
    saveAccount: input => invoke('save_account', { input }), removeAccount: id => invoke('remove_account', { id }),
    discoverProjects: accountId => invoke('discover_projects', { accountId }),
    projectPage: (accountId, input = {}) => invoke('project_page', { accountId, ...input }),
    setProjectEnabled: (id, enabled) => invoke('set_project_enabled', { id, enabled }),
    workflows: (accountId, projectId) => invoke('list_workflows', { accountId, projectId }),
    trigger: (accountId, projectId, workflowId, branch, confirmed) => invoke('trigger', { accountId, projectId, workflowId, branch, confirmed }),
    runAction: (runId, action, confirmed = false) => invoke('run_action', { runId, action, confirmed }),
    fetchRunDetails: runId => invoke('fetch_run_details', { runId }),
    logs: (runId, after = 0, limit = 1000) => invoke('logs', { runId, after, limit }),
    downloadArtifact: id => invoke('download_artifact', { id }), importArtifact: path => invoke('import_artifact', { path }),
    clearArtifactCache: id => invoke('clear_artifact_cache', { id }),
    saveLocalTask: task => invoke('save_local_task', { task }), removeLocalTask: id => invoke('remove_local_task', { id }),
    startLocalTask: id => invoke('start_local_task', { id }),
    saveTarget: target => invoke('save_target', { target }), removeTarget: id => invoke('remove_target', { id }),
    deploy: (artifactId, targetId, confirmed) => invoke('deploy', { artifactId, targetId, confirmed }),
    publishRelease: input => invoke('publish_release', { input }),
    saveNotificationRule: rule => invoke('save_notification_rule', { rule }), removeNotificationRule: id => invoke('remove_notification_rule', { id }),
    savePreferences: preferences => invoke('save_preferences', { preferences }),
    resolveApproval: (id, approve) => invoke('resolve_approval', { id, approve }),
    connectionConfig: kind => invoke('connection_config', { kind }),
  };
}
