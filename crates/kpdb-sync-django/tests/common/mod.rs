#![allow(dead_code)]
use kpdb_core::import::model::*;
use kpdb_sync_django::{read, DjangoRead, PyFile};

pub fn read_one(path: &str, text: &str) -> DjangoRead {
    read(&[PyFile {
        path: path.into(),
        text: text.into(),
    }])
}

pub fn table<'a>(r: &'a DjangoRead, name: &str) -> &'a SourceTable {
    let o = r
        .model
        .objects
        .iter()
        .find(|o| o.name.name == name)
        .unwrap_or_else(|| panic!("no table {name}: {:?}", r.model.objects));
    match &o.body {
        ObjectBody::Table(t) => t,
        _ => panic!("not a table"),
    }
}
