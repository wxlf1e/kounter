// Shapes mirror the legacy Node server (task.json on disk) — see ARCHITECTURE.md.

export type TaskStatus = 'idle' | 'running' | 'done' | 'error' | (string & {});
export type RunMode = 'plan' | 'accept-edits' | 'auto' | 'default' | (string & {});
export type Effort = 'low' | 'medium' | 'high' | 'xhigh' | 'max';
export type AgyTransport = 'acp' | 'headless';

export interface AcpToolCall {
  id: string;
  title: string;
  kind?: string;
  status?: 'pending' | 'in_progress' | 'completed' | 'failed' | string;
  inputPreview?: string;
  outputPreview?: string;
  locations?: string[];
}

export interface AcpPlanEntry {
  content: string;
  priority?: string;
  status?: 'pending' | 'in_progress' | 'completed' | string;
}

export interface AcpPermissionOption {
  optionId: string;
  name: string;
  kind?: 'allow_once' | 'allow_always' | 'reject_once' | 'reject_always' | string;
}

export interface AcpPermissionRequest {
  taskId: string;
  runId: string;
  requestId: string;
  toolTitle: string;
  toolKind?: string;
  inputPreview?: string;
  locations?: string[];
  options: AcpPermissionOption[];
}

export interface AcpSlashCommand {
  name: string;
  description?: string;
}

export interface AcpContextUsage {
  used: number;
  size: number;
}

export interface AcpConfigOption {
  id: string;
  name: string;
  category?: string;
  type?: string;
  currentValue?: string;
  options?: { value: string; name: string; description?: string }[];
}

export interface AgyModelOption {
  id: string;
  name: string;
  baseModel: string;
  effort?: string | null;
}

export interface AgyBaseModel {
  id: string;
  name: string;
  efforts: string[];
}

export interface AgyQuotaItem {
  group: string;
  window: '5h' | 'weekly' | 'other' | string;
  windowLabel: string;
  remainingPct: number;
  resetAt: string;
}

export interface AgyCapabilitiesResponse {
  ok: boolean;
  installed: boolean;
  acpSupported: boolean;
  version: string;
  bin: string;
  transport: AgyTransport;
  sandbox: boolean;
  models: AgyModelOption[];
  baseModels: AgyBaseModel[];
  quota: AgyQuotaItem[];
  modes: { id: string; name: string; description?: string }[];
  fetchedAt?: string;
}

export interface PromptImageAttachment {
  name?: string;
  mimeType: string;
  base64: string;
  previewUrl?: string;
}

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
  hasHeadlessProfile?: boolean;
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

export interface LiveNormRect {
  x: number;
  y: number;
  w: number;
  h: number;
}

export interface LiveAuditPropProof {
  prop: string;
  figma: string;
  live: string;
  ok: boolean;
  swatchFigma?: string;
  swatchLive?: string;
  cssFix?: string;
}

export interface LiveAuditCheck {
  id: string;
  status: LiveAuditCheckStatus;
  category: LiveAuditCheckCategory;
  label: string;
  selector?: string;
  sharedComponent?: string;
  detail: string;
  figmaRect?: LiveNormRect | null;
  liveRect?: LiveNormRect | null;
  extraFigmaRects?: LiveNormRect[];
  extraLiveRects?: LiveNormRect[];
  figmaText?: string;
  liveText?: string;
  matchKind?: 'exact' | 'spatial' | 'fuzzy' | 'missing' | string;
  props?: LiveAuditPropProof[];
  cssFixBlock?: string;
  occurrences?: number;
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
  realDataMode?: boolean;
  spatialMatchedCount?: number;
  checks: LiveAuditCheck[];
}

export interface BatchCaptureResultItem {
  screenId: string;
  screenName?: string;
  stateLabel?: string;
  frameRole?: FrameRole | string;
  ok: boolean;
  status?: 'ok' | 'needs_manual' | 'skipped_no_route' | 'error' | string;
  planLabel?: string;
  apiMode?: string;
  triggeredText?: string;
  specScorePct?: number | null;
  issueCount?: number;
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
  suggestedHtmlCss?: boolean;
  htmlCssKind?: string | null;
  htmlCssReason?: string | null;
  colorDuplicateCount?: number;
  warnings: string[];
}

