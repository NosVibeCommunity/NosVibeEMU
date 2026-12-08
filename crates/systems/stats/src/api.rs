//! The stats API (`docs/spec/stats/api.md`; plan D64): `stats.get`, `stats.show` (`$stats`) and `stats.schema`.
//!
//! Every answer is rendered from the player's sheet as it is (the sheet is rebuilt when a source changes, never here)
//! and the texts of the asked language (`rules::stats::explain`). Rendering allocates: it runs only for these
//! commands, never on the game path.

use crate::Reads;
use crate::json::Json;
use content::{Lang, View, class_name};
use effects::{Bucket, Condition, EffectKind, StatId, StateFlag};
use game_api::items::MateGear;
use game_api::{
    Access, ChatForm, CommandCall, CommandError, CommandSpec, CompanionKind, Ctx, Param, ParamKind, Player, PlayerKey,
    Reach, Registrar, Role,
};
use ids::EquipSlot;
use rules::stats::{
    Contribution, Gear, ItemPart, ProfileField, Source, SpecialistPart, StatSheet, Target, TextRef, WindowAttack,
    explain, window,
};

/// The version of the answers' shape: raised on any change a reader would notice (a name renamed or removed, a field
/// moved). Adding a stat, a bucket or a field does not raise it.
pub const SCHEMA: u32 = 1;

/// The most chat lines `$stats` answers; the last says where the rest is.
pub const CHAT_LINES: usize = 20;

/// The language codes a caller may ask for.
const LANGS: &[&str] = &["cz", "de", "es", "fr", "it", "pl", "tr", "uk"];

const GET_USAGE: &str = "stats.get [<player>] [stat=<name>] [mate=pet|partner] [lang=<code>] [raw=yes|no]";
const SHOW_USAGE: &str = "stats.show [<player>] [<stat>] [mate=pet|partner] [lang=<code>]";

/// Registers `stats.get`, `stats.show` and `stats.schema`.
pub fn register(r: &mut Registrar<'_>) {
    r.command(CommandSpec {
        name: "stats.get",
        aliases: &[],
        summary: "A player's stats: the window, every stat, bucket and profile number with its sources and their client \
                  texts, the conditional bonuses apart, procs, states, specials and unknown effects (versioned JSON).",
        params: const {
            &[
                Param::optional("player", ParamKind::Player, "the character's name (in game: yourself)"),
                Param::optional("stat", ParamKind::Word, "one stat, bucket or profile number by name"),
                Param::optional(
                    "mate",
                    ParamKind::Choice(&["pet", "partner"]),
                    "the player's team pet or partner standing on its map instead of the player (task 6.5)",
                ),
                Param::optional("lang", ParamKind::Choice(LANGS), "the texts' language (default uk)"),
                Param::optional(
                    "raw",
                    ParamKind::Choice(&["yes", "no"]),
                    "yes: every stat and bucket, zeros included, with its uncapped total",
                ),
            ]
        },
        access: Access {
            role: Role::GameMaster,
            changes_state: false,
        },
        reach: Reach::Find,
        chat: ChatForm::Generic,
        handler: get,
    });
    r.command(CommandSpec {
        name: "stats.show",
        aliases: &["stats"],
        summary: "A player's stats as short chat lines: the window and the non-zero totals by group, or one stat with \
                  its sources and conditional bonuses.",
        params: const {
            &[
                Param::optional("player", ParamKind::Player, "the character's name (in game: yourself)"),
                Param::optional("stat", ParamKind::Word, "one stat, bucket or profile number by name"),
                Param::optional(
                    "mate",
                    ParamKind::Choice(&["pet", "partner"]),
                    "the player's team pet or partner standing on its map instead of the player (task 6.5)",
                ),
                Param::optional("lang", ParamKind::Choice(LANGS), "the texts' language (default uk)"),
            ]
        },
        access: Access {
            role: Role::GameMaster,
            changes_state: false,
        },
        reach: Reach::Find,
        chat: ChatForm::Generic,
        handler: show,
    });
    r.command(CommandSpec {
        name: "stats.schema",
        aliases: &[],
        summary: "Every stat, bucket and profile number of the stats API with its group, unit, description and dormant \
                  mark, the source kinds, conditions and states, and the schema version.",
        params: &[],
        access: Access {
            role: Role::GameMaster,
            changes_state: false,
        },
        reach: Reach::Find,
        chat: ChatForm::Generic,
        handler: |_, _| Ok(schema()),
    });
}

