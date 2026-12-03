//! The dialog texts with their placeholders.

use lobby::Texts;

#[test]
fn one_minute_has_its_own_text_and_more_fill_in_the_number() {
    let texts = Texts::default();
    assert_eq!(texts.cooldown(1), texts.cooldown_minute);
    assert_eq!(texts.cooldown(20), "You can create a new character in 20 minutes.");
    assert_eq!(texts.forbidden("admin"), "This name contains a forbidden word: admin");
}
