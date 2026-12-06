//! The times of transforming and of the point drain (`docs/spec/specialists/transformation.md` §2, `points.md` §2).
//!
//! Each value is the reference server's; the content's `specialists.toml` (`Specialists` kind, task 6.1) takes them
//! over when it lands (owner question 3: the cooldown as content).

/// How long the bar runs before `sl 1` transforms.
///
/// Source: reference server, the delayed action "wear specialist" (2 s).
pub const BAR_MS: u64 = 2_000;

/// How long after turning back before the card may be used again.
///
/// Source: reference server, the untransform handler (`SpCooldownEnd = now + 10 s`; owner question 3).
pub const COOLDOWN_MS: u64 = 10_000;

/// How long after a skill before `sl 0` may start the bar or `sl 1` transform.
///
/// Source: reference server, the transform packet handler (`LastSkillUse + 2 s >= now` refuses silently).
pub const AFTER_SKILL_TO_TRANSFORM_MS: u64 = 2_000;

/// How long after a skill before `sl 0` may turn back.
///
/// Source: reference server, the transform packet handler (`LastSkillUse + 3 s > now` refuses silently).
pub const AFTER_SKILL_TO_TURN_BACK_MS: u64 = 3_000;

/// How long the drain runs after the last skill.
///
/// Source: reference server, the drain (`LastSkillUse + 15 s <= now` stops it).
pub const DRAIN_WINDOW_MS: u64 = 15_000;

/// The drain's period.
///
/// Source: reference server, the drain (one removal per second).
pub const DRAIN_PERIOD_MS: u64 = 1_000;

/// Every how many drain ticks `sp` is sent while draining.
///
/// Source: reference server, the drain (`sp` every 5 s while it runs).
pub const SP_EVERY_TICKS: u8 = 5;

/// The client's effect played on a player that transforms.
///
/// Source: reference server, the transform handler (effect "transform", 196).
pub const TRANSFORM_EFFECT: u32 = 196;
