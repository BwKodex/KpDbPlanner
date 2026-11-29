//! Live introspection: read a running database's catalog into a
//! `SourceModel`. Heavy driver dependencies live here so `kpdb-core` stays light.

pub mod readonly;
