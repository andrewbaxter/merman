use {
    merman_langserver::{
        Announce,
        Call,
        CompileError,
        Compiled,
        Edit,
        FileState,
        Project,
        Source,
        Tool,
    },
    schemars::JsonSchema,
    serde::{
        Deserialize,
        Serialize,
    },
    std::collections::BTreeMap,
};

glove::reqresp!(pub api {
    Start(ReqStart) => RespStart,
    List(ReqList) => RespList,
    Open(ReqOpen) => RespOpen,
    AiSend(ReqAiSend) => RespAiSend,
    AiHistory(ReqAiHistory) => RespAiHistory,
    AiContextLimit(ReqAiContextLimit) => RespAiContextLimit,
    LocationSet(ReqLocationSet) => RespLocationSet,
    Edit(ReqEdit) => RespEdit,
    Undo(ReqUndo) => RespUndo,
    Redo(ReqRedo) => RespRedo,
    Sync(ReqSync) => RespSync,
    Flush(ReqFlush) => RespFlush,
    LangFileState(ReqLangFileState) => RespLangFileState,
    LangSourceRead(ReqLangSourceRead) => RespLangSourceRead,
    LangCalls(ReqLangCalls) => RespLangCalls,
    LangExportOpen(ReqLangExportOpen) => RespLangExportOpen,
    LangExportRead(ReqLangExportRead) => RespLangExportRead,
    PluginList(ReqPluginList) => RespPluginList,
    PluginSet(ReqPluginSet) => RespPluginSet,
    FileRead(ReqFileRead) => RespFileRead,
    FileWrite(ReqFileWrite) => RespFileWrite,
    FileCreate(ReqFileCreate) => RespFileCreate,
    FileDelete(ReqFileDelete) => RespFileDelete,
    FileRename(ReqFileRename) => RespFileRename,
    DocOpen(ReqDocOpen) => RespDocOpen,
    DocEdit(ReqDocEdit) => RespDocEdit,
    DocStep(ReqDocStep) => RespDocStep,
    DocWrite(ReqDocWrite) => RespDocWrite,
    DocSync(ReqDocSync) => RespDocSync,
    LangFlush(ReqLangFlush) => RespLangFlush,
    LangTools(ReqLangTools) => RespLangTools,
    LangTool(ReqLangTool) => RespLangTool,
    LockAcquire(ReqLockAcquire) => RespLockAcquire,
    LockRelease(ReqLockRelease) => RespLockRelease,
});

glove::reqresp!(pub forge {
    ForgeStart(ReqForgeStart) => RespForgeStart,
    ProjectList(ReqProjectList) => RespProjectList,
    ProjectDetail(ReqProjectDetail) => RespProjectDetail,
    TreeList(ReqTreeList) => RespTreeList,
    BlobRead(ReqBlobRead) => RespBlobRead,
    ProjectCreate(ReqProjectCreate) => RespProjectCreate,
    ProjectVisibility(ReqProjectVisibility) => RespProjectVisibility,
    ProjectHidden(ReqProjectHidden) => RespProjectHidden,
    ProjectAll(ReqProjectAll) => RespProjectAll,
    ProjectPush(ReqProjectPush) => RespProjectPush,
    ProjectTagAdd(ReqProjectTagAdd) => RespProjectTagAdd,
    ProjectTagRemove(ReqProjectTagRemove) => RespProjectTagRemove,
    TagList(ReqTagList) => RespTagList,
    PluginList(ReqPluginList) => RespPluginList,
    PluginSet(ReqPluginSet) => RespPluginSet,
    ProjectPluginList(ReqProjectPluginList) => RespProjectPluginList,
    ProjectPluginSet(ReqProjectPluginSet) => RespProjectPluginSet,
    GithubInfo(ReqGithubInfo) => RespGithubInfo,
    GithubTokenSet(ReqGithubTokenSet) => RespGithubTokenSet,
    GithubImport(ReqGithubImport) => RespGithubImport,
    ThreadList(ReqThreadList) => RespThreadList,
    ThreadInfo(ReqThreadInfo) => RespThreadInfo,
    ThreadCreate(ReqThreadCreate) => RespThreadCreate,
    ThreadAddProject(ReqThreadAddProject) => RespThreadAddProject,
    ThreadRename(ReqThreadRename) => RespThreadRename,
    ThreadHalt(ReqThreadHalt) => RespThreadHalt,
    ThreadUnhalt(ReqThreadUnhalt) => RespThreadUnhalt,
    ThreadDiff(ReqThreadDiff) => RespThreadDiff,
    ThreadCheckpoint(ReqThreadCheckpoint) => RespThreadCheckpoint,
    ThreadMerge(ReqThreadMerge) => RespThreadMerge,
});

