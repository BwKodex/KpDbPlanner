//! The connection manager (#48): saved connections live in app settings,
//! never in a Project; the password lives in the OS keychain (a fake here).

use std::sync::Arc;

use kpdb_app::connections::{ConnectionInput, Connections, MemorySecrets, SecretStore};
use kpdb_app::settings::Settings;

fn temp(name: &str) -> (tempfile::TempDir, std::path::PathBuf) {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join(format!("{name}.json"));
    (d, p)
}

fn pg(name: &str, password: Option<&str>) -> ConnectionInput {
    ConnectionInput {
        name: name.into(),
        dialect: "postgresql".into(),
        host: Some("db.example.com".into()),
        port: Some(5433),
        database: "shop".into(),
        user: Some("app user".into()),
        password: password.map(String::from),
    }
}

#[test]
fn a_saved_connection_keeps_its_password_in_the_keychain_and_out_of_settings() {
    let (_d, path) = temp("settings");
    let secrets = Arc::new(MemorySecrets::default());
    let conns = Connections::new(Settings::open(&path), secrets.clone());
    let saved = conns.save(pg("prod", Some("p@ss/w:rd"))).unwrap();
    assert!(saved.has_secret);
    assert_eq!(saved.name, "prod");

    // the password is in the keychain ...
    assert_eq!(secrets.get("prod").unwrap().as_deref(), Some("p@ss/w:rd"));
    // ... and nowhere in the settings file
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(!text.contains("p@ss"), "settings leaked the secret: {text}");
    assert!(!text.contains("p%40ss"));
    // the list shows no secret either
    let list = conns.list();
    assert_eq!(list.len(), 1);
    assert!(!format!("{list:?}").contains("p@ss"));
}

#[test]
fn the_location_handed_to_the_reader_carries_the_encoded_password() {
    let (_d, path) = temp("settings");
    let conns = Connections::new(Settings::open(&path), Arc::new(MemorySecrets::default()));
    conns.save(pg("prod", Some("p@ss/w:rd"))).unwrap();
    assert_eq!(
        conns.location("prod").unwrap(),
        "postgres://app%20user:p%40ss%2Fw%3Ard@db.example.com:5433/shop"
    );
}

#[test]
fn saving_without_a_password_keeps_the_stored_one_and_an_empty_one_clears_it() {
    let (_d, path) = temp("settings");
    let secrets = Arc::new(MemorySecrets::default());
    let conns = Connections::new(Settings::open(&path), secrets.clone());
    conns.save(pg("prod", Some("one"))).unwrap();
    conns.save(pg("prod", None)).unwrap();
    assert_eq!(secrets.get("prod").unwrap().as_deref(), Some("one"));
    let cleared = conns.save(pg("prod", Some(""))).unwrap();
    assert!(!cleared.has_secret);
    assert_eq!(secrets.get("prod").unwrap(), None);
}

#[test]
fn deleting_a_connection_removes_its_secret() {
    let (_d, path) = temp("settings");
    let secrets = Arc::new(MemorySecrets::default());
    let conns = Connections::new(Settings::open(&path), secrets.clone());
    conns.save(pg("prod", Some("one"))).unwrap();
    conns.delete("prod").unwrap();
    assert!(conns.list().is_empty());
    assert_eq!(secrets.get("prod").unwrap(), None);
}

#[test]
fn a_sqlite_connection_is_just_a_path() {
    let (_d, path) = temp("settings");
    let conns = Connections::new(Settings::open(&path), Arc::new(MemorySecrets::default()));
    conns
        .save(ConnectionInput {
            name: "local".into(),
            dialect: "sqlite".into(),
            host: None,
            port: None,
            database: "/data/app.db".into(),
            user: None,
            password: None,
        })
        .unwrap();
    assert_eq!(conns.location("local").unwrap(), "/data/app.db");
}

#[test]
fn names_must_be_simple_and_dialects_known() {
    let (_d, path) = temp("settings");
    let conns = Connections::new(Settings::open(&path), Arc::new(MemorySecrets::default()));
    assert!(conns.save(pg("Bad Name!", None)).is_err());
    let mut c = pg("x", None);
    c.dialect = "oracle".into();
    assert!(conns.save(c).is_err());
}

/// The real OS keychain, when this machine has one we may use (CI runners
/// and containers often have none): the test then returns early.
#[test]
fn the_real_keychain_round_trips_a_secret_when_available() {
    let store = kpdb_app::connections::KeychainSecrets::new("KpDbPlanner-test");
    let account = format!("kpdb-test-{}", std::process::id());
    if store.set(&account, "s3cret").is_err() {
        eprintln!("skipped: no usable OS keychain here");
        return;
    }
    assert_eq!(store.get(&account).unwrap().as_deref(), Some("s3cret"));
    store.delete(&account).unwrap();
    assert_eq!(store.get(&account).unwrap(), None);
}
