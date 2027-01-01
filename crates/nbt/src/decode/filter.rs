use super::{EntityInstance, NbtCompound, NbtTagType};

/// Select fields of a compound. List elements inherit the list's selection.
/// Returning `None` validates and consumes the entire field without storing it.
pub trait NbtFilter: Copy {
    fn field(&mut self, parent: &NbtCompound, name: &str, offset: usize) -> Option<Self>;

    /// Allow compact runs in string lists. Read them with `NbtList::elements`.
    fn share_strings(self) -> bool {
        false
    }

    /// Skip a field of a known type while still validating the payload.
    fn skip_value(self, _tag: NbtTagType) -> bool {
        false
    }

    /// Inspect a list header. Return true to validate the elements and
    /// retain only an empty list.
    fn skip_list(self, _element: NbtTagType, _len: usize) -> bool {
        false
    }

    /// Render-only projection of positioned compounds. Entity field selection
    /// must depend only on the path: key probes have no materialized parent.
    fn instance_entities(self) -> bool {
        false
    }
    fn instances(self, _instances: Vec<EntityInstance>) {}

    fn instance_field(mut self, name: &str) -> Option<Self> {
        self.field(&NbtCompound::default(), name, 0)
    }

    /// Only arrays large enough for repetition detection need a second
    /// pass when the shape has not yet been decoded.
    fn defer_long_array(&mut self, _parent: &NbtCompound, _name: &str, _offset: usize) -> bool {
        false
    }

    /// Validate and charge this array normally, but omit its contents
    /// when the caller already knows it will repeat the decode.
    fn discard_long_array(self, _name: &str) -> bool {
        false
    }

    /// A complete previous pass over the same immutable input verified
    /// this payload's length. The allocation budget still applies.
    fn verified_long_array(self, _name: &str) -> bool {
        false
    }

    /// Hint `(words per copy, copies)` for a named long array. Every
    /// repetition is verified on the wire.
    fn repetitions(&self, _parent: &NbtCompound, _name: &str) -> Option<(usize, usize)> {
        None
    }

    /// Called once the compound's fields are known, regardless of wire order.
    fn finish(self, _compound: &NbtCompound) {}
}

impl NbtFilter for () {
    fn field(&mut self, _: &NbtCompound, _: &str, _: usize) -> Option<Self> {
        Some(())
    }
}
