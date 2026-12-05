// Shapes mirror the legacy Node server (task.json on disk) — see ARCHITECTURE.md.

export type TaskStatus = 'idle' | 'running' | 'done' | 'error' | (string & {});
export type RunMode = 'plan' | 'accept-edits' | (string & {});
export type Effort = 'low' | 'medium' | 'high' | 'xhigh' | 'max';

export interface ScreenAsset {
  fileName: string;
  mimeType?: string;
  kind?: string;
  sizeBytes?: number;
  width?: number;
  height?: number;
}

export interface PrototypeLinkMeta {
  triggerNodeId?: string;
  triggerNodeName?: string;
  triggerText?: string;
  triggerType?: string;
  navigation?: string;
  destinationNodeId?: string;
  destinationNodeName?: string;
}

export interface ScreenMeta {
  nodeId?: string;
  nodeName?: string;
  sectionId?: string;
  sectionName?: string;
  canvasPos?: { x: number; y: number };
  prototypeLinks?: PrototypeLinkMeta[];
  width?: number;
  height?: number;
  [key: string]: unknown;
}

export type ScreenProgressStatus = 'todo' | 'coded' | 'verified' | 'matched';
export type ApiContractMode = 'spec' | 'existing' | 'mock';
export type FrameRole = 'screen' | 'component' | 'shared-component' | 'state' | 'responsive' | 'reference';

export interface LiveChromeTab {
  id: string;
  title: string;
  url: string;
}

export type LiveChromeSource = 'main-chrome' | 'kounter-chrome' | 'none';

export interface LiveChromeStatus {
  running: boolean;
  source?: LiveChromeSource;
  mainChromeAvailable?: boolean;
  mainChromePort?: number;
  port: number;
  profileDir: string;
  tabs: LiveChromeTab[];
  devServerRunning?: boolean;
  devServerPort?: number;
  devServerUrl?: string;
}

export type LiveAuditCheckStatus = 'ok' | 'mismatch' | 'missing';
export type LiveAuditCheckCategory =
  | 'match'
  | 'typography'
  | 'spacing'
  | 'surface'
  | 'shadow'
  | 'style'
  | 'text'
  | 'missing';

export interface LiveAuditCheck {
  id: string;
  status: LiveAuditCheckStatus;
  category: LiveAuditCheckCategory;
  label: string;
  selector?: string;
  detail: string;
  screenIds?: string[];
  screenNames?: string[];
}

export interface LiveAuditDimensionStat {
  passed: number;
  failed: number;
}

export interface LiveAuditDimensions {
  typography?: LiveAuditDimensionStat;
  spacing?: LiveAuditDimensionStat;
  surface?: LiveAuditDimensionStat;
  shadow?: LiveAuditDimensionStat;
  text?: LiveAuditDimensionStat;
}

export interface LiveAuditReport {
  ok?: boolean;
  available: boolean;
  error?: string;
  isCluster?: boolean;
  screenCount?: number;
  screenIds?: string[];
  screenNames?: string[];
  dedupSavedCount?: number;
  okCount: number;
  issueCount: number;
  cssIssueCount?: number;
  specScorePct?: number | null;
  totalCssPropsPassed?: number;
  totalCssPropsChecked?: number;
  dimensions?: LiveAuditDimensions;
  totalFigmaElements?: number;
  totalLiveElements?: number;
  capturedUrl?: string;
  checks: LiveAuditCheck[];
}

export interface BatchCaptureResultItem {
  screenId: string;
  ok: boolean;
  capturedUrl?: string;
  width?: number;
  height?: number;
  cropped?: boolean;
  error?: string;
}

export interface BehaviorNotes {
  modalTriggers?: string;
  validationRules?: string;
  permissionRules?: string;
}

export interface ExportedAssetRecord {
  sourceFileName: string;
  fileName: string;
  category: 'icon' | 'image' | string;
  relPath: string;
  absPath?: string;
  sizeBytes?: number;
  prefixedIdCount?: number;
  sha256?: string;
  reusedFromRepo?: boolean;
}

export interface InspectedAssetItem {
  sha256: string;
  fileName: string;
  category: 'icon' | 'image' | string;
  isSvg: boolean;
  kind: string;
  width?: number | null;
  height?: number | null;
  sizeBytes: number;
  sampleScreenId: string;
  sampleFileName: string;
  screenIds: string[];
  screenNames: string[];
  screenGroups?: string[];
  occurrences: number;
  reusedRepoRelPath?: string | null;
  warnings: string[];
}