/// The player of the shard named `name`, without case.
fn find(ctx: &Ctx<'_>, name: &str) -> Option<PlayerKey> {
    ctx.world()
        .players()
        .find(|(_, player)| player.name.eq_ignore_ascii_case(name))
        .map(|(key, _)| key)
}

/// A target by its stable name: a stat, a bucket or a profile number.
#[must_use]
pub fn target_named(name: &str) -> Option<Target> {
    StatId::from_name(name)
        .map(Target::Stat)
        .or_else(|| Bucket::from_name(name).map(Target::Bucket))
        .or_else(|| {
            ProfileField::ALL
                .iter()
                .copied()
                .find(|field| field.name() == name)
                .map(Target::Profile)
        })
}

/// The arguments both commands read: the player, the target asked for and the language.
fn read_args<'c>(
    ctx: &'c Ctx<'_>,
    call: &CommandCall<'_>,
    usage: &'static str,
) -> Result<(Subject<'c>, Option<Target>, Lang), CommandError> {
    let args = call.args();
    // The player first: every shard but its own answers `NotFound` before anything else (`Reach::Find`).
    let name = args.required("player").map_err(|_| CommandError::Usage(usage))?;
    let key = find(ctx, name).ok_or(CommandError::NotFound("player"))?;
    let player = ctx.player(key).ok_or(CommandError::NotFound("player"))?;
    let target = match args.get("stat") {
        None => None,
        Some(name) => {
            Some(target_named(name).ok_or(CommandError::Refused("no stat, bucket or profile number has that name"))?)
        }
    };
    let lang = match args.get("lang") {
        None => Lang::Uk,
        Some(code) => Lang::from_code(code).ok_or(CommandError::Usage(usage))?,
    };
    let subject = match args.get("mate") {
        None => Subject::player(player),
        Some(kind) => {
            let kind = if kind == "pet" {
                CompanionKind::Pet
            } else {
                CompanionKind::Partner
            };
            Subject::mate(ctx, player, kind).ok_or(CommandError::NotFound("mate"))?
        }
    };
    Ok((subject, target, lang))
}

/// Whose sheet an answer shows: a player's, or its team pet's or partner's standing on its map (its own sheet, D119).
pub struct Subject<'a> {
    /// The player's name.
    pub name: &'a str,
    /// The player's character.
    pub character: u64,
    /// The sheet.
    pub sheet: &'a StatSheet,
    /// What the sheet's item sources are worn by: the player's inventory, or the partner's places in it.
    pub gear: SubjectGear<'a>,
    /// The companion's kind and monster, for a companion's sheet.
    pub mate: Option<(CompanionKind, ids::MonsterVnum)>,
}

/// The items a subject's item sources name.
pub enum SubjectGear<'a> {
    /// A player's own.
    Player(&'a game_api::items::Inventory),
    /// A companion's (a partner's places in its owner's inventory; nothing for a pet).
    Mate(MateGear<'a>),
}

impl<'a> Subject<'a> {
    /// A player's own sheet.
    #[must_use]
    pub fn player(player: &'a Player) -> Self {
        Self {
            name: &player.name,
            character: player.character().get(),
            sheet: &player.stats.sheet,
            gear: SubjectGear::Player(player.items()),
            mate: None,
        }
    }

    /// The sheet of `player`'s team companion of `kind` when it stands on a map.
    #[must_use]
    pub fn mate(ctx: &'a Ctx<'_>, player: &'a Player, kind: CompanionKind) -> Option<Self> {
        let record = player.companions()?.team(kind)?;
        let sheet = ctx.world().mate_sheet(record.mate()?)?;
        let partner = (kind == CompanionKind::Partner).then(|| (player.items(), record.at().slot));
        Some(Self {
            name: &player.name,
            character: player.character().get(),
            sheet,
            gear: SubjectGear::Mate(MateGear { partner, buffs: None }),
            mate: Some((kind, record.vnum)),
        })
    }

    fn with_gear<T>(&self, f: impl FnOnce(&dyn Gear) -> T) -> T {
        match &self.gear {
            SubjectGear::Player(items) => f(*items),
            SubjectGear::Mate(gear) => f(gear),
        }
    }
}

/// A companion kind's name in the answers.
fn kind_name(kind: CompanionKind) -> &'static str {
    match kind {
        CompanionKind::Pet => "pet",
        CompanionKind::Partner => "partner",
    }
}

