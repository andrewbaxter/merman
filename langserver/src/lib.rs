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
    Dirty(AnnounceDirty),
    Removed(AnnounceRemoved),
    Settled(AnnounceSettled),
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct AnnounceDirty {
    pub path: String,
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct AnnounceRemoved {
    pub path: String,
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct AnnounceSettled {
    pub path: String,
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
#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Related {
    pub location: Location,
    pub description: String,
}

#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    ArtifactRead(RequestArtifactRead),
    ExportList(RequestExportList),
    ExportRead(RequestExportRead),
    FileState(RequestFileState),
    Flush,
    Pause(RequestPause),
    Roots(RequestRoots),
    SourceRead(RequestSourceRead),
    Tool(RequestTool),
    Tools,
    Trace(RequestTrace),
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct RequestArtifactRead {
    pub source: Source,
    pub import_state: i64,
    pub index: i64,
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct RequestExportList {
    pub source: Source,
    pub import_state: i64,
    pub path: Vec<String>,
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct RequestExportRead {
    pub source: Source,
    pub import_state: i64,
    pub path: Vec<String>,
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct RequestFileState {
    pub path: String,
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct RequestPause {
    pub paused: bool,
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct RequestRoots {
    pub roots: Vec<String>,
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct RequestSourceRead {
    pub source: Source,
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct RequestTool {
    pub name: String,
    pub args_json: String,
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct RequestTrace {
    pub source: Source,
    pub import_state: i64,
    pub expr: i64,
}

#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Response {
    ArtifactRead(ResponseArtifactRead),
    ExportList(ResponseExportList),
    ExportRead(ResponseExportRead),
    Failed(ResponseFailed),
    FileState(FileState),
    Flush(ResponseFlush),
    Pause,
    Roots,
    SourceRead(ResponseSourceRead),
    Tool(ResponseTool),
    Tools(ResponseTools),
    Trace(ResponseTrace),
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct ResponseArtifactRead {
    pub body_json: String,
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct ResponseExportList {
    pub entries: Vec<String>,
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct ResponseExportRead {
    pub bytes_base64: String,
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct ResponseFailed {
    pub message: String,
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct ResponseFlush {
    pub compiled: Vec<Compiled>,
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct ResponseSourceRead {
    pub text: Option<String>,
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct ResponseTool {
    pub edits: Vec<Edit>,
    pub report_json: String,
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct ResponseTools {
    pub tools: Vec<Tool>,
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct ResponseTrace {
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
    Ev(ServerMessageEv),
    Res(ServerMessageRes),
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct ServerMessageEv {
    pub ev: Announce,
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct ServerMessageRes {
    pub id: u64,
    pub res: Response,
}

#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Source {
    Local(SourceLocal),
    Remote(SourceRemote),
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[serde(deny_unknown_fields)]
pub struct SourceLocal {
    pub path: String,
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, JsonSchema, Maskoidy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[serde(deny_unknown_fields)]
pub struct SourceRemote {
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