export interface InspectAssetsResponse {
  ok: boolean;
  totalRawCount: number;
  uniqueCount: number;
  dedupSavedCount: number;
  reusedRepoCount: number;
  warningCount: number;
  iconCount: number;
  imageCount: number;
  items: InspectedAssetItem[];
  detectedDirs?: {
    iconDir?: string;
    imageDir?: string;
    iconSubdirs?: string[];
    imageSubdirs?: string[];
  };
}

export interface ClusterVariantProposal {
  id: string;
  name: string;
  suggestedRole?: FrameRole;
  suggestedStateLabel: string;
  similarityPct: number;
  alreadyLinked: boolean;
}

export interface ClusterProposalItem {
  primaryId: string;
  primaryName: string;
  primaryRole?: FrameRole;
  primaryStateLabel: string;
  variants: ClusterVariantProposal[];
  allScreenIds: string[];
  totalScreens: number;
}

export interface ClusterAssignment {
  screenId: string;
  screenName?: string;
  frameRole?: FrameRole;
  parentScreenId?: string;
  stateOfScreenId: string;
  stateLabel: string;
  componentName?: string;
  displayCondition?: string;
}

export interface ExecutionWave {
  waveIndex: number;
  title: string;
  primaryIds: string[];
  screenIds: string[];
  screenCount: number;
}

export interface StateDiffResponse {
  ok: boolean;
  baseScreenId: string;
  baseScreenName: string;
  variantChanges: string[];
  styleChanges: string[];
  assetChanges: string[];
  addedTexts: string[];
  removedTexts: string[];
  addedNodes: string[];
  removedNodes: string[];
  newAssets: string[];
  sharedAssetCount: number;
  totalChangeCount: number;
}

export interface AutoClusterResponse {
  ok: boolean;
  totalScreens: number;
  clusterCount: number;
  suggestedVariantCount: number;
  messyNameScreenIds: string[];
  clusters: ClusterProposalItem[];
  assignments: ClusterAssignment[];
  waves: ExecutionWave[];
}

export interface RepoContextScanResponse {
  ok: boolean;
  path?: string;
  error?: string;
  framework?: string;
  styling?: string[];
  i18nLib?: string;
  i18nFiles?: string[];
  uiLibs?: string[];
  styleFiles?: string[];
  sharedComponents?: { name: string; relPath: string }[];
  featureDirs?: string[];
}

export interface TlnvSectionItem {
  id: string;
  title: string;
  level: number;
  line: number;
  preview: string;
}

export interface TlnvSectionsResponse {
  ok: boolean;
  digestPath: string;
  sections: TlnvSectionItem[];
}

export interface SharedTokensResponse {
  ok: boolean;
  path: string;
  scannedScreens: number;
  colorCount: number;
  fontCount: number;
  radiusCount: number;
  repeatedComponentsCount: number;
  topColors: { value: string; count: number }[];
  repeatedComponents: { name: string; screenCount: number }[];
}

export interface Screen {
  id: string;
  name: string;
  /** User-defined logical Screen name (e.g. "Quản lý gói", "Lịch sử gói"). */
  screenName?: string;
  routeHint?: string;
  notes?: string;
  included?: boolean;
  frameRole?: FrameRole;
  parentScreenId?: string;
  stateOfScreenId?: string;
  componentName?: string;
  displayCondition?: string;
  sharedInScreenIds?: string[];
  stateLabel?: string;
  progressStatus?: ScreenProgressStatus;
  captureSelector?: string;
  meta?: ScreenMeta;
  hasReferencePng?: boolean;
  hasLivePreview?: boolean;
  hasLiveDiff?: boolean;
  liveDiffPct?: number;
  liveSpecScorePct?: number;
  liveAuditOkCount?: number;
  liveAuditIssueCount?: number;
  livePreviewUrl?: string;
  livePreviewAt?: string;
  livePreviewWidth?: number;
  livePreviewHeight?: number;
  rawHtmlLength?: number;
  rawCssLength?: number;
  assets?: ScreenAsset[];
  exportedAssets?: ExportedAssetRecord[];
  updatedAt?: string;
}

export interface DocFile {
  name: string;
  absPath: string;
  sizeBytes?: number;
  linked?: boolean;
}

export type DocCategory = 'tlnv' | 'api';

export interface RunUsage {
  total_tokens?: number;
  input_tokens?: number;
  output_tokens?: number;
  [key: string]: unknown;
}