/// `stats.get`: the versioned answer (`api.md` §3).
fn get(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let raw = match call.args().get("raw") {
        None | Some("no") => false,
        Some("yes") => true,
        Some(_) => return Err(CommandError::Usage(GET_USAGE)),
    };
    let (subject, target, lang) = read_args(ctx, &call, GET_USAGE)?;
    let view = ctx.view::<Reads>();
    Ok(render(&subject, view, target, lang, raw))
}

/// What one contribution is, in the answer's words.
struct Described<'a> {
    contribution: &'a Contribution,
    text: String,
    ours: bool,
    id: Option<String>,
}

/// The contribution at `index` with its text and ID.
fn describe<'a>(
    sheet: &'a StatSheet,
    index: usize,
    subject: &Subject<'_>,
    view: View<'_, Reads>,
    lang: Lang,
) -> Option<Described<'a>> {
    let contribution = sheet.contributions().get(index)?;
    let explained = explain(contribution, &view, lang);
    Some(Described {
        contribution,
        text: explained.text,
        ours: explained.ours,
        id: subject.with_gear(|gear| contribution_id(contribution, gear, view)),
    })
}

/// A contribution's ID: the BCard's server id (`25.11`), or a shell or cellon line's option (`shell.<name>`,
/// `cellon.<name>`); none for our own numbers.
fn contribution_id(contribution: &Contribution, items: &dyn Gear, view: View<'_, Reads>) -> Option<String> {
    match contribution.text {
        TextRef::BCard { raw, .. } => Some(raw.server_id().to_string()),
        TextRef::Line { .. } => {
            let Source::Item { slot, part, .. } = contribution.source else {
                return None;
            };
            match part {
                ItemPart::Shell { line } => {
                    let (option, _, _) = Gear::shell_line(items, slot, usize::from(line))?;
                    Some(format!("shell.{}", view.shell_option(option)?.option.name()))
                }
                ItemPart::Cellon { line } => {
                    let (option, _) = Gear::cellon_line(items, slot, usize::from(line))?;
                    Some(format!("cellon.{}", view.cellon_option(option)?.option.name()))
                }
                _ => None,
            }
        }
        TextRef::Ours => None,
    }
}

/// Writes a source as its object (`api.md` §3.2).
fn source(json: &mut Json, source: Source) {
    json.object();
    json.field_str("kind", source.kind_name());
    match source {
        Source::Base { class, level } => {
            json.field_str("class", class_name(class)).field_num("level", level);
        }
        Source::Item {
            slot,
            instance,
            vnum,
            part,
        } => {
            json.field_str("slot", slot.name())
                .field_num("vnum", vnum.get())
                .field_num("instance", i64::try_from(instance.get()).unwrap_or(i64::MAX));
            json.field_object("part").field_str("kind", part.name());
            if let Some(line) = part.line() {
                json.field_num("line", line);
            }
            json.end();
        }
        Source::Tattoo {
            index,
            skill,
            level,
            effect,
        } => {
            json.field_num("index", index)
                .field_num("skill", skill.get())
                .field_num("level", level)
                .field_num("effect", effect);
        }
        Source::Passive { skill, effect } => {
            json.field_num("skill", skill.get()).field_num("effect", effect);
        }
        Source::Buff { card, level, effect } => {
            json.field_num("card", card.get())
                .field_num("level", level)
                .field_num("effect", effect);
        }
        Source::Specialist { instance, vnum, part } => {
            json.field_num("vnum", vnum.get())
                .field_num("instance", i64::try_from(instance.get()).unwrap_or(i64::MAX));
            json.field_object("part").field_str("kind", part.name());
            match part {
                SpecialistPart::Effect { index } => {
                    json.field_num("line", index);
                }
                SpecialistPart::Points { kind } => {
                    json.field_str("point_kind", kind.name());
                }
                SpecialistPart::Bonus { kind, level } => {
                    json.field_str("point_kind", kind.name()).field_num("level", level);
                }
                SpecialistPart::Perfection { value } => {
                    json.field_str("value", perfection_name(value));
                }
                SpecialistPart::Definition | SpecialistPart::Level | SpecialistPart::Upgrade => {}
            }
            json.end();
        }
        Source::CompanionBase { vnum, level } => {
            json.field_num("monster", vnum.get()).field_num("level", level);
        }
        _ => {}
    }
    json.end();
}

