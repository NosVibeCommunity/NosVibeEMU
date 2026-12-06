//! `scenario replay <recording>`: a shard's recording (`docs/spec/toolkit/recorder.md`) replayed by the binary, which
//! says whether the replay did what the recording says.

use ids::{AccountId, CharacterId, Class, Gender, HairColor, HairStyle, MapId};
use std::path::{Path, PathBuf};
use std::process::Command;
use testkit::harness::synthetic_content;
use testkit::sim::{CharacterRecord, Login, Region, Role, SimConfig, Simulator};

const CH1: ids::ChannelId = ids::ChannelId::new(1);

fn character(n: u64) -> CharacterRecord {
    CharacterRecord {
        id: CharacterId::new(n),
        name: format!("Hero{n}").into(),
        class: Class::Swordsman,
        gender: Gender::Male,
        hair_style: HairStyle::new(0),
        hair_color: HairColor::new(0),
        level: 1,
        job_level: 1,
        hero_level: 0,
        hp: 221,
        mp: 60,
        map: MapId::new(1),
        cell: content::CellPos::new(10 + u16::try_from(n).unwrap(), 6),
        items: Default::default(),
        progress: Default::default(),
        save_version: 1,
    }
}

fn login(n: u64) -> Login {
    Login {
        account: AccountId::new(n),
        role: Role::Player,
        character: CharacterId::new(n),
        channel: CH1,
        region: Region::English,
    }
}

/// A recording of two players meeting and one leaving, as the file `record.stop` writes.
fn recording() -> String {
    let mut sim = Simulator::with_game(synthetic_content(), SimConfig::default()).unwrap();
    for n in 1..=2 {
        sim.store_mut().insert(character(n));
    }
    let one = sim.enter(login(1)).unwrap();
    sim.start_recording(CH1).unwrap().unwrap();
    let two = sim.enter(login(2)).unwrap();
    sim.advance(1_000).unwrap();
    sim.disconnect(two).unwrap();
    sim.disconnect(one).unwrap();
    sim.advance(1_000).unwrap();
    sim.stop_recording(CH1).unwrap().unwrap().to_text()
}

fn scratch(name: &str, text: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("nosvibe-scenario-{name}-{}.nvrec", std::process::id()));
    std::fs::write(&path, text).unwrap();
    path
}

/// Runs `scenario replay <path>` on the repository's synthetic content; its exit code and its output.
fn replay(path: &Path) -> (Option<i32>, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_scenario"))
        .arg("replay")
        .arg(path)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stdout).into_owned() + &String::from_utf8_lossy(&output.stderr);
    (output.status.code(), text)
}

#[test]
fn a_recording_replays_and_a_changed_one_names_where_it_differs() {
    let text = recording();
    let good = scratch("good", &text);
    let (code, output) = replay(&good);
    assert_eq!(code, Some(0), "{output}");
    assert!(output.contains("replays as recorded"), "{output}");

    // Another position in the recorded output: the replay sends the real one.
    let at = text.rfind("c_info ").expect("a recorded map join");
    let mut changed = text.clone();
    changed.replace_range(at..at + "c_info".len(), "c_inf0");
    let changed_path = scratch("changed", &changed);
    let (code, output) = replay(&changed_path);
    assert_eq!(code, Some(1), "{output}");

    // `--content` without its folder is refused, not read as the default content.
    let output = Command::new(env!("CARGO_BIN_EXE_scenario"))
        .arg("replay")
        .arg(&good)
        .arg("--content")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2), "{output:?}");

    let (code, output) = replay(Path::new("/nonexistent/recording.nvrec"));
    assert_eq!(code, Some(2), "{output}");
    for path in [good, changed_path] {
        let _ = std::fs::remove_file(path);
    }
}

#[test]
fn replay_needs_one_recording() {
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_scenario"))
            .arg("replay")
            .args(args)
            .output()
            .unwrap()
            .status
            .code()
    };
    assert_eq!(run(&[]), Some(2));
    assert_eq!(run(&["a.nvrec", "b.nvrec"]), Some(2));
    assert_eq!(run(&["--bless", "a.nvrec"]), Some(2));
}