export interface Run {
  runId: string;
  agentProvider?: string;
  mode: RunMode;
  startedAt: string;
  finishedAt?: string;
  status: string;
  conversationId?: string | null;
  userMessage?: string;
  promptPreview?: string;
  responseText?: string;
  durationSeconds?: number;
  usage?: RunUsage;
  exitCode?: number | null;
  signal?: string | null;
  error?: string;
  stderr?: string;
  deniedActions?: unknown[];
}

export type TlgpGdocsInsertMode = 'upsert_module' | 'replace_section' | 'append_section' | 'append';
export type TlgpDocMode = 'full' | 'upgrade';
export type TlgpCaptureMode = 'auto' | 'live' | 'figma';

export interface TlgpConfig {
  tlgpMode?: TlgpDocMode;
  fastMode?: boolean;
  targetBranch?: string;
  diffBase?: string;
  diffScope?: string;
  captureMode?: TlgpCaptureMode;
  liveAppUrl?: string;
  liveLoginHint?: string;
  screenId?: string;
  imagePath: string;
  branches: string;
  sectionTitle: string;
  moduleTitle: string;
  prevDocRef: string;
  targetDocUrl: string;
  targetTabId?: string;
  gdocsInsertMode?: TlgpGdocsInsertMode;
  gdocsCreateBackup?: boolean;
  numberHeadings?: boolean;
  sectionPrefix: string;
  outputPath: string;
  extraNote: string;
}

export interface TlgpGitDeltaApiItem {
  serviceFile: string;
  methodName: string;
  httpMethod: string;
  url: string;
  comment: string;
  changeType: string;
}

export interface TlgpBranchScopeItem {
  path: string;
  label: string;
  fileCount: number;
}

export interface TlgpBranchScopesResponse {
  ok: boolean;
  currentBranch: string;
  targetBranch: string;
  baseRef: string;
  isCheckedOut: boolean;
  totalChangedFiles: number;
  scopes: TlgpBranchScopeItem[];
}

export interface TlgpGitDeltaResponse {
  ok: boolean;
  repo: string;
  currentBranch: string;
  baseRef: string;
  mergeBase: string;
  scope: string;
  reportPath?: string;
  summaryPath?: string;
  summaryMarkdown?: string;
  summary: {
    newComponentsCount: number;
    modifiedComponentsCount: number;
    unchangedComponentsCount: number;
    deletedComponentsCount: number;
    apiChangesCount: number;
    i18nAddedCount: number;
    i18nModifiedCount: number;
  };
  newComponents: { dir: string; name: string; files: string[] }[];
  modifiedComponents: { dir: string; name: string; files: Record<string, string> }[];
  unchangedComponents: string[];
  deletedComponents: { dir: string; name: string; files: string[] }[];
  apiDeltas: TlgpGitDeltaApiItem[];
}

export interface TlgpSkillConfig {
  branches?: string;
  sectionRoot?: string;
  outputName?: string;
  prevDocRef?: string;
  imagePaths?: string;
  includeFigmaScreens?: boolean;
  extraNote?: string;
}

export interface Task {
  id: string;
  title: string;
  repoPath: string;
  mode: RunMode;
  model: string;
  effort: Effort | string;
  autoApprove: boolean;
  conversationId: string | null;
  status: TaskStatus;
  screens: Screen[];
  tlnvFiles: DocFile[];
  apiFiles: DocFile[];
  tlnvNote: string;
  tlnvScope: string;
  apiNote: string;
  extraPrompt: string;
  targetFeatureDir?: string;
  apiMode?: ApiContractMode;
  selectedSharedComponents?: string[];
  selectedUcSections?: string[];
  behaviorNotes?: BehaviorNotes;
  activeWaveLabel?: string;
  tlgpConfig?: Partial<TlgpConfig>;
  tlgpSkillConfig?: TlgpSkillConfig;
  tlgpAnnotatorUrl?: string;
  /** Bumped by the backend whenever `bizflow/bizflow.json` changes (parse / AI map / save). */
  bizflowUpdatedAt?: string;
  runs: Run[];
  createdAt: string;
  updatedAt: string;
}

export type TaskPatch = Partial<
  Pick<
    Task,
    | 'title'
    | 'repoPath'
    | 'mode'
    | 'model'
    | 'effort'
    | 'autoApprove'
    | 'tlnvNote'
    | 'tlnvScope'
    | 'apiNote'
    | 'extraPrompt'
    | 'targetFeatureDir'
    | 'apiMode'
    | 'selectedSharedComponents'
    | 'selectedUcSections'
    | 'behaviorNotes'
    | 'activeWaveLabel'
    | 'tlgpConfig'
    | 'tlgpSkillConfig'
    | 'conversationId'
  >