pub const API_PATH: &str = "/api";
pub const EXPORT_PATH: &str = "/export/";
pub const FORGE_API_PATH: &str = "/api/forge";
pub const FORGE_WS_PATH: &str = "/api/forge/ws";
pub const THREAD_PATH: &str = "/thread/";
pub const THREAD_VERSION: u64 = 2;
pub const WS_PATH: &str = "/api/ws";

#[derive(Serialize, Deserialize, JsonSchema, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct AiMessage {
    pub role: AiRole,
    pub text: String,
    pub time: u64,
}

#[derive(Serialize, Deserialize, JsonSchema, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum AiRole {
    Assistant,
    System,
    Tool,
    User,
}

#[derive(Serialize, Deserialize, JsonSchema, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum AiStatus {
    Off,
    Thinking,
    Waiting,
}

#[derive(Serialize, Deserialize, JsonSchema, Clone)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Event {
    Ai(EventAi),
    AiStatus(EventAiStatus),
    FileChanged(EventFileChanged),
    LangServer(EventLangServer),
    LangServerStatus(EventLangServerStatus),
    Lock(EventLock),
    Plugins(EventPlugins),
}

#[derive(Serialize, Deserialize, JsonSchema, Clone)]
#[serde(deny_unknown_fields)]
pub struct EventAi {
    pub message: AiMessage,
}

#[derive(Serialize, Deserialize, JsonSchema, Clone)]
#[serde(deny_unknown_fields)]
pub struct EventAiStatus {
    pub status: AiStatus,
}

#[derive(Serialize, Deserialize, JsonSchema, Clone)]
#[serde(deny_unknown_fields)]
pub struct EventFileChanged {
    pub path: String,
}

#[derive(Serialize, Deserialize, JsonSchema, Clone)]
#[serde(deny_unknown_fields)]
pub struct EventLangServer {
    pub announce: Announce,
    pub server: String,
}

#[derive(Serialize, Deserialize, JsonSchema, Clone)]
#[serde(deny_unknown_fields)]
pub struct EventLangServerStatus {
    pub running: bool,
    pub server: String,
}

#[derive(Serialize, Deserialize, JsonSchema, Clone)]
#[serde(deny_unknown_fields)]
pub struct EventLock {
    pub held: bool,
    pub holder: String,
    pub path: String,
}

#[derive(Serialize, Deserialize, JsonSchema, Clone)]
#[serde(deny_unknown_fields)]
pub struct EventPlugins {
    pub plugins: Vec<Plugin>,
}

#[derive(Serialize, Deserialize, JsonSchema, Clone)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ExportOpen {
    Local(ExportOpenLocal),
    Plugin(ExportOpenPlugin),
}

#[derive(Serialize, Deserialize, JsonSchema, Clone)]
#[serde(deny_unknown_fields)]
pub struct ExportOpenLocal {
    pub import_state: i64,
    pub server: String,
    pub source: Source,
}

#[derive(Serialize, Deserialize, JsonSchema, Clone)]
#[serde(deny_unknown_fields)]
pub struct ExportOpenPlugin {
    pub id: String,
}

pub fn forge_rev_decode(segment: &str) -> String {
    return segment.replace("%2F", "/").replace("%25", "%");
}

pub fn forge_rev_encode(rev: &str) -> String {
    return rev.replace('%', "%25").replace('/', "%2F");
}

#[derive(Serialize, Deserialize, JsonSchema, Clone)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ForgeEvent {
    Changed(ForgeEventChanged),
}