/// Writes a contribution's source, value, text and ID as members of the open object.
fn contribution(json: &mut Json, described: &Described<'_>) {
    json.key("source");
    source(json, described.contribution.source);
    json.field_num("value", described.contribution.value)
        .field_str("text", &described.text)
        .field_bool("ours", described.ours);
    match &described.id {
        Some(id) => json.field_str("id", id),
        None => json.key("id").null(),
    };
}

/// Writes a condition: its name, its words and the numbers it reads.
fn condition(json: &mut Json, condition: Condition, effect: &effects::Effect) {
    json.field_object("condition")
        .field_str("kind", condition.name())
        .field_str("text", condition.description().trim());
    for (key, arg) in [("first", effect.args.first), ("second", effect.args.second)] {
        if let effects::Arg::Race(race) = arg {
            json.field_num(key, race);
        }
        if let effects::Arg::Threshold(value) | effects::Arg::Level(value) = arg {
            json.field_str(key, &format!("{value:?}"));
        }
    }
    json.end();
}

/// The whole answer of `stats.get`.
#[must_use]
pub fn render(subject: &Subject<'_>, view: View<'_, Reads>, only: Option<Target>, lang: Lang, raw: bool) -> String {
    let sheet = subject.sheet;
    let holder = sheet.holder();
    let count = sheet.contributions().len();
    // Contributions that are not in a total: the entries kept apart, procs, specials, unknowns.
    let mut not_summed = vec![false; count];
    let entries = sheet.conditional().iter().chain(sheet.apart());
    for index in entries
        .map(|entry| entry.contribution)
        .chain(sheet.procs().iter().map(|entry| entry.contribution))
        .chain(sheet.specials().iter().map(|entry| entry.contribution))
        .chain(sheet.unknown().iter().copied())
    {
        if let Some(flag) = not_summed.get_mut(usize::from(index)) {
            *flag = true;
        }
    }
    let wanted = |target: Target| only.is_none_or(|only| only == target);
    let not_summed = &not_summed;
    let summed = |target: Target| {
        (0..count).filter(move |&index| {
            sheet.contributions().get(index).is_some_and(|c| c.target == target)
                && !not_summed.get(index).copied().unwrap_or(true)
        })
    };

    let mut json = Json::new();
    json.object()
        .field_num("schema", SCHEMA)
        .field_str("player", subject.name)
        .field_num("character", i64::try_from(subject.character).unwrap_or(i64::MAX))
        .field_num("content", i64::try_from(view.version().get()).unwrap_or(i64::MAX));
    match subject.mate {
        // A companion's sheet: its kind and monster instead of a class (`api.md` §3).
        Some((kind, vnum)) => json.field_str("mate", kind_name(kind)).field_num("monster", vnum.get()),
        None => json.field_str("class", class_name(holder.class)),
    }
    .field_num("level", holder.level)
    .field_str("lang", lang.code());
    render_window(&mut json, sheet);

    let list = |json: &mut Json, key: &str, name_key: &str, targets: &mut dyn Iterator<Item = (Target, i32, i32)>| {
        json.field_array(key);
        for (target, total, uncapped) in targets {
            if !wanted(target) {
                continue;
            }
            let sources: Vec<usize> = summed(target).collect();
            if !raw && total == 0 && sources.is_empty() && only.is_none() {
                continue;
            }
            json.object().field_str(name_key, target.name());
            match target {
                Target::Stat(stat) => {
                    json.field_str("group", stat.group().name())
                        .field_bool("dormant", stat.dormant());
                }
                Target::Bucket(bucket) => {
                    json.field_str("stage", &format!("{:?}", bucket.stage()));
                }
                _ => {}
            }
            json.field_num("total", total);
            if raw {
                json.field_num("uncapped", uncapped);
            }
            json.field_array("sources");
            for index in sources {
                if let Some(described) = describe(sheet, index, subject, view, lang) {
                    json.object();
                    contribution(json, &described);
                    json.end();
                }
            }
            json.end_array().end();
        }
        json.end_array();
    };
    list(
        &mut json,
        "stats",
        "stat",
        &mut StatId::ALL
            .iter()
            .map(|&stat| (Target::Stat(stat), sheet.total(stat), sheet.raw_total(stat))),
    );
    list(
        &mut json,
        "buckets",
        "bucket",
        &mut Bucket::ALL
            .iter()
            .map(|&bucket| (Target::Bucket(bucket), sheet.bucket(bucket), sheet.raw_bucket(bucket))),
    );
    list(
        &mut json,
        "profile",
        "field",
        &mut ProfileField::ALL.iter().map(|&field| {
            let value = sheet.profile(field);
            (Target::Profile(field), value, value)
        }),
    );

    json.field_array("conditional");
    for entry in sheet.conditional() {
        if !wanted(entry.target) {
            continue;
        }
        if let Some(described) = describe(sheet, usize::from(entry.contribution), subject, view, lang) {
            json.object().field_str("target", entry.target.name());
            condition(&mut json, entry.effect.condition, &entry.effect);
            contribution(&mut json, &described);
            json.end();
        }
    }
    json.end_array();

    json.field_array("apart");
    for entry in sheet.apart() {
        if !wanted(entry.target) {
            continue;
        }
        if let Some(described) = describe(sheet, usize::from(entry.contribution), subject, view, lang) {
            json.object()
                .field_str("target", entry.target.name())
                .field_str("op", entry.op().name())
                .field_str("stacking", entry.effect.stacking.name());
            contribution(&mut json, &described);
            json.end();
        }
    }
    json.end_array();

    let listed = only.is_none();
    json.field_array("procs");
    for entry in sheet.procs().iter().filter(|_| listed) {
        if let Some(described) = describe(sheet, usize::from(entry.contribution), subject, view, lang) {
            json.object()
                .field_num("chance", entry.chance)
                .field_num("amount", entry.amount);
            if let effects::Activation::Trigger(event) = entry.effect.when {
                json.field_str("trigger", event.name());
            }
            if let EffectKind::Proc { action, .. } = entry.effect.what {
                json.field_str("action", &action.to_string());
            }
            // A proc that counts only under a condition says it, as a conditional stat does (council P4B, Y11).
            if entry.effect.condition != Condition::None {
                condition(&mut json, entry.effect.condition, &entry.effect);
            }
            contribution(&mut json, &described);
            json.end();
        }
    }
    json.end_array();

    json.field_array("states");
    for flag in sheet.states().iter().filter(|_| listed) {
        json.str(flag.name());
    }
    json.end_array();

    json.field_array("specials");
    for entry in sheet.specials().iter().filter(|_| listed) {
        if let Some(described) = describe(sheet, usize::from(entry.contribution), subject, view, lang) {
            json.object().field_str("special", entry.special.name());
            contribution(&mut json, &described);
            json.end();
        }
    }
    json.end_array();

    json.field_array("unknown");
    for &index in sheet.unknown().iter().filter(|_| listed) {
        if let Some(described) = describe(sheet, usize::from(index), subject, view, lang) {
            json.object();
            contribution(&mut json, &described);
            json.end();
        }
    }
    json.end_array();
    json.end();
    json.finish()
}