>;

export type ScreenPatch = Partial<
  Pick<
    Screen,
    | 'name'
    | 'screenName'
    | 'routeHint'
    | 'notes'
    | 'included'
    | 'frameRole'
    | 'parentScreenId'
    | 'stateOfScreenId'
    | 'componentName'
    | 'displayCondition'
    | 'sharedInScreenIds'
    | 'stateLabel'
    | 'progressStatus'
    | 'captureSelector'
    | 'liveDiffPct'
    | 'hasLiveDiff'
  >
>;

/* ---------- API responses ---------- */
export interface StudioFocus {
  taskId?: string | null;
  tab?: TabId;
}
export interface TasksResponse {
  ok: boolean;
  tasks: Task[];
  focus?: StudioFocus | null;
  defaultRepoPath?: string;
}
export interface TaskResponse {
  ok: boolean;
  task: Task;
}
export interface BundleResponse {
  ok: boolean;
  taskId: string;
  screenId: string;
  task: Task;
}

export interface VdiFile {
  name: string;
  absPath: string;
  sizeBytes: number;
  updatedAt: string;
}
export interface VdiContentResponse {
  ok: boolean;
  fileName: string;
  absPath: string;
  sizeBytes: number;
  content: string;
}
export interface VdiOutput {
  fileName: string;
  absPath?: string;
  sizeBytes: number;
  content: string;
}
export interface VdiPreflightInfo {
  ok: boolean;
  currentBranch: string;
  headShort: string;
  dirtyCount: number;
  untrackedCount: number;
  clean: boolean;
}

export interface VdiHistoryEntry {
  id: string;
  timestamp: string;
  branch?: string;
  scopeLabel?: string;
  totalFiles?: number;
  outputs?: { fileName: string; sizeBytes: number }[];
  options?: {
    scope?: VdiScope;
    baseRef?: string;
    customRange?: string;
    selectedCommits?: string[];
    includeWorkingTree?: boolean;
    includePng?: boolean;
    excludeDocs?: boolean;
    extraExcludes?: string;
  };
}

export interface GitGraphRef {
  name: string;
  kind: 'head' | 'local' | 'remote' | 'tag';
}

export interface GitGraphFile {
  status: string;
  path: string;
}

export interface GitGraphCommit {
  sha: string;
  shortSha: string;
  subject: string;
  author: string;
  relTime: string;
  isoDate: string;
  parents: string[];
  refs: GitGraphRef[];
  isHead: boolean;
  isBase: boolean;
  isMerge: boolean;
  inBranch: boolean;
  isOutgoing: boolean;
  isLastPacked: boolean;
  fileCount: number;
  files: GitGraphFile[];
}

export interface GitGraphWorkingTree {
  clean: boolean;
  dirtyCount: number;
  untrackedCount: number;
  files: GitGraphFile[];
}

export interface GitGraphResponse {
  ok: boolean;
  error?: string;
  currentBranch: string;
  headSha: string;
  headShort: string;
  upstreamBranch: string;
  baseRef: string;
  baseSha: string;
  baseShort: string;
  outgoingCount: number;
  branchCommitCount: number;
  hasMore: boolean;
  workingTree: GitGraphWorkingTree;
  commits: GitGraphCommit[];
  fingerprint: string;
  preflight?: VdiPreflightInfo;
}

export interface TlgpHistoryEntry {
  id: string;
  timestamp: string;
  kind: 'gdocs' | 'docx' | string;
  title: string;
  moduleTitle?: string;
  outputPath?: string;
  webUrl?: string;
  backupWebUrl?: string;
  actionTaken?: string;
  uploadedImages?: number;
  tableCount?: number;
  screenCount?: number;
}

export interface VdiPackResult {
  ok: boolean;
  scope?: { label?: string; [key: string]: unknown };
  counts?: {
    tier1A?: number;
    tier1B?: number;
    tier2?: number;
    tier3?: number;
    deletes?: number;
    total?: number;
  };
  files?: {
    tier1A?: string[];
    tier1B?: string[];
    tier2?: string[];
    tier3?: string[];
    deletes?: string[];
  };
  outputs?: VdiOutput[];
  selfTestPassed?: boolean;
  vdiFiles?: VdiFile[];
  preflight?: VdiPreflightInfo;
  history?: VdiHistoryEntry[];
}
export type VdiScope = 'commits' | 'branch' | 'latest' | 'custom';

