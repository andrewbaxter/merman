use good_ormning::sqlite::{
    query::expr::SerialExpr,
    GenerateArgs,
    Version,
    VersionHandle,
    generate,
    schema::field::{
        field_bytes,
        field_i64,
        field_str,
    },
};

fn main() {
    fn docs(version: &VersionHandle) {
        let doc = version.table("doc");
        doc.rowid_field(None);
        let doc_path = doc.field("path", field_str().build());
        doc.field("position", field_i64().build());
        doc.field("contents", field_bytes().build());
        doc.unique_index("doc_path", &[&doc_path]);
        let doc_level = version.table("doc_level");
        doc_level.rowid_field(None);
        let doc_level_doc = doc_level.field("doc", field_i64().build());
        let doc_seq = doc_level.field("seq", field_i64().build());
        doc_level.field("editor", field_str().build());
        doc_level.field("data", field_bytes().build());
        doc_level.unique_index("doc_level_doc_seq", &[&doc_level_doc, &doc_seq]);
        return;
    }

    fn history(version: &VersionHandle) {
        let file = version.table("file");
        file.rowid_field(None);
        let path = file.field("path", field_str().build());
        file.field("position", field_i64().build());
        file.field("disk", field_str().build());
        file.field("disk_position", field_i64().opt().build());
        file.unique_index("file_path", &[&path]);
        let level = version.table("level");
        level.rowid_field(None);
        let level_file = level.field("file", field_i64().build());
        let seq = level.field("seq", field_i64().build());
        level.field("steps", field_str().build());
        level.field("select_before", field_str().opt().build());
        level.field("select_after", field_str().opt().build());
        level.unique_index("level_file_seq", &[&level_file, &seq]);
        return;
    }

    println!("cargo:rerun-if-changed=build.rs");
    let v0 = Version::new();
    history(&v0);
    let v1 = Version::new();
    history(&v1);
    docs(&v1);
    let v2 = Version::new();
    history(&v2);
    docs(&v2);
    let root = v2.table("root");
    root.rowid_field(None);
    let root_path = root.field("path", field_str().build());
    root.unique_index("root_path", &[&root_path]);
    let editor = v2.table("editor");
    editor.rowid_field(None);
    let editor_path = editor.field("path", field_str().build());
    editor.unique_index("editor_path", &[&editor_path]);
    let v3 = Version::new();
    history(&v3);
    docs(&v3);
    let root = v3.table("root");
    root.rowid_field(None);
    let root_path = root.field("path", field_str().build());
    root.unique_index("root_path", &[&root_path]);
    let editor = v3.table("editor");
    editor.rowid_field(None);
    let editor_path = editor.field("path", field_str().build());
    editor.field("disabled", field_i64().migrate_fill(SerialExpr::LitI64(0)).build());
    editor.unique_index("editor_path", &[&editor_path]);
    let v4 = Version::new();
    history(&v4);
    docs(&v4);
    let plugin_enabled = v4.table("plugin_enabled");
    plugin_enabled.rowid_field(None);
    let plugin_enabled_id = plugin_enabled.field("id", field_str().build());
    plugin_enabled.unique_index("plugin_enabled_id", &[&plugin_enabled_id]);
    let v5 = Version::new();
    history(&v5);
    docs(&v5);
    let session = v5.table("session");
    session.rowid_field(None);
    let session_id = session.field("id", field_str().build());
    session.field("subject", field_str().build());
    session.field("email", field_str().build());
    session.field("created_ms", field_i64().build());
    session.field("expires_ms", field_i64().build());
    session.unique_index("session_id", &[&session_id]);
    let api_token = v5.table("api_token");
    api_token.rowid_field(None);
    let api_token_token = api_token.field("token", field_str().build());
    api_token.field("thread", field_str().build());
    api_token.field("created_ms", field_i64().build());
    api_token.unique_index("api_token_token", &[&api_token_token]);
    generate(GenerateArgs {
        versions: vec![
            (0usize, v0.build()),
            (1usize, v1.build()),
            (2usize, v2.build()),
            (3usize, v3.build()),
            (4usize, v4.build()),
            (5usize, v5.build()),
        ],
        ..Default::default()
    }).unwrap();
}