export interface ExistingRepoAssetFile {
  relPath: string;
  dir: string;
  fileName: string;
  sha256: string;
}

export interface InspectAssetsResponse {
  ok: boolean;
  totalRawCount: number;
  uniqueCount: number;
  dedupSavedCount: number;
  reusedRepoCount: number;
  warningCount: number;
  htmlCssCount?: number;
  colorDuplicateGroupsCount?: number;
  iconCount: number;
  imageCount: number;
  items: InspectedAssetItem[];
  existingRepoFiles?: ExistingRepoAssetFile[];
  detectedDirs?: {
    iconDir?: string;
    imageDir?: string;
    iconSubdirs?: string[];
    imageSubdirs?: string[];
  };
}

export interface RepoSvgItem {
  relPath: string;
  dir: string;
  fileName: string;
  sha256: string;
  sizeBytes: number;
  width?: number | null;
  height?: number | null;
  viewBox?: string | null;
  svgContent?: string | null;
  duplicatePaths: string[];
}

export interface RepoSvgsResponse {
  ok: boolean;
  totalCount: number;
  duplicateGroupsCount: number;
  duplicateFilesCount: number;
  dirs: string[];
  items: RepoSvgItem[];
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

export interface RunCheckpoint {
  preTree: string;
  postTree?: string;
  branch?: string;
  headSha?: string;
  createdAt?: string;
  filesChanged?: number;
  additions?: number;
  deletions?: number;
  changedFiles?: string[];
}

export interface CheckpointPreviewFile {
  path: string;
  action: 'restore' | 'delete' | 'recreate' | (string & {});
  additions: number;
  deletions: number;
}

export interface CheckpointPreviewResponse {
  ok: boolean;
  currentBranch: string;
  checkpointBranch: string;
  branchMismatch: boolean;
  totalChanges: number;
  restoreCount: number;
  deleteCount: number;
  recreateCount: number;
  files: CheckpointPreviewFile[];
}

export interface Run {
  runId: string;
  agentProvider?: string;
  transport?: 'acp' | 'headless' | string;
  mode: RunMode;
  startedAt: string;
  finishedAt?: string;
  status: string;
  conversationId?: string | null;
  userMessage?: string;
  promptPreview?: string;
  responseText?: string;
  thinkingText?: string;
  toolCalls?: AcpToolCall[];
  planEntries?: AcpPlanEntry[];
  durationSeconds?: number;
  usage?: RunUsage;
  exitCode?: number | null;
  signal?: string | null;
  error?: string;
  stderr?: string;
  deniedActions?: unknown[];
  /** Non-destructive Git tree snapshot captured right before/after this prompt turn. */
  checkpoint?: RunCheckpoint | null;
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
  /** Optional Git branch bound to this Feature for Branch-Aware Workspace sync. */
  gitBranch?: string;
  mode: RunMode;
  model: string;
  effort: Effort | string;
  autoApprove: boolean;
  conversationId: string | null;
  /** Index into `runs` where the active chat session begins (set when starting "+ Chat mới"). */
  chatSessionStartIdx?: number;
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
  /** Shared business/behavior notes keyed by normalized lowercase screenName (inherited by all frames of that screen). */
  screenGroupNotes?: Record<string, string>;
  activeWaveLabel?: string;
  tlgpConfig?: Partial<TlgpConfig>;
  tlgpSkillConfig?: TlgpSkillConfig;
  tlgpAnnotatorUrl?: string;
  /** Lightweight Fix Bug counter badge synced from bugfix/bugs.json. */
  bugfixSummary?: BugfixSummary;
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
    | 'gitBranch'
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
    | 'screenGroupNotes'
    | 'activeWaveLabel'
    | 'tlgpConfig'
    | 'tlgpSkillConfig'
    | 'conversationId'
    | 'chatSessionStartIdx'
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
  sizeBytes?: number;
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
  isPacked?: boolean;
  fileCount: number;
  files: GitGraphFile[];
}

export interface GitGraphWorkingTree {
  clean: boolean;
  dirtyCount: number;
  untrackedCount: number;
  files: GitGraphFile[];
}

export type VdiAutoFollowMode = 'manual' | 'branch' | 'outgoing' | 'head' | 'since-last-pack';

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
  lastPackedSha?: string;
  lastPackedAt?: string;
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

export interface VdiDryRunResult {
  ok: boolean;
  targetRef: string;
  targetSha: string;
  pass1Ok: boolean;
  pass2Idempotent: boolean;
  scriptsTested: string[];
  changedFiles: string[];
  changedCount: number;
  durationMs: number;
  error?: string | null;
  logs?: string[];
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
  verifyGridRelPath?: string | null;
  history?: TlgpHistoryEntry[];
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
  /** Number the original document's own auto-numbering gave the module (e.g. "1.3.5"). */
  nativeModuleNumber?: string;
  /** True when Kounter automatically refreshed the Google Docs TOC via Chrome CDP. */
  tocRefreshed?: boolean;
  /** Doc has a table of contents that still needs a manual ↻ click (when Chrome CDP wasn't connected). */
  tocNeedsRefresh?: boolean;
  tocNotice?: string;
  tocAutoRefreshReason?: string;
  tocSearchText?: string;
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
  agyTransport?: AgyTransport;
  agySandbox?: boolean;
  agyAgent?: string;
  defaultAutoApprove?: boolean;
  defaultModel?: string;
  defaultEffort?: string;
}

export interface AgyConversationItem {
  id: string;
  size: string;
  modified: string;
  status: string;
  title: string;
}

export interface AgyConversationsResponse {
  ok: boolean;
  totalCount: number;
  totalSize: string;
  conversations: AgyConversationItem[];
}

export interface AgyMcpServer {
  name: string;
  type: string;
  status: string;
  enabled: boolean;
  target: string;
}

export interface AgyPluginInfo {
  name: string;
  enabled: boolean;
  version?: string;
  source?: string;
  path?: string;
  skills?: string[];
  mcpServers?: string[];
  agents?: string[];
  rules?: string[];
  hooks?: string[];
}

export interface AgyExtensionsResponse {
  ok: boolean;
  mcpServers: AgyMcpServer[];
  plugins: AgyPluginInfo[];
  agents: string[];
  selectedAgent: string;
}

export interface AgyRemoteControlStatus {
  ok: boolean;
  running: boolean;
  instanceName: string;
  url: string;
  raw: string;
  actionOutput?: string;
}

export interface RepoChangedFile {
  relPath: string;
  status: 'modified' | 'added' | 'deleted' | 'renamed' | 'untracked' | (string & {});
  additions: number;
  deletions: number;
}

export interface RepoDiffResponse {
  ok: boolean;
  files: RepoChangedFile[];
  selectedFile: string | null;
  diff: string;
}

export interface RepoTreeEntry {
  name: string;
  relPath: string;
  isDir: boolean;
  sizeBytes: number;
  gitStatus?: 'modified' | 'added' | 'deleted' | 'untracked' | string | null;
}

export interface RepoFileResponse {
  ok: boolean;
  relPath: string;
  binary: boolean;
  sizeBytes: number;
  mtimeMs?: number;
  content: string;
  headContent?: string | null;
  gitStatus?: string | null;
  isGitRepo?: boolean;
  lineCount: number;
  language: string;
}

export interface GitWorkspaceFile {
  path: string;
  status: 'M' | 'A' | 'D' | 'R' | 'U' | '?' | (string & {});
  staged: boolean;
  unstaged: boolean;
  untracked: boolean;
  additions: number;
  deletions: number;
  whitespaceOnly: boolean;
}

export interface GitBranchRef {
  name: string;
  isRemote: boolean;
  isCurrent: boolean;
  headShort: string;
  relTime: string;
}

export interface GitAutoStash {
  ref: string;
  message: string;
}

export interface GitWorkspaceStatus {
  ok: boolean;
  isGitRepo: boolean;
  repoPath: string;
  currentBranch: string;
  detached: boolean;
  headShort: string;
  upstream: string;
  ahead: number;
  behind: number;
  clean: boolean;
  dirtyCount: number;
  whitespaceOnlyCount: number;
  files: GitWorkspaceFile[];
  branches: GitBranchRef[];
  autoStashForBranch: GitAutoStash | null;
}

export interface GitSwitchResult {
  ok: boolean;
  switched: boolean;
  needsDirtyAction?: boolean;
  dirtyCount?: number;
  fromBranch?: string;
  toBranch?: string;
  targetBranch?: string;
  headSha?: string;
  stashedFrom?: boolean;
  hasAutoStash?: boolean;
  autoStashRef?: string | null;
  autoStashMessage?: string | null;
  message?: string;
}

export interface EnvCheckItem {
  id: string;
  label: string;
  status: 'ok' | 'warn' | 'missing';
  detail: string;
  hint: string;
  fixCommand?: string | null;
}

export interface StackProfileInfo {
  id: string;
  label: string;
  typecheckLabel: string;
  featureRoots?: string[];
}

export interface EnvCheckResponse {
  ok: boolean;
  readyCount: number;
  totalCount: number;
  missingCount: number;
  stackProfile?: StackProfileInfo;
  checks: EnvCheckItem[];
}

/* ---------- Events ---------- */
export interface AgyPayload {
  event?: string;
  text?: string;
  text_delta?: string;
  tool?: AcpToolCall;
  entries?: AcpPlanEntry[];
  used?: number;
  size?: number;
  commands?: AcpSlashCommand[];
  sessionId?: string;
  transport?: string;
  tier?: { name?: string; id?: string } | null;
  configOptions?: AcpConfigOption[];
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
  | { event: 'agy-permission'; data: AcpPermissionRequest }
  | { event: 'agy-permission-resolved'; data: { taskId: string; requestId: string } }
  | { event: 'bridge-status'; data: { online: boolean; port: number; error?: string } }
  | { event: 'settings-updated'; data: { settings: AppSettings; defaultRepoPath: string } }
  | { event: 'git-updated'; data: { repoPath: string; fingerprint: string; ts: string } }
  | {
      event: 'branch-switched';
      data: { repoPath: string; fromBranch: string; toBranch: string; headSha: string; hasAutoStash?: boolean; ts: string };
    }
  | { event: 'terminal-data'; data: { termId: string; dataB64: string } }
  | { event: 'terminal-exit'; data: { termId: string } }
  | {
      event: 'gdocs-auth';
      data: { phase: string; authUrl?: string; message?: string; status?: TlgpStatus };
    };

export interface BugfixSummary {
  total: number;
  open: number;
  readyToTest: number;
  done: number;
  failed: number;
  committed: number;
  activeCount: number;
  beIssueCount?: number;
}

export type BugStatus =
  | 'open'
  | 'tracing'
  | 'fixing'
  | 'ready_to_test'
  | 'done'
  | 'failed'
  | 'be_issue'
  | 'committed';
export type BugTraceVerdict = 'fe' | 'be' | 'both' | 'need_network' | 'mixed';
export type BugCategory = 'ui-style' | 'logic-state' | 'api-data' | 'navigation-guard' | 'i18n-text' | (string & {});
export type BugBatchStrategy = 'fast' | 'smart-waves' | 'sequential' | 'plan-only';

export interface GraphSymbol {
  name: string;
  kind: string;
  line: number;
  file: string;
}

export interface GraphNode {
  id: string;
  kind: 'route' | 'component' | 'store' | 'service' | 'model' | 'i18n' | 'bug' | (string & {});
  label: string;
  relPath: string;
  files: string[];
  selector?: string;
  classNames: string[];
  symbols: GraphSymbol[];
  i18nKeys: string[];
  gitTouched: boolean;
  summary: string;
  aiNote?: string;
  vaultNoteRel: string;
  communityId?: number;
  communityLabel?: string;
  degree?: number;
  godScore?: number;
  isGodNode?: boolean;
}

export interface GraphEdge {
  id: string;
  from: string;
  to: string;
  kind: string;
  label: string;
  confidence?: 'EXTRACTED' | 'INFERRED' | 'AMBIGUOUS' | (string & {});
  line?: number;
  symbol?: string;
  isBridge?: boolean;
}

export interface GraphCommunity {
  id: number;
  label: string;
  nodeIds: string[];
  size: number;
  godNodeId?: string;
  colorIdx: number;
}

export interface GraphReport {
  communities: GraphCommunity[];
  godNodes: string[];
  bridges: string[];
  extractedEdgeCount: number;
  inferredEdgeCount: number;
  cacheHits: number;
  cacheMisses: number;
}

export interface FeatureGraphPayload {
  scopeDir: string;
  headSha: string;
  builtAt: string;
  buildMs: number;
  featureDirs: string[];
  nodeCount: number;
  edgeCount: number;
  i18nCount: number;
  fileCount: number;
  vaultDir: string;
  aiEnrichedAt?: string;
  allScopedFiles: string[];
  communities?: GraphCommunity[];
  report?: GraphReport;
  nodes: GraphNode[];
  edges: GraphEdge[];
}

export interface BugAttachment {
  fileName: string;
  relPath: string;
  mimeType: string;
  label: string;
  addedAt: string;
}

export interface BugAttempt {
  attemptNo: number;
  runId: string;
  startedAt: string;
  finishedAt?: string;
  outcome: string;
  rootCause: string;
  summary: string;
  selfTestHint: string;
  changedFiles: string[];
  failNote: string;
  failAttachments: BugAttachment[];
}

export interface BugCandidateFile {
  relPath: string;
  nodeId?: string;
  score: number;
  reasons: string[];
  matchedLines: number[];
  matchedSymbols: string[];
  pinned: boolean;
  excluded: boolean;
}

export interface BugTraceResult {
  verdict: BugTraceVerdict | string;
  verdictHeadline: string;
  uiLocation: string;
  codePath: string;
  codeFile?: string | null;
  codeLine?: number | null;
  apiEndpoint: string;
  apiFields: string;
  explanation: string[];
  handoffMessage: string;
  networkNeededHint?: string | null;
  tracedAt: string;
}

export interface BugFixBrief {
  whatChanged: string[];
  localTestSteps: string[];
  testerReply: string;
  updatedAt: string;
}

export interface BugTypeCheckResult {
  ok: boolean;
  tool: string;
  durationMs: number;
  totalErrors: number;
  relevantErrors: string[];
  checkedAt: string;
  autoHealed?: boolean;
}

export interface BugItem {
  id: string;
  title: string;
  ht: string;
  mm: string;
  category: BugCategory;
  status: BugStatus;
  extraContext: string;
  linkedScreenId?: string;
  attachments: BugAttachment[];
  candidates: BugCandidateFile[];
  matchedNodeIds: string[];
  blastRadiusNodeIds: string[];
  matchedI18nKeys: string[];
  attempts: BugAttempt[];
  changedFiles: string[];
  rootCause?: string;
  selfTestHint?: string;
  latestFailNote?: string;
  failAttachments: BugAttachment[];
  commitHash?: string;
  commitMessage?: string;
  networkSnippet?: string;
  trace?: BugTraceResult | null;
  fixBrief?: BugFixBrief | null;
  typeCheck?: BugTypeCheckResult | null;
  createdAt: string;
  updatedAt: string;
}

export interface BugInvariant {
  id: string;
  bugId: string;
  rule: string;
  files: string[];
  createdAt: string;
}

export interface BugfixWorkspace {
  scopeDir: string;
  strategy: BugBatchStrategy | string;
  nextSeq: number;
  bugs: BugItem[];
  invariants: BugInvariant[];
  lastRunId?: string;
  warmConversationId?: string | null;
  warmSessionTurns?: number;
}

export interface BugConflictGroup {
  bugIds: string[];
  sharedFiles: string[];
  sharedStores: string[];
  reason: string;
}

export interface BugWavePlan {
  waveIndex: number;
  bugIds: string[];
  reason: string;
}

export interface BatchConflictReport {
  conflicts: BugConflictGroup[];
  waves: BugWavePlan[];
}

export interface BugfixStateResponse {
  ok: boolean;
  workspace: BugfixWorkspace;
  graph: FeatureGraphPayload;
  conflicts: BatchConflictReport;
  dirtyFiles: string[];
}

export interface ParsedBugDraft {
  title: string;
  ht: string;
  mm: string;
  category: BugCategory;
  extraContext: string;
}

export interface CommitOverlapWarning {
  file: string;
  blockingBugs: string[];
}

export interface CommitPreviewResponse {
  ok: boolean;
  bugIds: string[];
  cleanFiles: string[];
  overlappingFiles: CommitOverlapWarning[];
  otherDirtyFiles: string[];
  allDirtyCount: number;
  suggestedMessage: string;
}

export interface CommitExecuteResponse {
  ok: boolean;
  commitHash: string;
  commitMessage: string;
  committedFiles: string[];
  workspace: BugfixWorkspace;
}

export interface CodeGraphSearchUsedBy {
  nodeId: string;
  label: string;
  relPath: string;
  kind: string;
  usageFile?: string;
  usageLine?: number;
}

export interface CodeGraphSearchHit {
  kind: 'i18n' | 'text' | 'symbol' | 'node';
  id: string;
  title: string;
  subtitle: string;
  file: string;
  line: number;
  snippet: string;
  primaryNodeId?: string | null;
  usedBy: CodeGraphSearchUsedBy[];
  sharedCount: number;
  score: number;
}

export interface CodeGraphSearchResponse {
  ok: boolean;
  query: string;
  total: number;
  hits: CodeGraphSearchHit[];
}

export interface ComponentInspectText {
  text: string;
  key: string;
  i18nLine: number;
  htmlLine: number;
  kind: 'i18n' | 'placeholder' | 'attr' | 'literal';
  sharedCount: number;
}

export interface ComponentInspectAction {
  event: string;
  handler: string;
  rawExpr: string;
  htmlLine: number;
  tsLine: number;
  label: string;
}

export interface ComponentInspectApi {
  method: string;
  url: string;
  serviceName: string;
  serviceFile: string;
  serviceLine: number;
  responseType: string;
  fields: string[];
}

export interface ComponentInspectResponse {
  ok: boolean;
  nodeId: string;
  label: string;
  selector: string;
  tsFile: string;
  htmlFile: string;
  scssFile: string;
  texts: ComponentInspectText[];
  actions: ComponentInspectAction[];
  apis: ComponentInspectApi[];
}

export interface BugDiffLine {
  kind: 'hunk' | 'add' | 'del' | 'ctx';
  text: string;
  oldLine: number | null;
  newLine: number | null;
}

export interface BugFileDiff {
  relPath: string;
  status: 'modified' | 'added' | 'deleted' | 'clean' | 'missing';
  additions: number;
  deletions: number;
  truncated: boolean;
  lines: BugDiffLine[];
}

export interface BugDiffResponse {
  ok: boolean;
  totalAdditions: number;
  totalDeletions: number;
  dirtyCount: number;
  files: BugFileDiff[];
}

export interface BugRevertSharedFile {
  file: string;
  otherBugIds: string[];
}

export interface BugRevertResponse {
  ok: boolean;
  needsConfirm: boolean;
  uniqueFiles: string[];
  sharedFiles: BugRevertSharedFile[];
  revertedFiles: string[];
  skippedSharedFiles: string[];
  workspace?: BugfixWorkspace;
  dirtyFiles?: string[];
}

export type TabId = 'inputs' | 'live' | 'bugfix' | 'code' | 'vdi' | 'tlgp' | 'bizflow';
