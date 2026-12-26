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
export type ProjectScope = 'all' | 'owner' | 'member' | 'enabled';
export type ProjectVisibility = 'all' | 'private' | 'public';
export type ProjectSort = 'updated' | 'pushed' | 'name';
export interface ProjectSource {
  id: string; accountId: string; externalId: string; fullName: string;
  defaultBranch: string; enabled: boolean; groupTag: string; webUrl?: string;
  updatedAt?: string; pushedAt?: string; visibility?: 'public' | 'private' | 'internal';
  archived?: boolean; ownerLogin?: string; isOwner?: boolean;
}
export interface ProjectPage {
  items: ProjectSource[]; page: number; pageSize: number; query: string;
  scope?: ProjectScope; visibility?: ProjectVisibility; sort?: ProjectSort;
  hasNext: boolean; total: number | null; fetchedAt: string; fromCache: boolean; notice: string | null;
}
export interface ProjectPageInput {
  page?: number; query?: string; refresh?: boolean;
  scope?: ProjectScope; visibility?: ProjectVisibility; sort?: ProjectSort;
}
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
  pipelineRunId?: string; jobId?: string; attempt?: number; role?: 'package' | 'log' | 'provenance';
  platform?: TargetPlatform; sourceSha?: string; tag?: string;
  storageState?: 'local' | 'runner' | 'remote'; stored?: boolean; externalUrl?: string; version?: string;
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
  agentLanEnabled?: boolean; agentLanPort?: number;
}
export interface AgentServerStatus { enabled: boolean; port: number; urls: string[]; }
export interface Snapshot {
  accounts: Account[]; projects: ProjectSource[]; runs: BuildRun[]; artifacts: Artifact[];
  localTasks: LocalTask[]; targets: DeployTarget[]; notificationRules: NotificationRule[];
  events: ActivityEvent[]; approvals: Approval[]; preferences: Preferences; deployments?: Deployment[];
  pipelines?: PipelineSnapshot;
}
export type TargetPlatform = 'windows' | 'macos' | 'linux' | 'ios' | 'android' | 'tvos' | 'android-tv' | 'web' | 'other';
export type BuildProfileKind = 'app' | 'dependency';
export type PipelineMode = 'app' | 'dependency' | 'chain';
export type PipelineExecutor = 'agent' | 'github';
export type PipelineStatus = 'draft' | 'preparing' | 'preparation_failed' | 'held' | 'queued' | 'dispatching' | 'dispatch_unknown' | 'running' | 'waiting_approval' | 'succeeded' | 'failed' | 'canceled' | 'canceling' | 'interrupted';

export interface BuildProfile {
  id: string; accountId?: string | null; projectId?: string | null;
  name: string; kind: BuildProfileKind; platform: TargetPlatform;
  repository: string; defaultRef: string; executor: PipelineExecutor;
  runnerLabel: string; recipeKey: string;
  workflowRepo?: string | null; workflow?: string | null; workflowRef?: string | null;
  enabled: boolean;
}
export interface BuildRunner {
  id: string; name: string; label: string; platform: TargetPlatform;
  disabled: boolean; recipes: { name: string; acceptsDependencies?: boolean }[];
  lastSeenAt?: string | null;
}
export interface PipelineJob {
  id: string; runId: string; profileId?: string | null; profileSnapshot: BuildProfile;
  kind: BuildProfileKind; platform: TargetPlatform; sourceSha: string; tag: string;
  status: PipelineStatus; attempt: number; runnerId?: string | null;
  externalId?: string | null; externalUrl?: string | null;
  error?: string; dependencies: Artifact[]; startedAt?: string | null; finishedAt?: string | null;
}
export interface PipelineEvent {
  id: string; runId: string; jobId?: string | null; actor: string;
  action: string; detail: string; createdAt: string;
}
export interface PipelineRun {
  id: string; requestId: string; mode: PipelineMode; version: string; buildNumber: string;
  dependencyRunId?: string | null; createTags: boolean; status: PipelineStatus;
  actor: string; approvedBy?: string | null; approvedAt?: string | null;
  error?: string; createdAt: string; jobs: PipelineJob[]; events?: PipelineEvent[];
}
export interface PipelineSnapshot {
  profiles: BuildProfile[]; runners: BuildRunner[]; runs: PipelineRun[]; events: PipelineEvent[];
}
export interface PipelinePlanInput {
  requestId: string; mode: PipelineMode; version: string; buildNumber: string;
  dependencyRunId?: string; createTags: boolean; profileIds: string[];
  refs?: Record<string, string>;
}
export interface RegisteredRunner { runner: BuildRunner; token: string; }
export interface Deployment { id: string; artifactId: string; artifactName: string; targetId: string; targetName: string; env: Environment; status: 'running' | 'success' | 'failed'; createdAt: string; finishedAt?: string; output?: string; }
export interface Workflow { id: string; name: string; path: string; }
export interface ReleaseInput {
  artifactIds: string[]; accountId: string; projectId: string; tag: string; name: string;
  body: string; draft: boolean; prerelease: boolean; confirmed: boolean;
}
export interface RefreshResult { accounts: number; runs: number; errors: { accountId: string; message: string }[]; }
