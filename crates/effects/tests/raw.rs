//! Server ids, stored values and their scaling (catalogue §0).

use effects::{BCardId, Scale, ServerId, Sign, Value};

/// The client's table: types 1–131 with five sub-types, 85 with six, 132 with one: 657 sub-types, 1,314 server ids.
#[test]
fn the_clients_table_has_657_sub_types() {
    assert_eq!(BCardId::all().count(), 657);
    assert_eq!(ServerId::all().count(), 1314);
    assert!(BCardId::new(85, 6).is_some());
    assert!(BCardId::new(84, 6).is_none());
    assert!(BCardId::new(132, 1).is_some());
    assert!(BCardId::new(132, 2).is_none());
    assert!(BCardId::new(0, 1).is_none());
    assert!(BCardId::new(133, 1).is_none());
    assert!(BCardId::new(3, 0).is_none());
}

#[test]
fn positions_read_back() {
    for (index, id) in ServerId::all().enumerate() {
        assert_eq!(id.index(), index);
        assert_eq!(ServerId::from_index(index), Some(id));
    }
    assert_eq!(ServerId::from_index(ServerId::COUNT), None);
}

/// Server ids are written `type.n1` / `type.n2`; the stored first value's sign picks one.
#[test]
fn server_ids_print_as_the_catalogue_writes_them() {
    let bcard = BCardId::new(25, 1).expect("25.1 exists");
    assert_eq!(ServerId::new(bcard, Sign::of(80)).to_string(), "25.11");
    assert_eq!(ServerId::new(bcard, Sign::of(-80)).to_string(), "25.12");
    assert_eq!(ServerId::new(bcard, Sign::of(0)).sign(), Sign::X1);
}

/// Source: reference server loaders: value `|floor(stored / 4)|`, the remainder with the stored sign is the scale
/// (−1 and −3 read as level, −2 as level ÷).
#[test]
fn stored_values_split_into_value_and_scale() {
    assert_eq!(Scale::split_stored(80), Some((20, Scale::Flat)));
    assert_eq!(Scale::split_stored(81), Some((20, Scale::Level)));
    assert_eq!(Scale::split_stored(82), Some((20, Scale::LevelDiv)));
    assert_eq!(Scale::split_stored(83), None);
    assert_eq!(Scale::split_stored(-80), Some((-20, Scale::Flat)));
    // floor(-81 / 4) = -21; -81 % 4 = -1.
    assert_eq!(Scale::split_stored(-81), Some((-21, Scale::Level)));
    assert_eq!(Scale::split_stored(-82), Some((-21, Scale::LevelDiv)));
    assert_eq!(Scale::split_stored(-83), Some((-21, Scale::Level)));
    assert_eq!(Scale::split_stored(-1), Some((-1, Scale::Level)));
    assert_eq!(Scale::split_stored(0), Some((0, Scale::Flat)));
}

/// Source: reference server, `FirstDataValue`: level × value, level ÷ value (0 for 0).
#[test]
fn values_resolve_with_the_level() {
    assert_eq!(Value::Flat(7).resolve(99), 7);
    assert_eq!(Value::PerLevel(8).resolve(10), 80);
    assert_eq!(Value::PerLevel(-8).resolve(10), -80);
    assert_eq!(Value::LevelDiv(3).resolve(10), 3);
    assert_eq!(Value::LevelDiv(-3).resolve(10), -3);
    assert_eq!(Value::LevelDiv(0).resolve(10), 0);
    assert_eq!(Value::PerLevel(i32::MAX).resolve(2), i32::MAX);
}