/// Writes the window (`api.md` §3.1).
fn render_window(json: &mut Json, sheet: &StatSheet) {
    let w = window(sheet);
    let attack = |json: &mut Json, key: &str, a: &WindowAttack| {
        json.field_object(key)
            .field_num("kind", a.kind)
            .field_num("min", a.min)
            .field_num("max", a.max)
            .field_num("hit", a.hit)
            .field_num("crit_chance", a.crit_chance)
            .field_num("crit_damage", a.crit_damage)
            .field_num("upgrade", a.upgrade)
            .end();
    };
    json.field_object("window");
    attack(json, "main", &w.main);
    attack(json, "secondary", &w.secondary);
    let [fire, water, light, shadow] = w.resistances;
    json.field_object("defence")
        .field_num("upgrade", w.armor_upgrade)
        .field_num("melee", w.melee_defence)
        .field_num("melee_dodge", w.melee_dodge)
        .field_num("ranged", w.ranged_defence)
        .field_num("ranged_dodge", w.ranged_dodge)
        .field_num("magic", w.magic_defence)
        .field_num("fire", fire)
        .field_num("water", water)
        .field_num("light", light)
        .field_num("shadow", shadow)
        .end();
    json.field_num("hp_max", w.hp_max)
        .field_num("mp_max", w.mp_max)
        .field_num("speed", w.speed);
    match sheet.fairy() {
        Some(fairy) => {
            json.field_object("fairy")
                .field_str("element", &format!("{:?}", fairy.element).to_lowercase())
                .field_num("rate", fairy.rate)
                .end();
        }
        None => {
            json.key("fairy").null();
        }
    }
    // A transformed player's card (D110): the points spent, what `sp_points.*` add, the effective levels and their cap,
    // the free points left.
    match sheet.specialist() {
        Some(card) => {
            json.field_object("specialist")
                .field_num("vnum", card.vnum.get())
                .field_str("element", &format!("{:?}", card.element).to_lowercase())
                .field_num("cap", card.cap)
                .field_num(
                    "free_points",
                    sheet.profile(ProfileField::SpecialistFreePoints)
                        - card.spent.iter().map(|&points| i32::from(points)).sum::<i32>(),
                );
            for (key, values) in [
                ("spent", card.spent.map(i32::from)),
                ("added", card.added),
                ("levels", card.levels.map(i32::from)),
            ] {
                json.field_object(key);
                for (kind, value) in content::PointKind::ALL.into_iter().zip(values) {
                    json.field_num(kind.name(), value);
                }
                json.end();
            }
            json.end();
        }
        None => {
            json.key("specialist").null();
        }
    }
    json.end();
}

