use blockscope_mesh::MeshError;

#[derive(Debug, Clone)]
pub(super) struct Budget {
    limit: Option<usize>,
    live: usize,
    peak: usize,
}
pub(super) fn limit() -> MeshError {
    MeshError::limit("DDA index or worker memory budget exceeded")
}
impl Budget {
    pub fn new(limit: Option<usize>) -> Self {
        Self {
            limit,
            live: 0,
            peak: 0,
        }
    }
    pub fn peak(&self) -> usize {
        self.peak
    }
    pub fn live(&self) -> usize {
        self.live
    }
    pub fn charge(&mut self, size: usize) -> Result<(), MeshError> {
        let total = self.live.checked_add(size).ok_or_else(limit)?;
        if self.limit.is_some_and(|max| total > max) {
            return Err(limit());
        }
        self.live = total;
        self.peak = self.peak.max(total);
        Ok(())
    }
    pub fn release(&mut self, size: usize) {
        self.live -= size;
    }
    // Consume the allocation so new reservations cannot use its budget while it is live.
    pub fn release_vec<T>(&mut self, values: Vec<T>) {
        let bytes = values.capacity() * size_of::<T>();
        drop(values);
        self.release(bytes);
    }
    pub fn reserve<T>(&mut self, v: &mut Vec<T>, n: usize) -> Result<(), MeshError> {
        if n <= v.capacity() {
            return Ok(());
        }
        let old = v.capacity() * size_of::<T>();
        let bytes = n.checked_mul(size_of::<T>()).ok_or_else(limit)?;
        self.charge(bytes)?;
        if v.try_reserve_exact(n - v.len()).is_err() {
            self.release(bytes);
            return Err(limit());
        }
        self.charge(v.capacity() * size_of::<T>() - bytes)?;
        self.release(old);
        Ok(())
    }
    pub fn push<T>(&mut self, v: &mut Vec<T>, value: T) -> Result<(), MeshError> {
        if v.len() == v.capacity() {
            self.reserve(v, v.len().max(2).checked_mul(2).ok_or_else(limit)?)?;
        }
        v.push(value);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_threshold_and_unbounded_overflow() {
        let mut budget = Budget::new(Some(16));
        let mut data = Vec::<u64>::new();
        budget.reserve(&mut data, 2).unwrap();
        assert!(budget.charge(1).is_err());
        assert!(
            Budget::new(Some(15))
                .reserve(&mut Vec::<u64>::new(), 2)
                .is_err()
        );
        assert!(
            Budget::new(None)
                .reserve(&mut Vec::<u64>::new(), usize::MAX)
                .is_err()
        );
        budget.release(16);
        assert!(budget.charge(16).is_ok());
        assert_eq!(budget.peak(), 16);
    }
}
