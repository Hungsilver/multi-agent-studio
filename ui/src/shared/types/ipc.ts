import type { PostgresConnectionInfo, PostgresConnectionInput, PostgresQueryResponse, PostgresRelation } from './database'
import type {
  AppsAlertPush,
  AppsBatchAction,
  AppsBatchResult,
  AppsCatalogConfig,
  AppShareInfo,
  AppsScanResult,
  DevAppConfig,
  DevAppRuntime,
  IisSiteInfo
} from './apps'
import type {
  AiAttachment,
  AiSession,
  AiTurn,
  CliStatus,
  CompactContextResult,
  EffortLevel,
  NormalizedAgentEvent,
  OrchestratorConfig,
  PermissionMode,
  ProviderId,
  ProviderQuotaStatus,
  ProviderSyncState,
  SessionMemory,
  UsageSummary
} from './ai'
import type {
  AiCommitPlanResult,
  AiExecuteCommitPlanResult,
  AiGenerateCommitRequest,
  AiGenerateCommitResult,
  AiResolveAllConflictsRequest,
  AiResolveAllConflictsResult,
  AiResolveConflictRequest,
  AiResolveConflictResult,
  BranchInfo,
  CommitDetail,
  CommitNode,
  CommitRangeDiff,
  DiffResult,
  FileChange,
  GitActionResult,
  GitAiProgressEvent,
  GitGraphQuery,
  GitMergeResult,
  HunkAction,
  MergeConflictFile,
  MergeWorktreeResult,
  ReflogEntry,
  RemoteInfo,
  RepoOperationState,
  RepoSummary,
  ResetMode,
  StashEntry,
  WorktreeInfo
} from './git'
import type { CleanResult, FolderSizes, HealthChecks, HealthSnapshot, JunkGroup, JunkId, StartupApp, StartupSource, WindowsSettingsPage } from './health'
import type { McpServerInfo, PromptTemplate, RuleFile, SkillItem } from './governance'
import type {
  AppSettings,
  AppUpdateInfo,
  AppVersionInfo,
  FileTreeEntry,
  PtyCreateOptions,
  PtySessionInfo,
  WorkspaceFileContent,
  WorkspaceRecord
} from './workspace'

export interface SendPromptRequest {
  sessionId: string
  prompt: string
  provider?: ProviderId
  model?: string
  effort?: EffortLevel
  permissionMode?: PermissionMode
  attachments?: AiAttachment[]
  orchestrator?: OrchestratorConfig
}

export interface HistoryHit {
  sessionId: string
  sessionTitle: string
  provider: ProviderId
  turnId: string
  turnIndex: number
  createdAt: string
  role: 'user' | 'assistant'
  snippet: string
}

export interface FileTextHit {
  relPath: string
  line: number
  text: string
}

export interface CreateSessionRequest {
  workspacePath: string
  provider: ProviderId
  model?: string
  effort?: EffortLevel
  permissionMode?: PermissionMode
  title?: string
  useWorktree?: boolean
  worktreeBranchName?: string
}

export interface AiStreamPushEvent {
  sessionId: string
  turnId: string
  event: NormalizedAgentEvent
}

export interface AiSessionStatusPush {
  sessionId: string
  status: 'idle' | 'running' | 'error'
}

export interface PtyDataPush {
  ptyId: string
  data: string
}

export interface PtyExitPush {
  ptyId: string
  exitCode: number
}

export interface WorkspaceApi {
  connectPostgres: (input: PostgresConnectionInput, credential?: string) => Promise<PostgresConnectionInfo>
  /** Reconnect an open connection to another database on the same server (same id). */
  switchPostgresDatabase: (id: string, database: string) => Promise<PostgresConnectionInfo>
  cancelPostgresQuery: (id: string) => Promise<void>
  /** Connections the core still holds (e.g. after the UI reloaded). */
  listPostgresConnections: () => Promise<PostgresConnectionInfo[]>
  testPostgres: (input: PostgresConnectionInput, credential?: string) => Promise<void>
  sealPostgresPassword: (input: PostgresConnectionInput, credential?: string) => Promise<string | undefined>
  revealPostgresPassword: (input: PostgresConnectionInput, credential: string) => Promise<string>
  /** Remove a sealed password from the OS credential store. */
  forgetPostgresPassword: (credential: string) => Promise<void>
  listPostgresDatabases: (id: string) => Promise<string[]>
  /** Refused with TX_OPEN while a transaction is open, unless `force` (which rolls it back). */
  disconnectPostgres: (id: string, force?: boolean) => Promise<void>
  listPostgresRelations: (id: string) => Promise<PostgresRelation[]>
  inspectPostgresRelation: (id: string, schema: string, relation: string, mode: 'data' | 'columns') => Promise<PostgresQueryResponse>
  queryPostgres: (id: string, sql: string) => Promise<PostgresQueryResponse>