/// `stats.show` (`$stats`): chat lines, as a JSON array of strings (the `$` front end shows one per line).
fn show(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let (subject, target, lang) = read_args(ctx, &call, SHOW_USAGE)?;
    let view = ctx.view::<Reads>();
    let lines = chat_lines(&subject, view, target, lang);
    let mut json = Json::new();
    json.array();
    for line in &lines {
        json.str(line);
    }
    json.end_array();
    Ok(json.finish())
}

/// The lines of `$stats` (`api.md` §4): without a target, the window and the non-zero totals by group; with one, its
/// total, one line per source with its text, then its conditional lines. At most [`CHAT_LINES`], the last saying
/// where the rest is.
#[must_use]
pub fn chat_lines(subject: &Subject<'_>, view: View<'_, Reads>, only: Option<Target>, lang: Lang) -> Vec<String> {
    let sheet = subject.sheet;
    let holder = sheet.holder();
    let mut lines = Vec::new();
    match only {
        None => {
            let w = window(sheet);
            // `Hero1 (swordsman 30)`, or `Hero1's partner (monster 1, level 5)`.
            let who = match subject.mate {
                Some((kind, vnum)) => format!(
                    "{}'s {} (monster {}, level {})",
                    subject.name,
                    kind_name(kind),
                    vnum.get(),
                    holder.level
                ),
                None => format!("{} ({} {})", subject.name, class_name(holder.class), holder.level),
            };
            lines.push(format!("{who}: HP {} MP {} speed {}", w.hp_max, w.mp_max, w.speed));
            for (name, a) in [("main", &w.main), ("secondary", &w.secondary)] {
                lines.push(format!(
                    "{name}: {}-{} hit {} crit {}% {}% +{}",
                    a.min, a.max, a.hit, a.crit_chance, a.crit_damage, a.upgrade
                ));
            }
            let [fire, water, light, shadow] = w.resistances;
            lines.push(format!(
                "defence: melee {} ranged {} magic {} dodge {}/{} +{}; resistances {fire}/{water}/{light}/{shadow}",
                w.melee_defence, w.ranged_defence, w.magic_defence, w.melee_dodge, w.ranged_dodge, w.armor_upgrade
            ));
            let mut groups: std::collections::BTreeMap<effects::StatGroup, Vec<String>> = Default::default();
            for &stat in StatId::ALL {
                let total = sheet.total(stat);
                if total != 0 {
                    groups
                        .entry(stat.group())
                        .or_default()
                        .push(format!("{} {total}", stat.name()));
                }
            }
            for (group, totals) in groups {
                lines.push(format!("{}: {}", group.name(), totals.join(", ")));
            }
            let buckets: Vec<String> = Bucket::ALL
                .iter()
                .filter(|&&bucket| sheet.bucket(bucket) != 0)
                .map(|&bucket| format!("{} {}", bucket.name(), sheet.bucket(bucket)))
                .collect();
            if !buckets.is_empty() {
                lines.push(format!("damage: {}", buckets.join(", ")));
            }
            lines.push(format!(
                "conditional {}, apart {}, procs {}, states {}, specials {}, unknown {}",
                sheet.conditional().len(),
                sheet.apart().len(),
                sheet.procs().len(),
                sheet.states().iter().count(),
                sheet.specials().len(),
                sheet.unknown().len()
            ));
        }
        Some(target) => {
            let total = match target {
                Target::Stat(stat) => sheet.total(stat),
                Target::Bucket(bucket) => sheet.bucket(bucket),
                Target::Profile(field) => sheet.profile(field),
                _ => 0,
            };
            lines.push(format!("{} = {total}", target.name()));
            let conditional: Vec<u16> = sheet
                .conditional()
                .iter()
                .filter(|entry| entry.target == target)
                .map(|entry| entry.contribution)
                .collect();
            for (index, c) in sheet.contributions().iter().enumerate() {
                if c.target != target {
                    continue;
                }
                let is_conditional = u16::try_from(index).is_ok_and(|index| conditional.contains(&index));
                let text = explain(c, &view, lang).text;
                let when = if is_conditional {
                    format!(" if {}", c.condition.name())
                } else {
                    String::new()
                };
                lines.push(format!("{:+} {}{when}: {text}", c.value, short_source(c.source)));
            }
        }
    }
    cut_to_chat(&mut lines);
    lines
}

