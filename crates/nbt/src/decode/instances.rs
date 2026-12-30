use super::*;
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EntityInstance {
    pub template: u32,
    pub position: [f64; 3],
    pub use_template_position: bool,
    pub scale: Option<[f32; 3]>,
}

impl Decoder<'_> {
    fn instance_key(
        &mut self,
        depth: usize,
        key: &mut Vec<u8>,
        scale: &mut Option<[f32; 3]>,
    ) -> Option<[f64; 3]> {
        self.check_tags(depth, 1).ok()?;
        let mut position = None;
        let mut display = false;
        let mut scale_start = None;
        key.clear();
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
                return position;
            }
            let len = self.string_len().ok()?;
            let name = std::str::from_utf8(self.read_exact(len).ok()?).ok()?;
            let pos = name == "Pos";
            let uuid = name == "UUID";
            let id = name == "id";
            let transform = name == "transformation";
            let payload = self.pos;
            if transform && tag == NbtTagType::Compound {
                scale_start = self
                    .scale_offset(depth + 1)
                    .ok()?
                    .map(|p| key.len() + p - start);
            } else {
                if transform {
                    scale_start = None;
                }
                self.skip_payload(tag, depth + 1).ok()?;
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
                position = Some(std::array::from_fn(|i| {
                    let start = 5 + i * 8;
                    f64::from_be_bytes(bytes[start..start + 8].try_into().unwrap())
                }));
            } else if !uuid || tag != NbtTagType::IntArray || bytes.len() != 20 {
                key.extend_from_slice(&self.data.current[start..self.pos]);
            }
        }
    }

    fn scale_offset(&mut self, depth: usize) -> Result<Option<usize>, NbtError> {
        self.check_tags(depth, 1)?;
        let mut offset = None;
        loop {
            let tag = self.read_tag_type()?;
            if tag == NbtTagType::End {
                return Ok(offset);
            }
            let len = self.string_len()?;
            let scale = std::str::from_utf8(self.read_exact(len)?) == Ok("scale");
            let start = self.pos;
            self.skip_payload(tag, depth + 1)?;
            if scale {
                offset = (tag == NbtTagType::List
                    && self.data.current[start..self.pos].starts_with(&[5, 0, 0, 0, 3]))
                .then_some(start + 5);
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
        let mut key = Vec::new();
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
                    probe.instance_key(depth, &mut key, &mut scale),
                    probe.tag_count,
                    probe.pos,
                )
            };
            let template = if position.is_some()
                && let Some(&id) = templates.get(&key)
            {
                self.check_tags(depth, tags)?;
                self.pos += bytes;
                id
            } else {
                let id = values.len() as u32;
                self.add_allocation(size_of::<NbtValue>(), self.pos)?;
                values.push(self.read_payload(NbtTagType::Compound, depth, filter)?);
                if position.is_some() {
                    self.add_allocation(key.len() + 48, self.pos)?;
                    templates.insert(key.clone(), id);
                }
                id
            };
            instances.push(EntityInstance {
                template,
                position: position.unwrap_or_default(),
                use_template_position: position.is_none(),
                scale,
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