  // Window controls
  windowMinimize: () => Promise<void>
  windowMaximize: () => Promise<void>
  windowClose: () => Promise<void>
  desktopNote: (action: 'open' | 'focus' | 'close' | 'dock') => Promise<boolean>
  onNoteDocked: (callback: () => void) => () => void
  pickFolder: () => Promise<string | null>
  openInExplorer: (targetPath: string) => Promise<void>
  openInVsCode: (targetPath: string) => Promise<void>
  openExternalUrl: (url: string) => Promise<void>

  // Computer health
  getHealthSnapshot: () => Promise<HealthSnapshot>
  getHealthChecks: () => Promise<HealthChecks>
  endProcesses: (name: string, pids: number[]) => Promise<number>
  /** Starts measuring, or reports progress of the running scan of the same folder. */
  getFolderSizes: (path: string, restart?: boolean) => Promise<FolderSizes>
  stopFolderScan: () => Promise<void>
  scanJunk: () => Promise<JunkGroup[]>
  cleanJunk: (ids: JunkId[]) => Promise<CleanResult>
  listStartupApps: () => Promise<StartupApp[]>
  setStartupApp: (source: StartupSource, name: string, enabled: boolean) => Promise<void>
  openWindowsSettings: (page: WindowsSettingsPage) => Promise<void>

  // Settings & Workspaces
  getSettings: () => Promise<AppSettings>
  updateSettings: (patch: Partial<AppSettings>) => Promise<AppSettings>
  listWorkspaces: () => Promise<WorkspaceRecord[]>
  addWorkspace: (folderPath: string) => Promise<WorkspaceRecord>
  removeWorkspace: (workspaceId: string) => Promise<void>

  // CLI Diagnostics
  getCliStatuses: (forceRefresh?: boolean) => Promise<CliStatus[]>
  installOrUpdateCli: (provider: ProviderId) => Promise<{ ptyId: string; command: string }>

  // App Version & Updates
  getAppVersion: () => Promise<AppVersionInfo>
  checkAppUpdate: () => Promise<AppUpdateInfo | null>
  downloadAppUpdate: () => Promise<{ version: string }>
  installAppUpdate: () => Promise<void>
  runSourceUpdate: () => Promise<{ ptyId: string }>

  // AI Sessions & Orchestrator
  listSessions: () => Promise<AiSession[]>
  createSession: (req: CreateSessionRequest) => Promise<AiSession>
  updateSession: (sessionId: string, patch: Partial<Pick<AiSession, 'title' | 'provider' | 'model' | 'effort' | 'permissionMode' | 'pinned'>>) => Promise<AiSession>
  deleteSession: (sessionId: string) => Promise<void>
  forkSession: (sessionId: string, upToTurnIndex?: number) => Promise<AiSession>
  getSessionDetail: (sessionId: string) => Promise<{
    session: AiSession
    turns: AiTurn[]
    memory: SessionMemory
    providerStates: ProviderSyncState[]
  }>
  switchProvider: (sessionId: string, targetProvider: ProviderId, model?: string) => Promise<{
    session: AiSession
    providerStates: ProviderSyncState[]
    unsyncedTurnsCount: number
  }>
  updateMemory: (sessionId: string, patch: Partial<Omit<SessionMemory, 'sessionId' | 'updatedAt'>>) => Promise<SessionMemory>
  compactMemory: (sessionId: string) => Promise<SessionMemory>
  compactSessionContext: (sessionId: string) => Promise<CompactContextResult>
  sendPrompt: (req: SendPromptRequest) => Promise<{ turnId: string }>
  stopRun: (sessionId: string) => Promise<void>
  importClaudeTranscript: (sessionId: string) => Promise<AiTurn[]>
  getUsageSummary: () => Promise<UsageSummary>
  searchHistory: (query: string) => Promise<HistoryHit[]>
  getProviderQuotas: (forceRefresh?: boolean, agyReferenceCap5h?: number) => Promise<ProviderQuotaStatus[]>

