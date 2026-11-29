use blockscope_nbt::{NbtCompound, NbtValue};
use serde::{Deserialize, Deserializer};
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
enum PathSegment {
    Key(String),
    Index(usize),
}

/// A path into entity NBT: `Key`, `Key.Sub`, or `Key[0].Sub`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NbtPath {
    segments: Vec<PathSegment>,
}

impl NbtPath {
    pub fn parse(raw: &str) -> Result<Self, String> {
        if raw.is_empty() {
            return Err("NBT path must not be empty".to_string());
        }

        let mut segments = Vec::new();
        for part in raw.split('.') {
            if part.is_empty() {
                return Err(format!("NBT path '{raw}' contains an empty segment"));
            }

            let (key, index) = match part.find('[') {
                Some(open) => {
                    if !part.ends_with(']') {
                        return Err(format!("NBT path segment '{part}' is missing ']'"));
                    }
                    let key = &part[..open];
                    let index = &part[open + 1..part.len() - 1];
                    if key.is_empty() {
                        return Err(format!("NBT path segment '{part}' has an empty key"));
                    }
                    if index.is_empty() || index.contains(['[', ']']) {
                        return Err(format!("NBT path segment '{part}' has an invalid index"));
                    }
                    let index = index.parse::<usize>().map_err(|_| {
                        format!("NBT path segment '{part}' has a non-numeric index")
                    })?;
                    (key, Some(index))
                }
                None => (part, None),
            };

            if key.contains(['[', ']']) {
                return Err(format!("NBT path segment '{part}' has an invalid key"));
            }

            segments.push(PathSegment::Key(key.to_string()));
            if let Some(index) = index {
                segments.push(PathSegment::Index(index));
            }
        }

        Ok(Self { segments })
    }

    pub fn get<'a>(&self, compound: &'a NbtCompound) -> Option<&'a NbtValue> {
        let mut segments = self.segments.iter();
        let key = match segments.next()? {
            PathSegment::Key(key) => key,
            PathSegment::Index(_) => return None,
        };

        let mut current = compound.get(key)?;
        for segment in segments {
            current = match segment {
                PathSegment::Key(key) => match current {
                    NbtValue::Compound(compound) => compound.get(key)?,
                    _ => return None,
                },
                PathSegment::Index(index) => match current {
                    NbtValue::List(list) => list.values.get(*index)?,
                    _ => return None,
                },
            };
        }

        Some(current)
    }
}

impl fmt::Display for NbtPath {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, segment) in self.segments.iter().enumerate() {
            match segment {
                PathSegment::Key(key) => {
                    if index > 0 {
                        formatter.write_str(".")?;
                    }
                    formatter.write_str(key)?;
                }
                PathSegment::Index(index) => write!(formatter, "[{index}]")?,
            }
        }
        Ok(())
    }
}

impl<'de> Deserialize<'de> for NbtPath {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        Self::parse(&raw).map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use blockscope_nbt::{NbtList, NbtTagType};

    fn sample() -> NbtCompound {
        let mut pose = NbtCompound::default();
        pose.insert(
            "Head".to_string(),
            NbtValue::List(NbtList::new(
                NbtTagType::Float,
                vec![
                    NbtValue::Float(10.0),
                    NbtValue::Float(20.0),
                    NbtValue::Float(30.0),
                ],
            )),
        );

        let mut hand = NbtCompound::default();
        hand.insert(
            "id".to_string(),
            NbtValue::String("minecraft:stone".to_string()),
        );

        let mut root = NbtCompound::default();
        root.insert("Pose".to_string(), NbtValue::Compound(pose));
        root.insert(
            "HandItems".to_string(),
            NbtValue::List(NbtList::new(
                NbtTagType::Compound,
                vec![NbtValue::Compound(hand)],
            )),
        );
        root
    }

    #[test]
    fn resolves_compound_and_list_paths() {
        let root = sample();

        assert_eq!(
            NbtPath::parse("Pose.Head[1]").unwrap().get(&root),
            Some(&NbtValue::Float(20.0))
        );
        assert_eq!(
            NbtPath::parse("HandItems[0].id").unwrap().get(&root),
            Some(&NbtValue::String("minecraft:stone".to_string()))
        );
    }

    #[test]
    fn displays_the_original_path_shape() {
        for raw in ["Variant", "Pose.Head[1]", "HandItems[0].id"] {
            assert_eq!(NbtPath::parse(raw).unwrap().to_string(), raw);
        }
    }

    #[test]
    fn missing_paths_return_none() {
        let root = sample();

        assert!(NbtPath::parse("Pose.Missing").unwrap().get(&root).is_none());
        assert!(NbtPath::parse("HandItems[1]").unwrap().get(&root).is_none());
        assert!(NbtPath::parse("Missing[0]").unwrap().get(&root).is_none());
        assert!(NbtPath::parse("Pose.Head[3]").unwrap().get(&root).is_none());
    }

    #[test]
    fn rejects_malformed_paths() {
        for raw in [
            "", ".Pose", "Pose.", "Pose[", "Pose[]", "Pose[x]", "Pose[0]x", "[0]",
        ] {
            assert!(NbtPath::parse(raw).is_err(), "expected '{raw}' to fail");
        }
    }
}