export interface TlgpStatus {
  annotatorInstalled?: boolean;
  skillInstalled?: boolean;
  skillPath?: string;
  readmePath?: string;
  gdocsInstalled?: boolean;
  gdocsSkillPath?: string;
  gdocsBin?: string;
  gdocsCliReady?: boolean;
  gdocsAuthenticated?: boolean;
  gdocsAccount?: string;
  gdocsTokenFile?: string;
  gdocsAuthSource?: string;
  gdocsAuthError?: string;
  pythonDocxAvailable?: boolean;
  pythonBin?: string;
  pillowAvailable?: boolean;
}
export interface GitBranchesInfo {
  currentBranch: string;
  branches: string[];
}
export interface ToolFile {
  name: string;
  absPath: string;
  kind?: string;
  sizeBytes?: number;
  updatedAt?: string;
}
export interface TlgpAutoAnnotatedGroup {
  group: string;
  relPaths: string[];
}
export interface TlgpInfoResponse {
  ok: boolean;
  status: TlgpStatus | null;
  git: GitBranchesInfo;
  files: ToolFile[];
  autoAnnotated?: TlgpAutoAnnotatedGroup[];
  history?: TlgpHistoryEntry[];
}
export interface AnnotatorResponse {
  ok: boolean;
  url: string;
  alreadyRunning?: boolean;
  task?: Task;
}

export type TlgpPillCorner = 'top_left' | 'top_right' | 'bottom_left' | 'bottom_right';

export type TlgpBadgePosition =
  | 'top_left'
  | 'top_center'
  | 'top_right'
  | 'middle_left'
  | 'middle_right'
  | 'bottom_left'
  | 'bottom_center'
  | 'bottom_right';

export type TlgpBadgePlacement = 'edge' | 'outside' | 'inside';
export type TlgpBadgeSize = 'xs' | 'sm' | 'md';

export interface TlgpRenderStyle {
  strokeWidth: number;
  badgeSize: TlgpBadgeSize;
  defaultPosition: TlgpBadgePosition;
  badgePlacement: TlgpBadgePlacement;
}

export interface TlgpBounds {
  x: number;
  y: number;
  w: number;
  h: number;
}

export interface TlgpBoxComponent {
  id: string;
  number: string;
  label: string;
  parentId: string | null;
  childrenIds: string[];
  bounds: TlgpBounds;
  style: {
    pillCorner: TlgpPillCorner;
    badgePosition?: TlgpBadgePosition;
    badgePlacement?: TlgpBadgePlacement;
  };
}

export interface TlgpWorkspace {
  version: number;
  workspaceId: string;
  revision: number;
  readOnly: boolean;
  screen: {
    name: string;
    description: string;
  };
  image: {
    filename: string;
    width: number;
    height: number;
  };
  renderStyle?: TlgpRenderStyle;
  cutLines: number[];
  rootComponents: string[];
  components: Record<string, TlgpBoxComponent>;
}

export interface TlgpInteraction {
  action: string;
  reaction: string;
}

export interface TlgpSpecNode {
  id: string;
  label: string;
  controlType: string;
  description: string;
  screenLocation?: string;
  rawImage?: string;
  annotatedImages?: string[];
  childrenIds: string[];
  required?: boolean | null;
  editable?: boolean | null;
  maxLength?: number | null;
  interactions: TlgpInteraction[];
  apis?: unknown[];
}

export interface TlgpScreenSpec {
  $schema?: string;
  sectionPrefix: string;
  sectionTitle?: string;
  moduleTitle?: string;
  screenLocation?: string;
  rootId: string;
  nodes: TlgpSpecNode[];
}

export interface TlgpMediaItem {
  id: string;
  kind: 'figma' | 'custom' | 'auto' | string;
  name: string;
  isScreen?: boolean;
  routeHint?: string;
  slug: string;
  imageRelPath: string;
  width: number;
  height: number;
  boxCount: number;
  rootBoxCount: number;
  annotatedRelPaths: string[];
}

export interface TlgpWorkspaceResponse {
  ok: boolean;
  hasImage: boolean;
  message?: string;
  itemId?: string;
  screenId?: string;
  screenName?: string;
  routeHint?: string;
  slug?: string;
  exportDir?: string;
  imageAbsPath?: string;
  imageRelPath?: string;
  imageWidth?: number;
  imageHeight?: number;
  items?: TlgpMediaItem[];
  workspace: TlgpWorkspace | null;
  spec: TlgpScreenSpec | null;
  annotatedRelPaths: string[];
}