/// Keeps at most [`CHAT_LINES`] lines: past that, the first 19 and a last one saying where the rest is.
pub fn cut_to_chat(lines: &mut Vec<String>) {
    if lines.len() > CHAT_LINES {
        lines.truncate(CHAT_LINES - 1);
        lines.push("... (stats.get has all)".to_owned());
    }
}

/// A source in a few words: `base`, `main_weapon shell 2`, `tattoo 1`.
fn short_source(source: Source) -> String {
    match source {
        Source::Base { .. } => "base".to_owned(),
        Source::Item { slot, part, .. } => match part.line() {
            Some(line) => format!("{} {} {line}", slot.name(), part.name()),
            None => format!("{} {}", slot.name(), part.name()),
        },
        Source::Tattoo { index, .. } => format!("tattoo {index}"),
        Source::Passive { skill, .. } => format!("passive {}", skill.get()),
        Source::Buff { card, .. } => format!("buff {}", card.get()),
        Source::Specialist { part, .. } => specialist_part(part),
        Source::CompanionBase { .. } => "companion".to_owned(),
        _ => "other".to_owned(),
    }
}

/// A part of a transformed player's card in words: `specialist attack`, `specialist attack bonus 30`.
fn specialist_part(part: SpecialistPart) -> String {
    match part {
        SpecialistPart::Points { kind } => format!("specialist {}", kind.name()),
        SpecialistPart::Bonus { kind, level } => format!("specialist {} bonus {level}", kind.name()),
        SpecialistPart::Effect { index } => format!("specialist effect {index}"),
        SpecialistPart::Perfection { value } => format!("specialist perfection {}", perfection_name(value)),
        other => format!("specialist {}", other.name()),
    }
}

/// A perfection value's name (`attack`, ..., `shadow`).
fn perfection_name(value: u8) -> &'static str {
    rules::stats::PERFECTION_VALUES
        .get(usize::from(value))
        .copied()
        .unwrap_or("?")
}

/// The unit of a stat or bucket name: `percent` for percentages and chances (a `pct`, `chance` or `resist` word, an
/// element resistance), else `points`. From the name, as `api.md` §5 says.
#[must_use]
pub fn unit(name: &str) -> &'static str {
    let percent = name
        .split(['.', '_'])
        .any(|word| matches!(word, "pct" | "chance" | "resist" | "resistance" | "factor" | "taken"))
        || name.starts_with("dmg.") && !name.contains(".flat");
    if percent { "percent" } else { "points" }
}

