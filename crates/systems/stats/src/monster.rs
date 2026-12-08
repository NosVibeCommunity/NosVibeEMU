//! `monster.inspect`: a monster's or NPC's data as the content holds it, its effects decoded (plan, "GM commands").

use crate::Reads;
use crate::json::Json;
use content::{Lang, View};
use game_api::{
    Access, ChatForm, CommandCall, CommandError, CommandSpec, Ctx, Param, ParamKind, Reach, Registrar, Role,
};
use ids::{MonsterVnum, TextKey, TextTable};

const USAGE: &str = "monster.inspect <vnum>";

/// Registers `monster.inspect`.
pub fn register(r: &mut Registrar<'_>) {
    r.command(CommandSpec {
        name: "monster.inspect",
        aliases: &[],
        summary: "A monster's or NPC's data: level, race, element, resistances, HP and MP, experience, attack and \
                  defence, skills, AI settings and every effect slot with what it decodes to.",
        params: const { &[Param::required("vnum", ParamKind::Integer, "the monster's number")] },
        access: Access {
            role: Role::GameMaster,
            changes_state: false,
        },
        reach: Reach::Find,
        chat: ChatForm::Generic,
        handler: inspect,
    });
}

fn inspect(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let vnum = call
        .args()
        .required_number::<u32>("vnum")
        .map_err(|_| CommandError::Usage(USAGE))?;
    let view = ctx.view::<Reads>();
    render(view, MonsterVnum::new(vnum)).ok_or(CommandError::Refused("no monster has that number"))
}

/// The answer for one monster; `None` when the content has none of that number.
#[must_use]
pub fn render(view: View<'_, Reads>, vnum: MonsterVnum) -> Option<String> {
    let monster = view.monster(vnum)?;
    let name = view
        .text(Lang::Uk, TextKey::new(TextTable::Monster, monster.name))
        .unwrap_or("");
    let mut json = Json::new();
    json.object()
        .field_num("vnum", monster.id.get())
        .field_str("name", name)
        .field_num("level", monster.level)
        .field_num("race", monster.race.race)
        .field_num("sub_race", monster.race.sub)
        .field_str("element", &format!("{:?}", monster.element))
        .field_str("resistances", &format!("{:?}", monster.resistances))
        .field_num("hp", monster.hp)
        .field_num("mp", monster.mp)
        .field_num("xp", monster.xp)
        .field_num("job_xp", monster.job_xp)
        .field_num("speed", monster.speed)
        .field_str("attack", &format!("{:?}", monster.attack))
        .field_str("defence", &format!("{:?}", monster.defence));
    json.field_array("skills");
    for skill in &monster.skills {
        json.object()
            .field_num("skill", skill.skill.get())
            .field_num("chance", skill.chance)
            .end();
    }
    json.end_array();
    json.field_array("effects");
    for effect in &monster.effects {
        let raw = effect.effect.raw;
        json.object()
            .field_num("row", effect.row)
            .field_num("slot", effect.slot)
            .field_str("bcard", &raw.id.to_string())
            .field_str("server_id", &raw.server_id().to_string())
            .field_num("first", raw.first)
            .field_num("second", raw.second)
            .field_num("cast", effect.effect.cast)
            .field_str("status", effect.effect.decoded.status().name());
        json.field_array("decoded");
        for decoded in effect.effect.decoded.effects() {
            json.str(&format!("{decoded:?}"));
        }
        json.end_array().end();
    }
    json.end_array();
    json.field_array("ai");
    for (key, value) in &monster.ai {
        json.object().field_str("name", key).field_num("value", *value).end();
    }
    json.end_array().end();
    Some(json.finish())
}
