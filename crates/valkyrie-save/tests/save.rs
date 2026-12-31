//! What a save must survive: new fields, damage, a wrong key, and a game that is killed.

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use valkyrie_save::{SaveError, Source, Store, Writer};

#[derive(Serialize, Deserialize, PartialEq, Debug)]
struct Player {
    name: String,
    gold: u32,
    position: [f32; 3],
    items: Vec<String>,
}

#[derive(Serialize, Deserialize)]
struct PlayerLater {
    name: String,
    gold: u32,
    #[serde(default)]
    level: u32,
}

fn player(gold: u32) -> Player {
    Player { name: "Noa".into(), gold, position: [1.0, 2.5, -3.0], items: vec!["rope".into(); 40] }
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("valkyrie-save-test-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn store() -> Store {
    Store::shared([7; 32])
}

#[test]
fn round_trip_and_new_fields() {
    let path = folder("round").join("slot.sav");
    store().save(&path, "player", 1, &player(50)).unwrap();
    let loaded = store().load(&path, "player").unwrap();
    assert_eq!((loaded.schema, loaded.source), (1, Source::Primary));
    assert_eq!(loaded.decode::<Player>().unwrap(), player(50));
    let later: PlayerLater = loaded.decode().unwrap();
    assert_eq!((later.name.as_str(), later.gold, later.level), ("Noa", 50, 0));
}

#[test]
fn missing_is_not_damaged() {
    let path = folder("missing").join("slot.sav");
    assert!(matches!(store().load(&path, "player"), Err(SaveError::Missing)));
    fs::write(&path, b"nonsense").unwrap();
    assert!(matches!(store().load(&path, "player"), Err(SaveError::Damaged(_))));
}

#[test]
fn every_changed_byte_and_every_cut_is_caught() {
    let path = folder("damage").join("slot.sav");
    let good = store().encode("player", 1, &player(5)).unwrap();
    for i in 0..good.len() {
        let mut bad = good.clone();
        bad[i] ^= 0x40;
        fs::write(&path, &bad).unwrap();
        assert!(store().load(&path, "player").is_err(), "byte {i} changed unnoticed");
        fs::write(&path, &good[..i]).unwrap();
        assert!(store().load(&path, "player").is_err(), "cut to {i} bytes unnoticed");
    }
}

#[test]
fn wrong_key_and_wrong_kind_are_refused() {
    let path = folder("kind").join("slot.sav");
    store().save(&path, "player", 1, &player(5)).unwrap();
    assert!(matches!(store().load(&path, "settings"), Err(SaveError::WrongKind)));
    assert!(matches!(Store::shared([8; 32]).load(&path, "player"), Err(SaveError::Damaged(_))));
}

#[test]
fn backup_survives_a_damaged_file() {
    let dir = folder("backup");
    let path = dir.join("slot.sav");
    store().save(&path, "player", 1, &player(1)).unwrap();
    store().save(&path, "player", 1, &player(2)).unwrap();
    fs::write(&path, b"broken").unwrap();
    let loaded = store().load(&path, "player").unwrap();
    assert_eq!((loaded.source, loaded.decode::<Player>().unwrap().gold), (Source::Backup, 1));
    // The next save must not move the broken file over the good backup.
    store().save(&path, "player", 1, &player(3)).unwrap();
    assert!(dir.join("slot.sav.damaged").exists());
    fs::write(&path, b"broken again").unwrap();
    assert_eq!(store().load(&path, "player").unwrap().decode::<Player>().unwrap().gold, 1);
}

#[test]
fn json_repair_round_trip() {
    let path = folder("json").join("settings.sav");
    store().save(&path, "player", 2, &player(10)).unwrap();
    let json = store().load(&path, "player").unwrap().to_json().unwrap();
    store().from_json(&path, "player", 2, &json.replace("\"gold\": 10", "\"gold\": 99")).unwrap();
    assert_eq!(store().load(&path, "player").unwrap().decode::<Player>().unwrap(), player(99));
}

#[cfg(not(windows))]
#[test]
fn a_machine_key_is_refused_without_dpapi_and_nothing_is_written() {
    let dir = folder("machine");
    let refused = Store::machine(&dir.join("machine.key"));
    assert!(matches!(refused, Err(valkyrie_save::SaveError::Unsupported(_))));
    assert!(!dir.join("machine.key").exists());
}

#[cfg(windows)]
#[test]
fn machine_key_is_sealed_and_stable() {
    let dir = folder("machine");
    let (key_file, path) = (dir.join("machine.key"), dir.join("slot.sav"));
    Store::machine(&key_file).unwrap().save(&path, "player", 1, &player(4)).unwrap();
    assert!(fs::read(&key_file).unwrap().len() > 32, "the key must not be stored bare");
    let again = Store::machine(&key_file).unwrap().load(&path, "player").unwrap();
    assert_eq!(again.decode::<Player>().unwrap().gold, 4);
}

#[test]
fn background_writer_keeps_the_newest() {
    let path = folder("writer").join("slot.sav");
    let writer = Writer::new(store());
    for gold in 0..200 {
        writer.queue(&path, store().encode("player", 1, &player(gold)).unwrap());
    }
    assert!(writer.finish().is_empty());
    assert_eq!(store().load(&path, "player").unwrap().decode::<Player>().unwrap().gold, 199);
}
