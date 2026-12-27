use good_ormning::sqlite::{
    GenerateArgs,
    Version,
    generate,
    query::expr::SerialExpr,
    schema::field::{
        field_i64,
        field_str,
    },
};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let v0 = Version::new();
    let project = v0.table("project");
    project.rowid_field(None);
    let project_name = project.field("name", field_str().build());
    project.field("folder", field_str().build());
    project.field("public", field_i64().build());
    project.field("created_ms", field_i64().build());
    project.unique_index("project_name", &[&project_name]);
    let folder = v0.table("folder");
    folder.rowid_field(None);
    let folder_path = folder.field("path", field_str().build());
    folder.unique_index("folder_path", &[&folder_path]);
    let build = v0.table("build");
    build.rowid_field(None);
    let build_id = build.field("id", field_str().build());
    build.field("created_ms", field_i64().build());
    build.field("updated_ms", field_i64().build());
    build.unique_index("build_id", &[&build_id]);
    let build_project = v0.table("build_project");
    build_project.rowid_field(None);
    let build_project_build = build_project.field("build", field_i64().build());
    let build_project_project = build_project.field("project", field_i64().build());
    build_project.field("base_branch", field_str().build());
    build_project.field("branch", field_str().build());
    build_project.unique_index("build_project_unique", &[&build_project_build, &build_project_project]);
    let session = v0.table("session");
    session.rowid_field(None);
    let session_id = session.field("id", field_str().build());
    session.field("subject", field_str().build());
    session.field("email", field_str().build());
    session.field("created_ms", field_i64().build());
    session.field("expires_ms", field_i64().build());
    session.unique_index("session_id", &[&session_id]);
    let api_token = v0.table("api_token");
    api_token.rowid_field(None);
    let api_token_token = api_token.field("token", field_str().build());
    api_token.field("build", field_str().build());
    api_token.field("created_ms", field_i64().build());
    api_token.unique_index("api_token_token", &[&api_token_token]);

    // v1: builds became threads, which live in git refs rather than the database, and
    // api tokens name the thread they were made for.
    let v1 = Version::new();
    let project = v1.table("project");
    project.rowid_field(None);
    let project_name = project.field("name", field_str().build());
    project.field("folder", field_str().build());
    project.field("public", field_i64().build());
    project.field("created_ms", field_i64().build());
    project.unique_index("project_name", &[&project_name]);
    let folder = v1.table("folder");
    folder.rowid_field(None);
    let folder_path = folder.field("path", field_str().build());
    folder.unique_index("folder_path", &[&folder_path]);
    let session = v1.table("session");
    session.rowid_field(None);
    let session_id = session.field("id", field_str().build());
    session.field("subject", field_str().build());
    session.field("email", field_str().build());
    session.field("created_ms", field_i64().build());
    session.field("expires_ms", field_i64().build());
    session.unique_index("session_id", &[&session_id]);
    let api_token = v1.table("api_token");
    api_token.rowid_field(None);
    let api_token_token = api_token.field("token", field_str().build());
    api_token.field("thread", field_str().migrate_fill(SerialExpr::LitString(String::new())).build());
    api_token.field("created_ms", field_i64().build());
    api_token.unique_index("api_token_token", &[&api_token_token]);
    let v2 = Version::new();
    let project = v2.table("project");
    project.rowid_field(None);
    let project_name = project.field("name", field_str().build());
    project.field("folder", field_str().build());
    project.field("public", field_i64().build());
    project.field("created_ms", field_i64().build());
    project.field("hidden", field_i64().migrate_fill(SerialExpr::LitI64(0)).build());
    project.field("remote", field_str().migrate_fill(SerialExpr::LitString(String::new())).build());
    project.unique_index("project_name", &[&project_name]);
    let folder = v2.table("folder");
    folder.rowid_field(None);
    let folder_path = folder.field("path", field_str().build());
    folder.unique_index("folder_path", &[&folder_path]);
    let session = v2.table("session");
    session.rowid_field(None);
    let session_id = session.field("id", field_str().build());
    session.field("subject", field_str().build());
    session.field("email", field_str().build());
    session.field("created_ms", field_i64().build());
    session.field("expires_ms", field_i64().build());
    session.unique_index("session_id", &[&session_id]);
    let api_token = v2.table("api_token");
    api_token.rowid_field(None);
    let api_token_token = api_token.field("token", field_str().build());
    api_token.field("thread", field_str().build());
    api_token.field("created_ms", field_i64().build());
    api_token.unique_index("api_token_token", &[&api_token_token]);
    let github = v2.table("github");
    github.rowid_field(None);
    github.field("token", field_str().build());
    let v3 = Version::new();
    let project = v3.table("project");
    project.rowid_field(None);
    let project_name = project.field("name", field_str().build());
    project.field("folder", field_str().build());
    project.field("public", field_i64().build());
    project.field("created_ms", field_i64().build());
    project.field("hidden", field_i64().build());
    project.field("remote", field_str().build());
    project.unique_index("project_name", &[&project_name]);
    let folder = v3.table("folder");
    folder.rowid_field(None);
    let folder_path = folder.field("path", field_str().build());
    folder.unique_index("folder_path", &[&folder_path]);
    let session = v3.table("session");
    session.rowid_field(None);
    let session_id = session.field("id", field_str().build());
    session.field("subject", field_str().build());
    session.field("email", field_str().build());
    session.field("created_ms", field_i64().build());
    session.field("expires_ms", field_i64().build());
    session.unique_index("session_id", &[&session_id]);
    let api_token = v3.table("api_token");
    api_token.rowid_field(None);
    let api_token_token = api_token.field("token", field_str().build());
    api_token.field("thread", field_str().build());
    api_token.field("created_ms", field_i64().build());
    api_token.unique_index("api_token_token", &[&api_token_token]);
    let github = v3.table("github");
    github.rowid_field(None);
    github.field("token", field_str().build());
    let project_tag = v3.table("project_tag");
    project_tag.rowid_field(None);
    let project_tag_project = project_tag.field("project", field_str().build());
    let project_tag_tag = project_tag.field("tag", field_str().build());
    project_tag.unique_index("project_tag_unique", &[&project_tag_project, &project_tag_tag]);
    let v4 = Version::new();
    let project = v4.table("project");
    project.rowid_field(None);
    let project_name = project.field("name", field_str().build());
    project.field("public", field_i64().build());
    project.field("created_ms", field_i64().build());
    project.field("hidden", field_i64().build());
    project.field("remote", field_str().build());
    project.unique_index("project_name", &[&project_name]);
    let session = v4.table("session");
    session.rowid_field(None);
    let session_id = session.field("id", field_str().build());
    session.field("subject", field_str().build());
    session.field("email", field_str().build());
    session.field("created_ms", field_i64().build());
    session.field("expires_ms", field_i64().build());
    session.unique_index("session_id", &[&session_id]);
    let api_token = v4.table("api_token");
    api_token.rowid_field(None);
    let api_token_token = api_token.field("token", field_str().build());
    api_token.field("thread", field_str().build());
    api_token.field("created_ms", field_i64().build());
    api_token.unique_index("api_token_token", &[&api_token_token]);
    let github = v4.table("github");
    github.rowid_field(None);
    github.field("token", field_str().build());
    let project_tag = v4.table("project_tag");
    project_tag.rowid_field(None);
    let project_tag_project = project_tag.field("project", field_str().build());
    let project_tag_tag = project_tag.field("tag", field_str().build());
    project_tag.unique_index("project_tag_unique", &[&project_tag_project, &project_tag_tag]);
    generate(GenerateArgs {
        versions: vec![
            (0usize, v0.build()),
            (1usize, v1.build()),
            (2usize, v2.build()),
            (3usize, v3.build()),
            (4usize, v4.build()),
        ],
        ..Default::default()
    }).unwrap();
}
