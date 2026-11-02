//! A map from small ids to values for the handful of tabs and panes a window has: a `Vec` of
//! pairs searched linearly, with the `HashMap` methods the window uses. Compared with
//! `HashMap<u32, V>` it brings neither SipHash nor the table code into the binary (about 8 KB
//! for the two maps of `State`), and with a few dozen entries at most the scan is as fast as
//! hashing. Iteration order is unspecified, as with `HashMap`.

pub struct IdMap<V> {
    items: Vec<(u32, V)>,
}

impl<V> Default for IdMap<V> {
    fn default() -> IdMap<V> {
        IdMap::new()
    }
}

impl<V> IdMap<V> {
    pub fn new() -> IdMap<V> {
        IdMap { items: Vec::new() }
    }

    /// A map holding just `key`.
    pub fn one(key: u32, value: V) -> IdMap<V> {
        IdMap {
            items: vec![(key, value)],
        }
    }

    fn position(&self, key: u32) -> Option<usize> {
        self.items.iter().position(|(k, _)| *k == key)
    }

    pub fn get(&self, key: &u32) -> Option<&V> {
        self.position(*key).map(|i| &self.items[i].1)
    }

    pub fn get_mut(&mut self, key: &u32) -> Option<&mut V> {
        self.position(*key).map(|i| &mut self.items[i].1)
    }

    /// Stores `value` under `key`; returns what was there.
    pub fn insert(&mut self, key: u32, value: V) -> Option<V> {
        match self.position(key) {
            Some(i) => Some(std::mem::replace(&mut self.items[i].1, value)),
            None => {
                self.items.push((key, value));
                None
            }
        }
    }

    pub fn remove(&mut self, key: &u32) -> Option<V> {
        self.position(*key).map(|i| self.items.swap_remove(i).1)
    }

    pub fn values_mut(&mut self) -> impl Iterator<Item = &mut V> {
        self.items.iter_mut().map(|(_, v)| v)
    }
}

#[cfg(test)]
mod tests {
    use super::IdMap;

    #[test]
    fn insert_get_replace_and_remove() {
        let mut m = IdMap::one(7, "a");
        assert_eq!(m.insert(9, "b"), None);
        assert_eq!(m.insert(7, "c"), Some("a"));
        assert_eq!(
            (m.get(&7), m.get(&9), m.get(&1)),
            (Some(&"c"), Some(&"b"), None)
        );
        *m.get_mut(&9).unwrap() = "d";
        assert_eq!(m.remove(&7), Some("c"));
        assert_eq!(m.remove(&7), None);
        assert_eq!(m.get(&9), Some(&"d"));
        assert_eq!(m.values_mut().count(), 1);
        let mut e = IdMap::<u8>::new();
        assert_eq!(e.values_mut().count(), 0);
    }

    #[test]
    fn removing_keeps_every_other_entry() {
        let mut m = IdMap::new();
        for k in 0..20u32 {
            m.insert(k, k * 2);
        }
        for k in (0..20).step_by(3) {
            assert_eq!(m.remove(&k), Some(k * 2));
        }
        for k in 0..20u32 {
            assert_eq!(m.get(&k).copied(), (k % 3 != 0).then_some(k * 2));
        }
    }
}