/// `stats.schema`'s answer (`api.md` §5).
#[must_use]
pub fn schema() -> String {
    let mut json = Json::new();
    json.object().field_num("schema", SCHEMA);
    json.field_array("stats");
    for &stat in StatId::ALL {
        json.object()
            .field_str("name", stat.name())
            .field_str("group", stat.group().name())
            .field_str("unit", unit(stat.name()))
            .field_bool("dormant", stat.dormant())
            .field_str("description", stat.description().trim())
            .end();
    }
    json.end_array();
    json.field_array("buckets");
    for &bucket in Bucket::ALL {
        json.object()
            .field_str("name", bucket.name())
            .field_str("stage", &format!("{:?}", bucket.stage()))
            .field_str("unit", unit(bucket.name()))
            .field_str("description", bucket.description().trim())
            .end();
    }
    json.end_array();
    json.field_array("profile");
    for &field in ProfileField::ALL {
        json.str(field.name());
    }
    json.end_array();
    json.field_array("sources");
    for kind in ["base", "item", "tattoo"] {
        json.str(kind);
    }
    json.end_array();
    json.field_array("item_parts");
    for part in [
        ItemPart::Definition,
        ItemPart::Effect { index: 0 },
        ItemPart::Rarity,
        ItemPart::Upgrade,
        ItemPart::Shell { line: 0 },
        ItemPart::Rune { line: 0 },
        ItemPart::Cellon { line: 0 },
        ItemPart::FairyRate,
        ItemPart::Sum,
    ] {
        json.str(part.name());
    }
    json.end_array();
    json.field_array("slots");
    for &slot in EquipSlot::ALL {
        json.str(slot.name());
    }
    json.end_array();
    json.field_array("conditions");
    for &condition in Condition::ALL {
        json.object()
            .field_str("name", condition.name())
            .field_str("description", condition.description().trim())
            .end();
    }
    json.end_array();
    json.field_array("states");
    for &flag in StateFlag::ALL {
        json.str(flag.name());
    }
    json.end_array();
    json.end();
    json.finish()
}

/// The spec the stat and bucket names are checked against.
pub const DOCUMENT: &str = "docs/spec/stats/api.md";

const BEGIN: &str = "<!-- BEGIN GENERATED: stats.schema -->";
const END: &str = "<!-- END GENERATED: stats.schema -->";

/// `document` with its generated part replaced by `generated`; `None` when it has no markers.
#[must_use]
pub fn splice(document: &str, generated: &str) -> Option<String> {
    let start = document.find(BEGIN)? + BEGIN.len();
    let end = document.get(start..)?.find(END)? + start;
    Some(format!(
        "{}\n{}{}",
        document.get(..start)?,
        generated,
        document.get(end..)?
    ))
}

/// The generated part of [`DOCUMENT`]: every stat, bucket and profile number of `stats.schema` with its group or
/// stage, unit, dormant mark and description, so a rename is a visible change of the spec.
#[must_use]
pub fn schema_table() -> String {
    let mut out =
        format!("Schema version {SCHEMA}.\n\n| Stat | Group | Unit | Dormant | Description |\n|---|---|---|---|---|\n");
    for &stat in StatId::ALL {
        out.push_str(&format!(
            "| `{}` | {} | {} | {} | {} |\n",
            stat.name(),
            stat.group().name(),
            unit(stat.name()),
            if stat.dormant() { "yes" } else { "" },
            stat.description().trim()
        ));
    }
    out.push_str("\n| Bucket | Stage | Unit | Description |\n|---|---|---|---|\n");
    for &bucket in Bucket::ALL {
        out.push_str(&format!(
            "| `{}` | {:?} | {} | {} |\n",
            bucket.name(),
            bucket.stage(),
            unit(bucket.name()),
            bucket.description().trim()
        ));
    }
    out.push_str("\n| Profile number |\n|---|\n");
    for &field in ProfileField::ALL {
        out.push_str(&format!("| `{}` |\n", field.name()));
    }
    out
}
