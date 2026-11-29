#![allow(dead_code)]
use kpdb_core::import::model::*;
use kpdb_core::import::ReadResult;
use kpdb_ef::{read, CsFile};

pub fn read_one(text: &str) -> ReadResult {
    read(&[CsFile {
        path: "Model.cs".into(),
        text: text.into(),
    }])
}

pub fn table<'a>(r: &'a ReadResult, name: &str) -> &'a SourceTable {
    match &r.model.find(&QualName::new(None, name)).unwrap().body {
        ObjectBody::Table(t) => t,
        b => panic!("not a table: {b:?}"),
    }
}

pub fn codes(r: &ReadResult) -> Vec<&'static str> {
    r.diagnostics.iter().map(|d| d.code).collect()
}
