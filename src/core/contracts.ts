import type { Account, AccountInput, Approval, Artifact, BuildRun, DeployTarget, Json, LocalTask, LogLine, NotificationRule, Preferences, ProjectPage, ProjectPageInput, ProjectSource, RefreshResult, ReleaseInput, Snapshot, Workflow } from './models';

/** Only the runtime adapter knows about Tauri, HTTP, native dialogs and the OS. */
export interface RuntimeAdapter {
  readonly kind: 'desktop' | 'web';
  invoke<T>(operation: string, args?: Record<string, unknown>): Promise<T>;
  subscribe(listener: () => void): Promise<() => void>;
  chooseDirectory(): Promise<string | null>;
  chooseFile(): Promise<string | null>;
  reveal(path: string): Promise<void>;
  openUrl(url: string): Promise<void>;
  copy(text: string): Promise<void>;
  requestNotifications(): Promise<void>;
}

/** Provider-specific networking and credentials stay in the Rust Core. */
export interface PlatformProvider {
  readonly kind: Account['provider'];
  checkAccount(accountId: string): Promise<Account>;
  listProjects(accountId: string): Promise<ProjectSource[]>;
  listRuns(accountId: string, projectId: string): Promise<BuildRun[]>;
  listWorkflows(accountId: string, projectId: string): Promise<Workflow[]>;
  trigger(accountId: string, projectId: string, workflowId: string, branch: string, confirmed: boolean): Promise<void>;
  rerun(runId: string, confirmed: boolean): Promise<void>;
  cancel(runId: string): Promise<void>;
  fetchLogs(runId: string): Promise<void>;
  listArtifacts(runId: string): Promise<Artifact[]>;
  download(artifactId: string): Promise<Artifact>;
}

export interface WorkspaceService {
  snapshot(): Promise<Snapshot>;
  refresh(): Promise<RefreshResult>;
  saveAccount(input: AccountInput): Promise<Account>;
  removeAccount(id: string): Promise<void>;
  discoverProjects(accountId: string): Promise<ProjectSource[]>;
  projectPage(accountId: string, input?: ProjectPageInput): Promise<ProjectPage>;
  setProjectEnabled(id: string, enabled: boolean): Promise<void>;
  workflows(accountId: string, projectId: string): Promise<Workflow[]>;
  trigger(accountId: string, projectId: string, workflowId: string, branch: string, confirmed: boolean): Promise<void>;
  runAction(runId: string, action: 'rerun' | 'cancel', confirmed?: boolean): Promise<void>;
  fetchRunDetails(runId: string): Promise<void>;
  logs(runId: string, after?: number, limit?: number): Promise<LogLine[]>;
  downloadArtifact(id: string): Promise<Artifact>;
  importArtifact(path: string): Promise<Artifact>;
  clearArtifactCache(id: string): Promise<void>;
  saveLocalTask(task: LocalTask): Promise<LocalTask>;
  removeLocalTask(id: string): Promise<void>;
  startLocalTask(id: string): Promise<BuildRun>;
  saveTarget(target: DeployTarget): Promise<DeployTarget>;
  removeTarget(id: string): Promise<void>;
  deploy(artifactId: string, targetId: string, confirmed: boolean): Promise<string>;
  publishRelease(input: ReleaseInput): Promise<string>;
  saveNotificationRule(rule: NotificationRule): Promise<NotificationRule>;
  removeNotificationRule(id: string): Promise<void>;
  savePreferences(preferences: Preferences): Promise<Preferences>;
  resolveApproval(id: string, approve: boolean): Promise<Approval>;
  connectionConfig(kind: 'mcp' | 'web'): Promise<Json>;
  runtime: RuntimeAdapter;
}