export interface TlgpScaffoldResponse {
  ok: boolean;
  workspace: TlgpWorkspace;
  spec: TlgpScreenSpec;
  exportDir: string;
  specPath: string;
  annotatedRelPaths: string[];
  items?: TlgpMediaItem[];
}

export interface TlgpCompileDocxResponse {
  ok: boolean;
  outputPath?: string | null;
  screenCount?: number;
  spec: TlgpScreenSpec;
  files?: ToolFile[];
  items?: TlgpMediaItem[];
  history?: TlgpHistoryEntry[];
  result?: {
    screens?: number;
    tables?: number;
    warnings?: string[];
  };
}

export interface TlgpGdocsTab {
  tabId: string;
  title: string;
}

export interface TlgpGdocsTocItem {
  text: string;
  level: number;
}

export interface TlgpGdocsInspectResponse {
  ok: boolean;
  docId: string;
  tabId: string;
  title: string;
  webUrl: string;
  isOfficeFile?: boolean;
  officeWarning?: string;
  detectedAnchor?: string;
  detectedStopHeading?: string;
  existingModules?: string[];
  openCommentsCount?: number;
  activeLockHolder?: string;
  tabs: TlgpGdocsTab[];
  toc: TlgpGdocsTocItem[];
}

export interface TlgpPushGdocsResponse {
  ok: boolean;
  docId: string;
  tabId: string;
  docTitle?: string;
  webUrl: string;
  mode?: string;
  actionTaken?: string;
  resolvedModuleTitle?: string;
  stopHeading?: string;
  matchedModule?: string;
  sectionCount?: number;
  tableCount?: number;
  fittedTableNumbers?: number[];
  uploadedImages?: number;
  prePushRevisionId?: string;
  backupDocId?: string;
  backupWebUrl?: string;
  lockWaitedCycles?: number;
  toc?: TlgpGdocsTocItem[];
  screenCount?: number;
  spec: TlgpScreenSpec;
  items?: TlgpMediaItem[];
  history?: TlgpHistoryEntry[];
  scriptPath?: string;
}

export interface AppInfo {
  tasksDir?: string;
  settingsPath?: string;
  defaultRepoPath?: string;
  figmaPluginManifestPath?: string;
  bridgePort?: number;
  bridgeOnline?: boolean;
  bridgeError?: string;
  version?: string;
}

export type AgentProvider = 'auto' | 'agy' | 'claude' | 'codex' | 'gemini' | 'custom';

export interface DetectedAgent {
  provider: string;
  label: string;
  bin: string;
}

export interface ActiveAgent {
  provider: string;
  bin: string;
}

export interface AppSettings {
  defaultRepoPath: string;
  pythonBin: string;
  agyBin: string;
  agentProvider?: AgentProvider;
  customAgentArgs?: string;
}

export interface EnvCheckItem {
  id: string;
  label: string;
  status: 'ok' | 'warn' | 'missing';
  detail: string;
  hint: string;
}

export interface EnvCheckResponse {
  ok: boolean;
  readyCount: number;
  totalCount: number;
  missingCount: number;
  checks: EnvCheckItem[];
}

/* ---------- Events ---------- */
export interface AgyPayload {
  event?: string;
  text?: string;
  step_update?: {
    text_delta?: string;
    step_type?: string;
    tool_name?: string;
    [key: string]: unknown;
  };
  [key: string]: unknown;
}

export type StudioEvent =
  | { event: 'figma-received'; data: { task: Task; screen?: Screen } }
  | { event: 'task-updated'; data: Task }
  | { event: 'task-deleted'; data: { taskId: string } }
  | { event: 'studio-focus'; data: { taskId?: string | null; tab?: TabId; task?: Task } }
  | { event: 'agy-event'; data: { taskId: string; runId: string; payload: AgyPayload } }
  | { event: 'agy-done'; data: { taskId: string; runId: string; code?: number | null; signal?: string | null; status?: string; error?: string } }
  | { event: 'bridge-status'; data: { online: boolean; port: number; error?: string } }
  | { event: 'settings-updated'; data: { settings: AppSettings; defaultRepoPath: string } }
  | { event: 'git-updated'; data: { repoPath: string; fingerprint: string; ts: string } }
  | {
      event: 'gdocs-auth';
      data: { phase: string; authUrl?: string; message?: string; status?: TlgpStatus };
    };

export type TabId = 'inputs' | 'live' | 'vdi' | 'tlgp' | 'bizflow';
