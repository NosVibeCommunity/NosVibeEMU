//! Specialist card rules that more than one system applies (`docs/spec/specialists/transformation.md` §2).

use content::Element;

/// Whether a fairy of `fairy` fits a card of `card` (D113): a neutral card takes any fairy; a card of an element takes a
/// fairy of that element or of one of `also` (the card's `specialist.fairy_elements`, content: the reference server's
/// one exception), or no fairy at all (`None`).
///
/// Source: reference server, the transform handler and the equip handler (`specialist element ≠ 0 && fairy element ≠
/// specialist element` refuses, unless the card is its "renegade" exception).
#[must_use]
pub fn fairy_fits(card: Element, fairy: Option<Element>, also: &[Element]) -> bool {
    match fairy {
        None => true,
        Some(fairy) => card == Element::Neutral || fairy == card || also.contains(&fairy),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_card_of_an_element_takes_its_fairy_none_or_a_listed_one() {
        assert!(fairy_fits(Element::Fire, None, &[]));
        assert!(fairy_fits(Element::Fire, Some(Element::Fire), &[]));
        assert!(!fairy_fits(Element::Fire, Some(Element::Water), &[]));
        assert!(fairy_fits(Element::Fire, Some(Element::Water), &[Element::Water]));
        assert!(fairy_fits(Element::Neutral, Some(Element::Shadow), &[]));
    }
}