  // Context & Attachments
  searchWorkspaceFiles: (dir: string, query: string) => Promise<string[]>
  searchFileContents: (dir: string, query: string) => Promise<FileTextHit[]>
  /** Opens the save dialog; resolves to the saved path, or null when cancelled. */
  saveTextFile: (title: string, defaultName: string, content: string) => Promise<string | null>
  saveClipboardImage: (sessionId: string, base64DataUrl: string) => Promise<AiAttachment>
  listWorkspaceDir: (rootDir: string, relDir?: string) => Promise<FileTreeEntry[]>
  readWorkspaceFile: (rootDir: string, relPath: string) => Promise<WorkspaceFileContent>
  readExternalFile: (absPath: string) => Promise<WorkspaceFileContent>
  writeWorkspaceFile: (rootDir: string, relPath: string, content: string) => Promise<{ relPath: string; size: number; updatedAt: string }>

  // Governance: Skills, Rules (AGENTS.md), MCP, Prompt Templates
  listSkills: (workspacePath?: string) => Promise<SkillItem[]>
  saveSkill: (input: {
    workspacePath?: string
    scope: 'workspace' | 'global'
    source?: 'claude' | 'agents' | 'gemini' | 'app'
    name: string
    description: string
    tags: string[]
    body: string
    existingFilePath?: string
  }) => Promise<SkillItem>
  deleteSkill: (filePath: string) => Promise<void>
  listRuleFiles: (workspacePath?: string) => Promise<RuleFile[]>
  saveRuleFile: (filePath: string, content: string) => Promise<RuleFile>
  syncAgentsRule: (workspacePath: string, targets: Array<'CLAUDE.md' | 'GEMINI.md'>) => Promise<RuleFile[]>
  listMcpServers: (workspacePath?: string) => Promise<McpServerInfo[]>
  listPromptTemplates: () => Promise<PromptTemplate[]>
  savePromptTemplate: (tpl: PromptTemplate) => Promise<PromptTemplate>
  deletePromptTemplate: (id: string) => Promise<void>

