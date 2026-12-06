//! Shell and cellon lines.

use effects::decode::{cellon, shell};
use effects::{
    Bucket, CellonOption, Condition, DecodeError, EffectKind, Evidence, Op, ShellOption, StatId, Value, Verification,
};

/// The owner's decision (2026-12-04): the shell S-% and the race shells go on the base attack, before defence; the
/// calculator's answers confirm S-% and the animal shell (`evidence/combat/base/calculator.toml`), the other race
/// shells stay the owner's.
#[test]
fn shell_damage_and_race_shells_are_s_pct() {
    let s_pct = shell::decode(ShellOption::DamagePct, 12);
    assert_eq!(
        s_pct.effect().what,
        EffectKind::Damage {
            bucket: Bucket::BaseSPct,
            op: Op::Add,
            value: Value::Flat(12)
        }
    );
    assert_eq!(s_pct.status(), Verification::Verified(Evidence::Calculator));
    let animals = shell::decode(ShellOption::VsAnimal, 8);
    assert!(matches!(
        animals.effect().what,
        EffectKind::Damage {
            bucket: Bucket::BaseSPct,
            ..
        }
    ));
    assert_eq!(animals.effect().condition, Condition::TargetAnimal);
    assert_eq!(
        shell::decode(ShellOption::VsPlant, 8).status(),
        Verification::Verified(Evidence::Owner)
    );
}

/// Every shell and cellon option decodes; decreases are negative; codes the game lacks are refused.
#[test]
fn every_option_decodes() {
    for option in ShellOption::ALL {
        assert_eq!(
            shell::decode_code(option.code(), 5)
                .expect("a game code")
                .effect()
                .origin,
            shell::decode(*option, 5).effect().origin
        );
    }
    for option in CellonOption::ALL {
        assert!(cellon::decode_code(option.code(), 5).is_ok());
    }
    let mp = shell::decode(ShellOption::ReducedMpCost, 7);
    assert_eq!(
        mp.effect().what,
        EffectKind::Stat {
            stat: StatId::MpCostPct,
            op: Op::Add,
            value: Value::Flat(-7)
        }
    );
    assert_eq!(shell::decode_code(0, 1), Err(DecodeError::UnknownShellOption(0)));
    assert_eq!(shell::decode_code(97, 1), Err(DecodeError::UnknownShellOption(97)));
    assert_eq!(cellon::decode_code(6, 1), Err(DecodeError::UnknownCellonOption(6)));
}

/// Shell options 86 and 87 dodge in PvP only (client texts 2910, 2911; the reference server's dodge check reads them
/// in PvP only): 86 magic attacks, 87 every attack, each with the line's value as its chance.
#[test]
fn magic_and_all_dodge_shells_are_pvp() {
    let magic = shell::decode(ShellOption::IgnoreMagicDamage, 7);
    assert_eq!(
        magic.effect().what,
        EffectKind::Stat {
            stat: StatId::DodgePvpMagic,
            op: Op::Add,
            value: Value::Flat(7)
        }
    );
    let all = shell::decode(ShellOption::DodgeAll, 4);
    assert_eq!(
        all.effect().what,
        EffectKind::Stat {
            stat: StatId::DodgeGuaranteedChance,
            op: Op::Add,
            value: Value::Flat(4)
        }
    );
    assert_eq!(all.effect().condition, Condition::Pvp);
}
