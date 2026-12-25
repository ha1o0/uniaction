export type ProviderKind = 'github' | 'gitlab' | 'gitee' | 'jenkins';
export type RunStatus = 'queued' | 'running' | 'success' | 'failed' | 'cancelled';
export type Environment = 'dev' | 'staging' | 'prod';
export type Json = null | boolean | number | string | Json[] | { [key: string]: Json };

export interface Account {
  id: string; provider: ProviderKind; name: string; baseUrl: string;
  authType: 'pat' | 'basic_token' | 'oauth'; secretRef: string;
  status: 'healthy' | 'expired' | 'unauthorized' | 'unreachable';
  username: string; avatarUrl?: string; lastCheckedAt?: string;
}
export interface AccountInput {
  id?: string; provider: ProviderKind; name: string; baseUrl: string;
  username?: string; token?: string;
}
export interface ProjectSource {
  id: string; accountId: string; externalId: string; fullName: string;
  defaultBranch: string; enabled: boolean; groupTag: string; webUrl?: string;
}
export interface ProjectPage {
  items: ProjectSource[]; page: number; pageSize: number; query: string;
  hasNext: boolean; total: number | null; fetchedAt: string; fromCache: boolean; notice: string | null;
}
export interface ProjectPageInput { page?: number; query?: string; refresh?: boolean; }
export interface BuildRun {
  id: string; externalId: string; sourceType: 'remote' | 'local';
  provider: ProviderKind | 'local'; accountId?: string; projectId?: string;
  projectName: string; title: string; branch: string; commitSha: string;
  status: RunStatus; progress?: number; startedAt: string; durationMs: number;
  logRef: string; webUrl?: string; workflowId?: string; actor?: string;
}
export interface Artifact {
  id: string; externalId?: string; accountId?: string; runId?: string; projectId?: string;
  projectName: string; name: string; kind: 'archive' | 'installer' | 'binary' | 'web_bundle' | 'other';
  sizeBytes: number; sha256: string; origin: 'remote' | 'local';
  localPath?: string; remoteUrl?: string; expiresAt?: string; createdAt: string;
}
export interface LocalTask {
  id: string; name: string; cwd: string; command: string; artifactGlobs: string[];
  branch: string; progressPattern?: string;
}
export interface DeployTarget {
  id: string; name: string; env: Environment; type: 'release' | 'ssh' | 'custom_command';
  config: { accountId?: string; projectId?: string; host?: string; port?: number;
    username?: string; remotePath?: string; command?: string; cwd?: string };
  requireConfirm: boolean;
}
export interface NotificationRule {
  id: string; name: string; enabled: boolean;
  filters: { accountId?: string; projectId?: string; branch?: string; events: string[] };
  channelType: 'system' | 'webhook'; webhookUrl?: string; template: 'generic' | 'slack' | 'discord' | 'feishu' | 'wecom';
}
export interface ActivityEvent {
  id: string; kind: 'build' | 'artifact' | 'deploy' | 'account' | 'system' | 'approval';
  level: 'info' | 'success' | 'warning' | 'error'; title: string; detail: string;
  createdAt: string; runId?: string;
}
export interface LogLine { seq: number; text: string; stream: 'stdout' | 'stderr' | 'system'; }
export interface Approval {
  id: string; operation: string; summary: string; status: 'pending' | 'approved' | 'rejected' | 'completed' | 'failed';
  createdAt: string; result?: string;
}
export interface Preferences {
  theme: 'light' | 'dark' | 'catppuccin' | 'tokyo' | 'nord' | 'gruvbox';
  pollIntervalSeconds: number; closeToTray: boolean; autostart: boolean;
  mcpEnabled: boolean; mcpAllowWrites: boolean; webEnabled: boolean;
}
export interface Snapshot {
  accounts: Account[]; projects: ProjectSource[]; runs: BuildRun[]; artifacts: Artifact[];
  localTasks: LocalTask[]; targets: DeployTarget[]; notificationRules: NotificationRule[];
  events: ActivityEvent[]; approvals: Approval[]; preferences: Preferences; deployments?: Deployment[];
}
export interface Deployment { id: string; artifactId: string; artifactName: string; targetId: string; targetName: string; env: Environment; status: 'running' | 'success' | 'failed'; createdAt: string; finishedAt?: string; output?: string; }
export interface Workflow { id: string; name: string; path: string; }
export interface ReleaseInput {
  artifactIds: string[]; accountId: string; projectId: string; tag: string; name: string;
  body: string; draft: boolean; prerelease: boolean; confirmed: boolean;
}
export interface RefreshResult { accounts: number; runs: number; errors: { accountId: string; message: string }[]; }