  // Git, Checkpoints & Worktrees
  getRepoSummary: (dir: string, includeDetails?: boolean) => Promise<RepoSummary>
  getWorkingChanges: (dir: string) => Promise<FileChange[]>
  getFileDiff: (dir: string, filePath: string, staged: boolean, code: string) => Promise<DiffResult>
  getTurnDiff: (dir: string, preTreeHash: string, postTreeHash?: string | null) => Promise<FileChange[]>
  getTurnFileDiff: (dir: string, preTreeHash: string, postTreeHash: string | null, filePath: string) => Promise<DiffResult>
  stageFiles: (dir: string, paths: string[], stage: boolean, all?: boolean) => Promise<void>
  commitChanges: (dir: string, message: string, options?: { amend?: boolean }) => Promise<string>
  getLastCommitMessage: (dir: string) => Promise<string>
  revertWorkingFile: (dir: string, change: FileChange) => Promise<void>
  /** `expectedHunk` = the displayed hunk's raw lines; the core refuses if the diff changed since. */
  applyHunkPatch: (dir: string, filePath: string, staged: boolean, action: HunkAction, hunkIndex: number, expectedHunk: string[]) => Promise<void>
  applyLinesPatch: (
    dir: string,
    filePath: string,
    staged: boolean,
    action: HunkAction,
    hunkIndex: number,
    selectedLineIndices: number[],
    expectedHunk: string[]
  ) => Promise<void>
  restoreTurnCheckpoint: (sessionId: string, turnId: string) => Promise<void>
  restoreFileFromTurn: (sessionId: string, turnId: string, filePath: string) => Promise<void>
  listBranches: (dir: string) => Promise<BranchInfo[]>
  getCommitGraph: (dir: string, countOrQuery?: number | GitGraphQuery) => Promise<CommitNode[]>
  getCommitDetail: (dir: string, hash: string) => Promise<CommitDetail>
  getCommitFileDiff: (dir: string, hash: string, filePath: string) => Promise<DiffResult>
  getCommitRangeDiff: (dir: string, fromHash: string, toHash: string) => Promise<CommitRangeDiff>
  getCommitRangeFileDiff: (dir: string, fromHash: string, toHash: string, filePath: string) => Promise<DiffResult>
  getCommitPatch: (dir: string, hash: string) => Promise<string>
  switchBranch: (dir: string, name: string, isRemote: boolean, autoStash?: boolean) => Promise<string>
  createFlowBranch: (dir: string, type: 'feature' | 'fix' | 'bugfix' | 'hotfix', name: string, carry: boolean) => Promise<string>
  pushBranchForMr: (dir: string) => Promise<{ message: string; mrUrl: string | null }>
  getRepoOperationState: (dir: string) => Promise<RepoOperationState>
  fetchAllRemotes: (dir: string, prune?: boolean) => Promise<string>
  pullCurrentBranch: (dir: string, options?: { rebase?: boolean }) => Promise<GitActionResult>
  pushCurrentBranch: (dir: string, options?: { forceWithLease?: boolean; pushTags?: boolean }) => Promise<string>
  createGitBranch: (dir: string, name: string, options?: { startPoint?: string; checkout?: boolean }) => Promise<string>
  renameGitBranch: (dir: string, oldName: string, newName: string) => Promise<string>
  deleteGitBranch: (dir: string, name: string, force?: boolean) => Promise<string>
  deleteRemoteBranch: (dir: string, remote: string, branch: string) => Promise<string>
  mergeGitBranch: (dir: string, sourceRef: string, options?: { noFastForward?: boolean }) => Promise<GitMergeResult>
  rebaseGitBranch: (dir: string, targetRef: string) => Promise<GitActionResult>
  continueOrAbortGitOp: (dir: string, op: 'merge' | 'rebase' | 'cherry-pick' | 'revert', action: 'continue' | 'abort') => Promise<GitActionResult>
  listGitStashes: (dir: string) => Promise<StashEntry[]>
  saveGitStash: (dir: string, message?: string, includeUntracked?: boolean) => Promise<string>
  applyOrPopGitStash: (dir: string, stashRef: string, pop: boolean) => Promise<GitActionResult>
  dropGitStash: (dir: string, stashRef: string) => Promise<string>
  getGitStashDiff: (dir: string, stashRef: string) => Promise<string>
  createGitTag: (dir: string, name: string, target?: string, message?: string) => Promise<string>
  deleteGitTag: (dir: string, name: string) => Promise<string>
  pushGitTag: (dir: string, tagName: string, remote?: string) => Promise<string>
  deleteRemoteGitTag: (dir: string, tagName: string, remote?: string) => Promise<string>
  listGitRemotes: (dir: string) => Promise<RemoteInfo[]>
  addGitRemote: (dir: string, name: string, url: string) => Promise<string>
  setGitRemoteUrl: (dir: string, name: string, url: string) => Promise<string>
  removeGitRemote: (dir: string, name: string) => Promise<string>
  cloneGitRepository: (url: string, targetParentDir: string, folderName?: string) => Promise<{ path: string; message: string }>
  listGitReflog: (dir: string, count?: number) => Promise<ReflogEntry[]>
  addPathToGitignore: (dir: string, pattern: string) => Promise<string>
  executeCommitPlan: (dir: string, groups: Array<{ message: string; files: string[] }>) => Promise<AiExecuteCommitPlanResult>
  cherryPickGitCommit: (dir: string, hash: string) => Promise<GitActionResult>
  revertGitCommit: (dir: string, hash: string) => Promise<GitActionResult>
  resetGitToCommit: (dir: string, hash: string, mode: ResetMode) => Promise<string>
  checkoutGitCommit: (dir: string, hash: string) => Promise<string>
  listWorktrees: (dir: string) => Promise<WorktreeInfo[]>
  removeWorktree: (repoRoot: string, worktreePath: string, deleteBranch?: boolean, force?: boolean) => Promise<void>
  mergeWorktreeToCurrent: (repoRoot: string, worktreeBranch: string) => Promise<string>
  prepareAndMergeWorktree: (
    repoRoot: string,
    worktreePath: string,
    worktreeBranch: string,
    options?: { autoCommitWorktree?: boolean; autoCommitMain?: boolean; commitMessage?: string }
  ) => Promise<MergeWorktreeResult>
  getMergeConflictStatus: (repoRoot: string) => Promise<{ inProgress: boolean; conflicts: MergeConflictFile[] }>
  resolveMergeConflictFile: (
    repoRoot: string,
    filePath: string,
    strategy: 'ours' | 'theirs' | 'custom' | 'delete',
    customContent?: string,
    options?: { allowMarkers?: boolean }
  ) => Promise<{ remaining: MergeConflictFile[] }>
  unresolveConflictFile: (repoRoot: string, filePath: string, backupContent?: string) => Promise<{ remaining: MergeConflictFile[] }>
  finalizeWorktreeMerge: (repoRoot: string, action: 'complete' | 'abort', commitMessage?: string) => Promise<string>
  aiGenerateCommitMessage: (dir: string, req?: AiGenerateCommitRequest) => Promise<AiGenerateCommitResult>
  aiPlanAtomicCommits: (dir: string, req?: AiGenerateCommitRequest) => Promise<AiCommitPlanResult>
  aiResolveConflictFile: (dir: string, filePath: string, req?: AiResolveConflictRequest) => Promise<AiResolveConflictResult>
  aiResolveAllConflicts: (dir: string, req?: AiResolveAllConflictsRequest) => Promise<AiResolveAllConflictsResult>
  aiCancelGitJob: (jobId: string) => Promise<boolean>

