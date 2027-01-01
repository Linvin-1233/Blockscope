use super::*;
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EntityInstance {
    template_flags: u32,
    pub position: [f64; 3],
    scale: [f32; 3],
}

// The 1 GiB instance limit leaves both high index bits free. Store the
// optional fields' presence here to keep each placement at 40 bytes.
impl EntityInstance {
    const TEMPLATE_POSITION: u32 = 1 << 31;
    const HAS_SCALE: u32 = 1 << 30;
    const INDEX: u32 = Self::HAS_SCALE - 1;

    pub fn template(&self) -> u32 {
        self.template_flags & Self::INDEX
    }

    pub fn set_template(&mut self, index: u32) {
        assert!(index <= Self::INDEX);
        self.template_flags = (self.template_flags & !Self::INDEX) | index;
    }

    pub fn use_template_position(&self) -> bool {
        self.template_flags & Self::TEMPLATE_POSITION != 0
    }

    pub fn scale(&self) -> Option<[f32; 3]> {
        (self.template_flags & Self::HAS_SCALE != 0).then_some(self.scale)
    }
}

// Consecutive placements often have the same leading fields. Never retain
// references into the input window across a refill.
#[derive(Default)]
struct Prefix {
    bytes: usize,
    tags: usize,
    display: bool,
    placement: [Option<NumericField>; 2],
}

// Only fixed-width numeric payloads may vary after the validated header.
// List depth and decoder limits are invariant for all records in this list.
struct NumericField {
    // Pos: tag + name + list element type + count. UUID: tag + name + count.
    header: [u8; 11],
    tags: usize,
    position: bool,
}

impl NumericField {
    fn len(&self) -> usize {
        self.header.len() + if self.position { 24 } else { 16 }
    }
}

fn coordinates(bytes: &[u8]) -> [f64; 3] {
    std::array::from_fn(|i| {
        let start = i * 8;
        f64::from_be_bytes(bytes[start..start + 8].try_into().unwrap())
    })
}

