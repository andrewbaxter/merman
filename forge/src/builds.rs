use {
    crate::{
        Forge,
        store::{
            dbm,
            now_ms,
        },
    },
    good_ormning::sqlite::{
        good_query,
        good_query_many,
        good_query_opt,
    },
    loga::ea,
    merman_api::{
        BuildProject,
        ForgeEvent,
    },
};

pub fn builds_touch(forge: &Forge, build: &str) {
    let now = now_ms();
    let result = (|| -> Result<Option<i64>, good_ormning::runtime::GoodError> {
        let mut db = forge.store.db.lock().unwrap();
        let before = good_query_opt!(
            dbm,
            "select updated_ms from build where id = ${string = build}";
            &mut *db
        )?;
        good_query!(
            dbm,
            "update build set updated_ms = ${i64 = now} where id = ${string = build}";
            &mut *db
        )?;
        return Ok(before);
    })();
    match result {
        Ok(Some(before)) if now - before < 10_000 => { },
        Ok(_) => _ = forge.events.send(ForgeEvent::Changed { path: "forge:/builds".to_string() }),
        Err(e) => forge.log.log_err(loga::WARN, loga::err_with(e.to_string(), ea!(build = build))),
    }
    return;
}

pub fn builds_projects(forge: &Forge, build: &str) -> Result<Vec<BuildProject>, loga::Error> {
    let rows = good_query_many!(
        dbm,
        "select project.name as name, build_project.base_branch as base_branch from build_project join build on build.rowid = build_project.build join project on project.rowid = build_project.project where build.id = ${string = build} order by project.name";
        &mut *forge.store.db.lock().unwrap()
    ).map_err(|e| loga::err(e.to_string()))?;
    return Ok(rows.into_iter().map(|r| BuildProject {
        name: r.name,
        base_branch: r.base_branch,
    }).collect());
}

pub fn builds_exists(forge: &Forge, build: &str) -> Result<Option<i64>, loga::Error> {
    let row = good_query_opt!(
        dbm,
        "select updated_ms from build where id = ${string = build}";
        &mut *forge.store.db.lock().unwrap()
    ).map_err(|e| loga::err(e.to_string()))?;
    return Ok(row);
}
