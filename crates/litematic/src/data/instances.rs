use super::*;
use blockscope_nbt::EntityInstance;

#[allow(clippy::too_many_arguments)]
pub(super) fn parse(
    version: i32,
    mut list: NbtList,
    instances: &mut Vec<EntityInstance>,
    size: [i32; 3],
    abs: [u32; 3],
    limit: i64,
    name: &str,
    diagnostics: &mut Vec<Diagnostic>,
) -> Vec<Entity> {
    let mut entities = Vec::with_capacity(list.values.len());
    let mut ids = vec![None; list.values.len()];
    let mut index = 0;
    instances.retain_mut(|instance| {
        let source = index;
        index += 1;
        let slot = instance.template() as usize;
        let raw = instance.position;
        if !instance.use_template_position() {
            let Some(pos) = normalize_entity_position(instance.position, size, abs, limit) else {
                invalid_entity(
                    name,
                    source,
                    "has a non-finite or out-of-range Pos",
                    diagnostics,
                );
                return false;
            };
            instance.position = pos;
        }
        let id = *ids[slot].get_or_insert_with(|| {
            let mut value = std::mem::replace(&mut list.values[slot], NbtValue::Byte(0));
            // The first saved position may have been rejected. Validate the
            // template with the first accepted placement instead.
            if !instance.use_template_position()
                && let NbtValue::Compound(data) = &mut value
            {
                data.insert(
                    "Pos".into(),
                    NbtValue::List(NbtList::new(
                        blockscope_nbt::NbtTagType::Double,
                        raw.map(NbtValue::Double).into(),
                    )),
                );
            }
            parse_entity(version, value, size, abs, limit, name, source, diagnostics).map(
                |entity| {
                    let id = entities.len();
                    entities.push(entity);
                    id
                },
            )
        });
        let Some(id) = id else { return false };
        if instance.use_template_position() {
            instance.position = entities[id].local_pos;
        }
        instance.set_template(id as u32);
        true
    });
    entities
}