impl Decoder<'_> {
    fn instance_key(
        &mut self,
        depth: usize,
        key: &mut Vec<u8>,
        prefix: &mut Prefix,
        scale: &mut Option<[f32; 3]>,
        filter: impl NbtFilter,
    ) -> Option<[f64; 3]> {
        let mut position = None;
        let mut scale_start = None;
        if !self.data.current.starts_with(&key[..prefix.bytes]) {
            *prefix = Prefix::default();
        }
        // Same list depth, limits and path filter. Charge the validated
        // prefix again, including the enclosing compound's tag.
        self.check_tags(depth, prefix.tags.max(1)).ok()?;
        self.pos = prefix.bytes;
        key.truncate(prefix.bytes);
        let mut display = prefix.display;
        for field in prefix.placement.iter().flatten() {
            if !self.data.current[self.pos..].starts_with(&field.header) {
                break;
            }
            self.check_tags(depth, field.tags).ok()?;
            let bytes = self.data.current.get(self.pos..self.pos + field.len())?;
            if field.position {
                position = Some(coordinates(&bytes[field.header.len()..]));
            }
            self.pos += field.len();
        }
        let mut learn = prefix.placement[0].is_none();
        loop {
            let start = self.pos;
            let tag = self.read_tag_type().ok()?;
            if tag == NbtTagType::End {
                if display && let Some(start) = scale_start {
                    let bytes: &[u8] = &key[start..start + 12];
                    let factors: [f32; 3] = std::array::from_fn(|i| {
                        f32::from_be_bytes(bytes[i * 4..i * 4 + 4].try_into().unwrap())
                    });
                    if factors.iter().all(|v| v.is_finite()) {
                        *scale = Some(factors);
                        key[start..start + 12].fill(0);
                    }
                }
                // Non-finite wrapper positions can fall back to nested data.
                return position.filter(|p: &[f64; 3]| p.iter().all(|v| v.is_finite()));
            }
            let len = self.string_len().ok()?;
            let name = std::str::from_utf8(self.read_exact(len).ok()?).ok()?;
            let pos = name == "Pos";
            let uuid = name == "UUID";
            let id = name == "id";
            let transform = name == "transformation";
            let child = filter.instance_field(name);
            let payload = self.pos;
            if pos || uuid {
                // Only an unmodified prefix can be compared to the wire.
                // No dropped fields, position or normalized scale may precede it.
                if prefix.bytes == 0
                    && start == key.len()
                    && start != 0
                    && scale_start.is_none()
                    && position.is_none()
                {
                    *prefix = Prefix {
                        bytes: start,
                        tags: self.tag_count,
                        display,
                        placement: Default::default(),
                    };
                    learn = true;
                }
                let previous = self.tag_count;
                self.skip_payload(tag, depth + 1).ok()?;
                if learn
                    && prefix.bytes != 0
                    && let Some(slot) = prefix.placement.iter_mut().find(|f| f.is_none())
                    && ((pos
                        && position.is_none()
                        && tag == NbtTagType::List
                        && self.pos - payload == 29
                        && self.data.current[payload..].starts_with(&[6, 0, 0, 0, 3]))
                        || (uuid && tag == NbtTagType::IntArray && self.pos - payload == 20))
                {
                    *slot = Some(NumericField {
                        header: self.data.current[start..start + 11].try_into().unwrap(),
                        tags: self.tag_count - previous,
                        position: pos,
                    });
                } else {
                    learn = false;
                }
            } else {
                learn = false;
                // Entity selection depends only on the field path. Apply the
                // same projection to the key, including nested item stacks.
                let Some(child) = child else {
                    self.skip_payload(tag, depth + 1).ok()?;
                    continue;
                };
                let offset = self.key_payload(tag, depth + 1, child, key, start).ok()?;
                if transform {
                    scale_start = offset;
                }
            }
            let bytes = &self.data.current[payload..self.pos];
            if id {
                display = tag == NbtTagType::String && bytes.ends_with(b"_display");
            }
            if pos {
                if position.is_some()
                    || tag != NbtTagType::List
                    || !bytes.starts_with(&[6, 0, 0, 0, 3])
                {
                    return None;
                }
                position = Some(coordinates(&bytes[5..]));
            } else if uuid && (tag != NbtTagType::IntArray || bytes.len() != 20) {
                key.extend_from_slice(&self.data.current[start..self.pos]);
            }
        }
    }

    fn key_payload(
        &mut self,
        tag: NbtTagType,
        depth: usize,
        filter: impl NbtFilter,
        key: &mut Vec<u8>,
        start: usize,
    ) -> Result<Option<usize>, NbtError> {
        if tag == NbtTagType::List
            && matches!(
                self.data
                    .current
                    .get(self.pos)
                    .copied()
                    .and_then(NbtTagType::from_u8),
                Some(NbtTagType::Compound | NbtTagType::List)
            )
        {
            self.check_tags(depth, 1)?;
            let (element, len) = self.list_header()?;
            key.extend_from_slice(&self.data.current[start..self.pos]);
            for _ in 0..len {
                self.key_payload(element, depth + 1, filter, key, self.pos)?;
            }
            return Ok(None);
        }
        if tag != NbtTagType::Compound {
            self.skip_payload(tag, depth)?;
            key.extend_from_slice(&self.data.current[start..self.pos]);
            return Ok(None);
        }
        self.check_tags(depth, 1)?;
        key.extend_from_slice(&self.data.current[start..self.pos]);
        let mut offset = None;
        loop {
            let start = self.pos;
            let tag = self.read_tag_type()?;
            if tag == NbtTagType::End {
                key.push(0);
                return Ok(offset);
            }
            let len = self.string_len()?;
            let bytes = self.read_exact(len)?;
            let name = match std::str::from_utf8(bytes) {
                Ok(name) => Cow::Borrowed(name),
                Err(_) => java_utf8(bytes, start + 1, true)?,
            };
            let scale = name == "scale";
            let Some(child) = filter.instance_field(&name) else {
                self.skip_payload(tag, depth + 1)?;
                continue;
            };
            let payload = key.len() + (self.pos - start);
            self.key_payload(tag, depth + 1, child, key, start)?;
            if scale {
                offset = (tag == NbtTagType::List && key[payload..].starts_with(&[5, 0, 0, 0, 3]))
                    .then_some(payload + 5);
            }
        }
    }

    pub(super) fn read_instances(
        &mut self,
        depth: usize,
        len: usize,
        filter: impl NbtFilter,
    ) -> Result<NbtValue, NbtError> {
        let mut values = Vec::new();
        let mut instances = Vec::new();
        let mut templates = HashMap::<Vec<u8>, u32>::new();
        let mut suffixes = HashMap::<Vec<u8>, u32>::new();
        let mut common = Vec::new();
        let mut key = Vec::new();
        let mut prefix = Prefix::default();
        let before = self.total_bytes;
        for i in 0..len {
            if instances.len() == instances.capacity() {
                let count = (len - i).min(65536);
                self.add_allocation(count * size_of::<EntityInstance>(), self.pos)?;
                instances.reserve_exact(count);
            }
            // Probe only a borrowed window. Large or unusual compounds and
            // decoding errors go through the full decoder at the original offset.
            let available = self.data.ensure(self.pos, 4096)?;
            let start = self.pos - self.data.base;
            let window = &self.data.current[start..start + available.min(4096)];
            let mut scale = None;
            let (position, tags, bytes) = {
                let mut probe = Decoder::with_input(Input::borrowed(window), self.limits);
                (
                    probe.instance_key(depth, &mut key, &mut prefix, &mut scale, filter),
                    probe.tag_count,
                    probe.pos,
                )
            };
            // Factor the first model's validated leading fields out of
            // subsequent dictionary hashes. Charge the original key length.
            if i == 0 && position.is_some() {
                common.extend_from_slice(&key[..prefix.bytes]);
            }
            let (table, lookup) = if let Some(rest) = key.strip_prefix(common.as_slice()) {
                (&mut suffixes, rest)
            } else {
                (&mut templates, key.as_slice())
            };
            let template = if position.is_some()
                && let Some(&id) = table.get(lookup)
            {
                self.check_tags(depth, tags)?;
                self.pos += bytes;
                id
            } else {
                let id = values.len() as u32;
                if values.len() == values.capacity() {
                    let count = values.len().max(1).min(len - values.len());
                    self.add_allocation(count * size_of::<NbtValue>(), self.pos)?;
                    values.reserve_exact(count);
                }
                values.push(self.read_payload(NbtTagType::Compound, depth, filter)?);
                if position.is_some() {
                    self.add_allocation(key.len() + 48, self.pos)?;
                    table.insert(lookup.to_vec(), id);
                }
                id
            };
            let mut template_flags = template;
            if position.is_none() {
                template_flags |= EntityInstance::TEMPLATE_POSITION;
            }
            if scale.is_some() {
                template_flags |= EntityInstance::HAS_SCALE;
            }
            instances.push(EntityInstance {
                template_flags,
                position: position.unwrap_or_default(),
                scale: scale.unwrap_or_default(),
            });
            // The trusted CLI relaxes wire limits. Keep a separate aggregate
            // budget for retained placements, fallback trees and dictionary keys.
            if self.instance_bytes + (self.total_bytes - before) > 1 << 30 {
                return Err(limit_error(self.pos, "retained entity data exceeds 1 GiB"));
            }
        }
        self.instance_bytes += self.total_bytes - before;
        filter.instances(instances);
        Ok(NbtValue::List(NbtList::new(NbtTagType::Compound, values)))
    }
}
