//! Свойства конкретной вещи записываются при покупке или изготовлении.
//! При перекладывании, продаже, кузнечной подгонке и загрузке заново не бросаем.
use crate::pack::{Cell, cell_of, stack_of};
use mod_api::*;
use saga_domain::character::workmanship::Make;

const MODIFIERS: &str = "minecraft:attribute_modifiers";
const CUSTOM: &str = "minecraft:custom_data";

impl crate::play::Engine {
    pub fn workshop_finish(&self, id: &str) -> Option<Make> {
        use saga_domain::character::workmanship;
        workmanship::variant(id, 1)?;
        workmanship::finish(id, (self.roll() * 10.) as u64)
    }
}

pub fn make_id(raw: &Compound) -> u8 {
    let own = raw.get(&"components".into()).and_then(|v| v.get(CUSTOM));
    match own.and_then(|v| v.get("saga_make_id")) {
        Some(Tag::Int(n)) => u8::try_from(*n).unwrap_or_default(),
        _ => 0,
    }
}

fn modifier(make: Make) -> Tag {
    let word = |s: &str| Tag::String(s.into());
    Tag::Compound(Compound::from([
        ("type".into(), word(&format!("minecraft:{}", make.stat))),
        ("id".into(), word(&format!("saga:make_{}", make.slot))),
        ("slot".into(), word(make.slot)),
        ("amount".into(), Tag::Double(make.amount.to_bits())),
        ("operation".into(), word(make.operation())),
    ]))
}

fn append(old: Option<Tag>, make: Make) -> Option<Tag> {
    let mut tag = old.unwrap_or_else(|| Tag::List(Vec::new()));
    let list = match &mut tag {
        Tag::List(entries) => entries,
        Tag::Compound(data) => match data.get_mut(&"modifiers".into())? {
            Tag::List(entries) => entries,
            _ => return None,
        },
        _ => return None,
    };
    list.push(modifier(make));
    Some(tag)
}

pub fn finish(host: &dyn ServerHost, base: Cell, make: Option<Make>) -> Option<Cell> {
    let Some(make) = make else { return Some(base) };
    let mut stack = stack_of(host, &base.raw, 1)?;
    let modifiers = append(crate::bag::part(host, &stack, MODIFIERS), make)?;
    let mut data = match crate::bag::part(host, &stack, CUSTOM) {
        Some(Tag::Compound(data)) => data,
        None => Compound::new(),
        _ => return None,
    };
    data.insert("saga_make".into(), Tag::String(make.name.into()));
    data.insert("saga_make_id".into(), Tag::Int(i32::from(make.id)));
    stack.apply_components(&Compound::from([(MODIFIERS.into(), modifiers), (CUSTOM.into(), Tag::Compound(data))])).ok()?;
    Some(Cell { count: base.count, ..cell_of(host, &stack)? })
}

#[test]
fn original_grip_and_damage_remain_on_the_item() {
    let make = saga_domain::character::workmanship::variant("common:dagger", 2).unwrap();
    let old = Tag::Compound(Compound::from([("amount".into(), Tag::Double(2f64.to_bits()))]));
    let Some(Tag::List(list)) = append(Some(Tag::List(vec![old.clone()])), make) else { panic!() };
    assert_eq!(list, [old, modifier(make)]);
    let id = Compound::from([("saga_make_id".into(), Tag::Int(2))]);
    let raw = Compound::from([("components".into(), Tag::Compound(Compound::from([(CUSTOM.into(), Tag::Compound(id))])))]);
    assert_eq!(make_id(&raw), 2);
    assert_eq!(make_id(&Compound::new()), 0);
}