  // Embedded Terminal (ConPTY)
  createPty: (opts: PtyCreateOptions) => Promise<PtySessionInfo>
  writePty: (ptyId: string, data: string) => void
  copyPtyText: (text: string) => Promise<void>
  resizePty: (ptyId: string, cols: number, rows: number) => void
  killPty: (ptyId: string) => Promise<void>
  openInteractiveSessionPty: (sessionId: string) => Promise<PtySessionInfo>

  // Apps Studio (DevApps, IIS, Health, Tunnels)
  getAppsConfig: () => Promise<AppsCatalogConfig>
  updateAppsConfig: (patch: Partial<Pick<AppsCatalogConfig, 'scanRanges' | 'scanRoots' | 'showStats'>>) => Promise<AppsCatalogConfig>
  scanAppsProjects: (roots?: string[]) => Promise<AppsScanResult>
  listDevApps: (includeStats?: boolean) => Promise<DevAppRuntime[]>
  addDevApp: (input: Omit<DevAppConfig, 'id'> & { id?: string }) => Promise<DevAppConfig>
  updateDevApp: (id: string, patch: Partial<Omit<DevAppConfig, 'id'>>) => Promise<DevAppConfig>
  removeDevApps: (ids: string[], stopRunning?: boolean) => Promise<{ message: string; config: AppsCatalogConfig }>
  restoreDevApps: (ids: string[]) => Promise<{ restoredCount: number; conflicts: Array<{ id: string; name: string }>; config: AppsCatalogConfig }>
  setDevAppsAutoRestart: (ids: string[], on: boolean) => Promise<AppsCatalogConfig>
  runAppsBatch: (action: AppsBatchAction, ids: string[]) => Promise<AppsBatchResult>
  runAppMaintenance: (id: string, task: 'npm-install' | 'dotnet-build', stopFirst?: boolean) => Promise<string>
  getDevAppLog: (id: string, tail?: number) => Promise<string>
  clearDevAppLog: (id: string) => Promise<void>
  saveAppsProfile: (name: string, ids: string[]) => Promise<AppsCatalogConfig>
  removeAppsProfile: (name: string) => Promise<AppsCatalogConfig>
  stopPortOwner: (port: number) => Promise<string>
  isIisInstalled: () => Promise<boolean>
  listIisSites: () => Promise<IisSiteInfo[]>
  addIisApps: (siteNames: string[]) => Promise<{ added: number; updated: number }>
  startAppTunnel: (port: number, name: string) => Promise<string>
  stopAppTunnel: (port: number) => Promise<string>
  getAppShareInfo: (appName: string, group: string, port: number, url?: string) => Promise<AppShareInfo>
  exportAppsCatalogDialog: () => Promise<string | null>
  importAppsCatalogDialog: () => Promise<{ addedApps: number; addedProfiles: number; duplicates: number; missingDirs: number; config: AppsCatalogConfig } | null>

  // Push listeners (unsubscribe functions returned)
  onAiEvent: (cb: (payload: AiStreamPushEvent) => void) => () => void
  onAiSessionStatus: (cb: (payload: AiSessionStatusPush) => void) => () => void
  onPtyData: (cb: (payload: PtyDataPush) => void) => () => void
  onPtyExit: (cb: (payload: PtyExitPush) => void) => () => void
  onAppsAlert: (cb: (payload: AppsAlertPush) => void) => () => void
  onGitAiProgress: (cb: (payload: GitAiProgressEvent) => void) => () => void
  onUpdateProgress: (cb: (payload: { percent: number }) => void) => () => void
}