#[derive(Serialize, Deserialize, JsonSchema, Clone)]
#[serde(deny_unknown_fields)]
pub struct ForgeEventChanged {
    pub path: String,
}

#[derive(Serialize, Deserialize, JsonSchema, Clone)]
#[serde(deny_unknown_fields)]
pub struct GithubRepo {
    pub full_name: String,
    pub imported: bool,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LangServerFileState {
    pub running: bool,
    pub server: String,
    pub state: Option<FileState>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LangServerFlush {
    pub result: Result<Vec<Compiled>, String>,
    pub server: String,
}

#[derive(Serialize, Deserialize, JsonSchema, Clone)]
#[serde(deny_unknown_fields)]
pub struct LangServerProject {
    pub extensions: Vec<String>,
    pub project: Option<Project>,
    pub server: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LangServerTools {
    pub server: String,
    pub tools: Vec<Tool>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListEntry {
    pub dir: bool,
    pub name: String,
    pub path: String,
}

#[derive(Serialize, Deserialize, JsonSchema, Clone)]
#[serde(deny_unknown_fields)]
pub struct Lock {
    pub holder: String,
    pub path: String,
}

#[derive(Serialize, Deserialize, JsonSchema, Clone)]
#[serde(deny_unknown_fields)]
pub struct Plugin {
    pub enabled: PluginEnabled,
    pub hooks: Vec<PluginHook>,
    pub id: String,
    pub name: String,
    pub version: i64,
}

#[derive(Serialize, Deserialize, JsonSchema, Clone, Default)]
#[serde(deny_unknown_fields)]
pub struct PluginDefaults {
    pub input: BTreeMap<String, String>,
    pub output: BTreeMap<String, String>,
}

#[derive(Serialize, Deserialize, JsonSchema, Clone)]
#[serde(deny_unknown_fields)]
pub struct PluginEnabled {
    pub base: bool,
    pub projects: BTreeMap<String, bool>,
}

#[derive(Serialize, Deserialize, JsonSchema, Clone)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum PluginHook {
    Input(PluginHookInput),
    Node(PluginHookNode),
    Output(PluginHookOutput),
}

#[derive(Serialize, Deserialize, JsonSchema, Clone)]
#[serde(deny_unknown_fields)]
pub struct PluginHookInput {
    pub extensions: Vec<String>,
}

#[derive(Serialize, Deserialize, JsonSchema, Clone)]
#[serde(deny_unknown_fields)]
pub struct PluginHookNode {
    pub types: Vec<PluginTypeMatch>,
}

#[derive(Serialize, Deserialize, JsonSchema, Clone)]
#[serde(deny_unknown_fields)]
pub struct PluginHookOutput {
    pub types: Vec<PluginTypeMatch>,
}

#[derive(Serialize, Deserialize, JsonSchema, Clone)]
#[serde(deny_unknown_fields)]
pub struct PluginTypeMatch {
    pub name: String,
    pub source: Option<String>,
}

#[derive(Serialize, Deserialize, JsonSchema, Clone)]
#[serde(deny_unknown_fields)]
pub struct ProjectConfig {
    pub hidden: bool,
    pub name: String,
    pub remote: Option<String>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProjectInfo {
    pub name: String,
    pub public: bool,
    pub tags: Vec<String>,
    pub updated_ms: i64,
}

#[derive(Serialize, Deserialize, JsonSchema, Clone)]
#[serde(deny_unknown_fields)]
pub struct ProjectPlugin {
    pub plugin: Plugin,
    pub project: Option<bool>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReqAiContextLimit {
    pub limit: Option<u64>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReqAiHistory {}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReqAiSend {
    pub text: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReqBlobRead {
    pub path: String,
    pub project: String,
    pub rev: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReqDocEdit {
    pub client: String,
    pub contents_base64: String,
    pub editor: String,
    pub level_base64: String,
    pub path: String,
    pub revision: u64,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReqDocOpen {
    pub editor: String,
    pub path: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReqDocStep {
    pub client: String,
    pub editor: String,
    pub path: String,
    pub redo: bool,
    pub revision: u64,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReqDocSync {
    pub path: String,
    /// The revision the client holds; none forces the contents back regardless.
    pub revision: Option<u64>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReqDocWrite {
    pub client: String,
    pub contents_base64: String,
    pub path: String,
    pub revision: u64,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReqEdit {
    pub client: String,
    pub new_level: bool,
    pub patches: String,
    pub path: String,
    pub revision: u64,
    pub select_after: Option<String>,
    pub select_before: Option<String>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReqFileCreate {
    pub dir: String,
    pub folder: bool,
    pub name: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReqFileDelete {
    pub client: String,
    pub path: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReqFileRead {
    pub path: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReqFileRename {
    pub client: String,
    pub name: String,
    pub path: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReqFileWrite {
    pub bytes_base64: String,
    pub client: String,
    pub path: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReqFlush {
    pub client: String,
    pub path: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReqForgeStart {}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReqGithubImport {
    pub repo: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReqGithubInfo {}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReqGithubTokenSet {
    pub token: Option<String>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReqLangCalls {
    pub import_state: i64,
    pub server: String,
    pub source: Source,
}

/// Opens a module's export for the page: the files the export holds are then
/// served under `EXPORT_PATH/<id>/`, the id fresh per open (so a rebuilt editor's
/// files are never the browser's cached ones; the previous id of the same module
/// stops working).
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReqLangExportOpen {
    pub export: ExportOpen,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReqLangExportRead {
    pub import_state: i64,
    pub path: Vec<String>,
    pub server: String,
    pub source: Source,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReqLangFileState {
    pub path: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReqLangFlush {}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReqLangSourceRead {
    pub server: String,
    pub source: Source,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReqLangTool {
    pub apply: bool,
    pub args_json: String,
    pub client: String,
    pub name: String,
    pub server: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReqLangTools {
    pub path: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReqList {
    pub dir: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReqLocationSet {
    pub location: String,
    pub path: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReqLockAcquire {
    pub client: String,
    pub path: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReqLockRelease {
    pub client: String,
    pub path: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReqOpen {
    pub path: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReqPluginList {}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReqPluginSet {
    pub enabled: bool,
    pub id: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReqProjectAll {}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReqProjectCreate {
    pub name: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReqProjectDetail {
    pub project: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReqProjectHidden {
    pub hidden: bool,
    pub name: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReqProjectList {}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReqProjectPluginList {
    pub project: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReqProjectPluginSet {
    pub enabled: Option<bool>,
    pub id: String,
    pub project: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReqProjectPush {
    pub project: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReqProjectTagAdd {
    pub project: String,
    pub tag: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReqProjectTagRemove {
    pub project: String,
    pub tag: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReqProjectVisibility {
    pub name: String,
    pub public: bool,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReqRedo {
    pub client: String,
    pub path: String,
    pub revision: u64,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReqStart {}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReqSync {
    pub path: String,
    pub revision: u64,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReqTagList {}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReqThreadAddProject {
    pub id: String,
    pub project: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReqThreadCheckpoint {
    pub id: String,
    pub note: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReqThreadCreate {
    pub base: ThreadBase,
}

/// The changes of one turn, or of the whole thread against its merge target when
/// `turn` is unset.
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReqThreadDiff {
    pub id: String,
    pub turn: Option<u64>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReqThreadHalt {
    pub id: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReqThreadInfo {
    pub id: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReqThreadList {
    pub project: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReqThreadMerge {
    pub id: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReqThreadRename {
    pub id: String,
    pub title: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReqThreadUnhalt {
    pub id: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReqTreeList {
    pub dir: String,
    pub project: String,
    pub rev: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReqUndo {
    pub client: String,
    pub path: String,
    pub revision: u64,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RespAiContextLimit {}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RespAiHistory {
    pub context_limit: Option<u64>,
    pub messages: Vec<AiMessage>,
    pub status: AiStatus,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RespAiSend {}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RespBlobRead {
    pub errors: Option<Vec<CompileError>>,
    pub source: String,
    pub syntax: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RespDocEdit {
    pub accepted: bool,
    pub revision: u64,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RespDocOpen {
    pub contents_base64: String,
    pub revision: u64,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RespDocStep {
    pub level_base64: Option<String>,
    pub revision: u64,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RespDocSync {
    pub contents_base64: Option<String>,
    pub revision: u64,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RespDocWrite {
    pub accepted: bool,
    pub revision: u64,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RespEdit {
    pub accepted: bool,
    pub revision: u64,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RespFileCreate {
    pub path: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RespFileDelete {}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RespFileRead {
    pub bytes_base64: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RespFileRename {
    pub path: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RespFileWrite {}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RespFlush {}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RespForgeStart {
    pub keys: String,
    pub logged_in: bool,
    pub theme: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RespGithubImport {
    pub name: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RespGithubInfo {
    pub repos: Vec<GithubRepo>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RespGithubTokenSet {}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RespHistoryStep {
    pub patches: String,
    pub select: Option<String>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RespLangCalls {
    pub calls: Vec<Call>,
    pub stale: bool,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RespLangExportOpen {
    pub id: u64,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RespLangExportRead {
    pub bytes_base64: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RespLangFileState {
    pub servers: Vec<LangServerFileState>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RespLangFlush {
    pub servers: Vec<LangServerFlush>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RespLangSourceRead {
    pub syntax: String,
    pub text: Option<String>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RespLangTool {
    pub applied: Vec<String>,
    pub edits: Vec<Edit>,
    pub report_json: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RespLangTools {
    pub servers: Vec<LangServerTools>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RespList {
    pub dir: String,
    pub entries: Vec<ListEntry>,
    pub location: Option<String>,
    pub parent: Option<String>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RespLocationSet {}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RespLockAcquire {
    pub granted: bool,
    pub holder: Option<String>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RespLockRelease {}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RespOpen {
    pub location: Option<String>,
    pub revision: u64,
    pub source: String,
    pub syntax: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RespPluginList {
    pub plugins: Vec<Plugin>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RespPluginSet {}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RespProjectAll {
    pub projects: Vec<ProjectConfig>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RespProjectCreate {}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RespProjectDetail {
    pub branch: String,
    pub public: bool,
    pub remote: Option<String>,
    pub tags: Vec<String>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RespProjectHidden {}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RespProjectList {
    pub projects: Vec<ProjectInfo>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RespProjectPluginList {
    pub plugins: Vec<ProjectPlugin>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RespProjectPluginSet {}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RespProjectPush {}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RespProjectTagAdd {}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RespProjectTagRemove {}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RespProjectVisibility {}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RespRedo {
    pub revision: u64,
    pub step: Option<RespHistoryStep>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RespStart {
    pub dir: String,
    pub editable: bool,
    pub file: Option<String>,
    pub keys: String,
    pub lang_projects: Vec<LangServerProject>,
    pub locks: Vec<Lock>,
    pub plugin_defaults: PluginDefaults,
    pub plugins: Vec<Plugin>,
    pub theme: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RespSync {
    pub revision: u64,
    pub source: Option<String>,
    pub unwritten: bool,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RespTagList {
    pub tags: Vec<String>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RespThreadAddProject {}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RespThreadCheckpoint {
    pub turn: Option<u64>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RespThreadCreate {
    pub id: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RespThreadDiff {
    pub projects: Vec<ThreadDiff>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RespThreadHalt {}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RespThreadInfo {
    pub dir: String,
    pub projects: Vec<ThreadProjectState>,
    pub thread: Thread,
    pub working: Option<String>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RespThreadList {
    pub threads: Vec<ThreadInfo>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum RespThreadMerge {
    BuildFailed(RespThreadMergeBuildFailed),
    Busy,
    Conflicts(RespThreadMergeConflicts),
    Merged(RespThreadMergeMerged),
    Raced(RespThreadMergeRaced),
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RespThreadMergeBuildFailed {
    pub errors: Vec<TurnError>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RespThreadMergeConflicts {
    pub files: Vec<String>,
    pub project: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RespThreadMergeMerged {
    pub merged: Vec<ThreadMerged>,
    pub target: Option<String>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RespThreadMergeRaced {
    pub merged: Vec<ThreadMerged>,
    pub project: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RespThreadRename {}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RespThreadUnhalt {}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RespTreeList {
    pub entries: Vec<TreeEntry>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RespUndo {
    pub revision: u64,
    pub step: Option<RespHistoryStep>,
}

#[derive(Serialize, Deserialize, JsonSchema, Clone)]
#[serde(deny_unknown_fields)]
pub struct Thread {
    pub ai_context_limit: Option<u64>,
    pub ai_session: Option<String>,
    pub created_ms: i64,
    pub id: String,
    pub parent: Option<ThreadParent>,
    pub projects: BTreeMap<String, ThreadProject>,
    pub state: ThreadState,
    pub title: String,
    pub title_auto: bool,
    pub turns: Vec<Turn>,
    pub version: u64,
}

#[derive(Serialize, Deserialize, JsonSchema, Clone)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ThreadBase {
    Live(ThreadBaseLive),
    Main(ThreadBaseMain),
    Turn(ThreadBaseTurn),
}

#[derive(Serialize, Deserialize, JsonSchema, Clone)]
#[serde(deny_unknown_fields)]
pub struct ThreadBaseLive {
    pub thread: String,
}

#[derive(Serialize, Deserialize, JsonSchema, Clone)]
#[serde(deny_unknown_fields)]
pub struct ThreadBaseMain {
    pub project: String,
}

#[derive(Serialize, Deserialize, JsonSchema, Clone)]
#[serde(deny_unknown_fields)]
pub struct ThreadBaseTurn {
    pub thread: String,
    pub turn: u64,
}

/// A project's changes as a unified diff, with syntax files shown as their JSON.
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ThreadDiff {
    pub project: String,
    pub text: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ThreadInfo {
    pub blocked: bool,
    pub id: String,
    pub projects: Vec<String>,
    pub state: ThreadState,
    pub title: String,
    pub turns: u64,
    pub updated_ms: i64,
    pub working: Option<String>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ThreadMerged {
    pub commit: String,
    pub project: String,
}

#[derive(Serialize, Deserialize, JsonSchema, Clone)]
#[serde(deny_unknown_fields)]
pub struct ThreadParent {
    pub thread: String,
    pub turn: u64,
}

#[derive(Serialize, Deserialize, JsonSchema, Clone)]
#[serde(deny_unknown_fields)]
pub struct ThreadProject {
    pub added_turn: u64,
    pub base_branch: String,
    pub base_commit: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ThreadProjectState {
    pub base_branch: String,
    pub changed: bool,
    pub head: String,
    pub merging: bool,
    pub name: String,
    pub updated: bool,
}

#[derive(Serialize, Deserialize, JsonSchema, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum ThreadState {
    Halted,
    Merged,
    Open,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TreeEntry {
    pub dir: bool,
    pub name: String,
}

#[derive(Serialize, Deserialize, JsonSchema, Clone)]
#[serde(deny_unknown_fields)]
pub struct Turn {
    pub build: Option<TurnBuild>,
    pub commits: BTreeMap<String, String>,
    pub ended_ms: i64,
    pub kind: TurnKind,
    pub messages: Vec<AiMessage>,
    pub number: u64,
    pub started_ms: i64,
}

#[derive(Serialize, Deserialize, JsonSchema, Clone)]
#[serde(deny_unknown_fields)]
pub struct TurnBuild {
    pub errors: Vec<TurnError>,
    pub passed: bool,
}

#[derive(Serialize, Deserialize, JsonSchema, Clone)]
#[serde(deny_unknown_fields)]
pub struct TurnError {
    pub message: String,
    pub server: String,
    pub source: String,
}

#[derive(Serialize, Deserialize, JsonSchema, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum TurnKind {
    Ai,
    Manual,
    Merge,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WsClient {
    pub client: String,
    pub since: Option<u64>,
}

#[derive(Serialize, Deserialize, JsonSchema, Clone)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum WsServer {
    Event(WsServerEvent),
    Gap,
}

#[derive(Serialize, Deserialize, JsonSchema, Clone)]
#[serde(deny_unknown_fields)]
pub struct WsServerEvent {
    pub event: Event,
    pub seq: u64,
}
