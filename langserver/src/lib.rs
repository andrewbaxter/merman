#[cfg(test)]
mod tests {
    use super::schema;

    #[test]
    fn schema_json_current() {
        let expected = serde_json::to_string_pretty(&schema()).unwrap();
        let actual = include_str!("../schema.json");
        assert!(
            actual.trim_end() == expected.trim_end(),
            "schema.json is stale; regenerate with `cargo run -p merman_langserver --bin merman-langserver-schema > langserver/schema.json`"
        );
    }
}

use {
    schemars::JsonSchema,
    schemask_core::{
        Maskoidy,
        Schemask,
    },
    schemask_derive::Maskoidy,
    serde::{
        Deserialize,
        Serialize,
    },
};

#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Announce {
    Compiled(Compiled),
    Dirty(AnnounceDirtyData),
    Project(Project),
    Removed(AnnounceRemovedData),
    Settled(AnnounceSettledData),
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct AnnounceDirtyData {
    pub path: String,
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct AnnounceRemovedData {
    pub path: String,
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct AnnounceSettledData {
    pub path: String,
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Call {
    pub expr: i64,
    pub type_name: Option<String>,
    pub type_source: Option<Source>,
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct ClientMessage {
    pub id: u64,
    pub req: Request,
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Compiled {
    pub source: Source,
    pub import_state: i64,
    pub started_ms: i64,
    pub ended_ms: i64,
    pub logs: Vec<Log>,
    pub errors: Vec<CompileError>,
    pub export: Option<Export>,
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct CompileError {
    pub location: Location,
    pub message: String,
    pub related: Vec<Related>,
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Edit {
    pub location: Location,
    pub path: String,
    pub value_json: String,
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Export {
    pub exporter: String,
    pub type_name: Option<String>,
    pub type_source: Option<Source>,
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct FileState {
    pub dirty: bool,
    pub compiles: Vec<Compiled>,
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Location {
    pub source: Source,
    pub expr: Option<i64>,
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Log {
    pub at_ms: i64,
    pub message: String,
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug, Default, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Project {
    pub roots: Vec<String>,
    pub modules: Vec<String>,
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Related {
    pub location: Location,
    pub description: String,
}

#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    ArtifactRead(RequestArtifactReadData),
    Calls(RequestCallsData),
    ExportList(RequestExportListData),
    ExportRead(RequestExportReadData),
    FileState(RequestFileStateData),
    Flush,
    Pause(RequestPauseData),
    SourceRead(RequestSourceReadData),
    Tool(RequestToolData),
    Tools,
    Trace(RequestTraceData),
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct RequestArtifactReadData {
    pub source: Source,
    pub import_state: i64,
    pub index: i64,
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct RequestCallsData {
    pub source: Source,
    pub import_state: i64,
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct RequestExportListData {
    pub source: Source,
    pub import_state: i64,
    pub path: Vec<String>,
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct RequestExportReadData {
    pub source: Source,
    pub import_state: i64,
    pub path: Vec<String>,
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct RequestFileStateData {
    pub path: String,
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct RequestPauseData {
    pub paused: bool,
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct RequestSourceReadData {
    pub source: Source,
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct RequestToolData {
    pub name: String,
    pub args_json: String,
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct RequestTraceData {
    pub source: Source,
    pub import_state: i64,
    pub expr: i64,
}

#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Response {
    ArtifactRead(ResponseArtifactReadData),
    Calls(ResponseCallsData),
    ExportList(ResponseExportListData),
    ExportRead(ResponseExportReadData),
    Failed(ResponseFailedData),
    FileState(FileState),
    Flush(ResponseFlushData),
    Pause,
    SourceRead(ResponseSourceReadData),
    Tool(ResponseToolData),
    Tools(ResponseToolsData),
    Trace(ResponseTraceData),
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct ResponseArtifactReadData {
    pub body_json: String,
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct ResponseCallsData {
    pub calls: Vec<Call>,
    pub stale: bool,
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct ResponseExportListData {
    pub entries: Vec<String>,
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct ResponseExportReadData {
    pub bytes_base64: String,
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct ResponseFailedData {
    pub message: String,
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct ResponseFlushData {
    pub compiled: Vec<Compiled>,
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct ResponseSourceReadData {
    pub text: Option<String>,
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct ResponseToolData {
    pub edits: Vec<Edit>,
    pub report_json: String,
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct ResponseToolsData {
    pub tools: Vec<Tool>,
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct ResponseTraceData {
    pub entries_json: String,
    pub stale: bool,
}

pub fn schema() -> Schemask {
    let Schemask::V1(mut server) = ServerMessage::schemask();
    let Schemask::V1(client) = ClientMessage::schemask();
    server.bindings.extend(client.bindings);
    return Schemask::V1(server);
}

#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ServerMessage {
    Ev(ServerMessageEvData),
    Res(ServerMessageResData),
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct ServerMessageEvData {
    pub ev: Announce,
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct ServerMessageResData {
    pub id: u64,
    pub res: Response,
}

#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Source {
    Local(SourceLocalData),
    Remote(SourceRemoteData),
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[serde(deny_unknown_fields)]
pub struct SourceLocalData {
    pub path: String,
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[serde(deny_unknown_fields)]
pub struct SourceRemoteData {
    pub spec: String,
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Tool {
    pub name: String,
    pub description: String,
    pub args_schema_json: String,
}
