//! An ordered map whose copies share what they hold.
//!
//! A copy of a family of the State is taken for each write batch and for each
//! snapshot. A copy of this map copies one pointer, and a change to one entry copies
//! only the nodes on the path to it.

use std::collections::BTreeMap;
use std::ops::{Deref, DerefMut, Index, IndexMut};
use std::sync::Arc;

use imbl::OrdMap;
use imbl::ordmap::DiffItem;

/// It serializes, and describes its serialized shape, as the [`BTreeMap`] of the same
/// entries does, so a snapshot written over one reads back into the other.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SharedMap<K: Ord, V>(OrdMap<K, V>);

impl<K: Ord, V> Default for SharedMap<K, V> {
    fn default() -> Self {
        Self(OrdMap::new())
    }
}

impl<K: Ord, V> Deref for SharedMap<K, V> {
    type Target = OrdMap<K, V>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl<K: Ord, V> DerefMut for SharedMap<K, V> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl<K: Ord + Clone, V: Clone> FromIterator<(K, V)> for SharedMap<K, V> {
    fn from_iter<I: IntoIterator<Item = (K, V)>>(entries: I) -> Self {
        Self(entries.into_iter().collect())
    }
}

/// **The keys whose entries differ between two copies of one map**: what one has more, and what
/// the two say differently. What they share is skipped unread, so it costs what changed.
pub(crate) fn changed<'a, K: Ord, V: PartialEq>(
    before: &'a SharedMap<K, V>,
    now: &'a SharedMap<K, V>,
) -> impl Iterator<Item = &'a K> {
    before.diff(now).map(|change| match change {
        DiffItem::Add(key, _) | DiffItem::Remove(key, _) => key,
        DiffItem::Update { new: (key, _), .. } => key,
    })
}

impl<'a, K: Ord, V> IntoIterator for &'a SharedMap<K, V> {
    type Item = (&'a K, &'a V);
    type IntoIter = <&'a OrdMap<K, V> as IntoIterator>::IntoIter;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

impl<K: Ord + serde::Serialize, V: serde::Serialize> serde::Serialize for SharedMap<K, V> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_map(self.iter())
    }
}

impl<'de, K, V> serde::Deserialize<'de> for SharedMap<K, V>
where
    K: Ord + Clone + serde::Deserialize<'de>,
    V: Clone + serde::Deserialize<'de>,
{
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(BTreeMap::deserialize(deserializer)?.into_iter().collect())
    }
}

impl<K: Ord, V> schemars::JsonSchema for SharedMap<K, V>
where
    BTreeMap<K, V>: schemars::JsonSchema,
{
    fn inline_schema() -> bool {
        BTreeMap::<K, V>::inline_schema()
    }

    fn schema_name() -> std::borrow::Cow<'static, str> {
        BTreeMap::<K, V>::schema_name()
    }

    fn schema_id() -> std::borrow::Cow<'static, str> {
        BTreeMap::<K, V>::schema_id()
    }

    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        BTreeMap::<K, V>::json_schema(generator)
    }
}

/// For `#[serde(with = ...)]`: the map as a sequence of its entries, because a JSON object
/// key cannot hold a structured key.
pub(crate) mod entries {
    use super::SharedMap;

    pub(crate) fn serialize<
        K: serde::Serialize + Ord,
        V: serde::Serialize,
        S: serde::Serializer,
    >(
        map: &SharedMap<K, V>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(map.iter())
    }

    pub(crate) fn deserialize<
        'de,
        K: serde::Deserialize<'de> + Ord + Clone,
        V: serde::Deserialize<'de> + Clone,
        D: serde::Deserializer<'de>,
    >(
        deserializer: D,
    ) -> Result<SharedMap<K, V>, D::Error> {
        let entries: Vec<(K, V)> = serde::Deserialize::deserialize(deserializer)?;
        let mut map = SharedMap::default();
        for (key, value) in entries {
            // A key twice would let the later entry replace the earlier without a word.
            if map.contains_key(&key) {
                return Err(serde::de::Error::custom(
                    "an entry appears twice under one key",
                ));
            }
            map.insert(key, value);
        }
        Ok(map)
    }
}

/// For `#[serde(with = ...)]`: a map that holds keys alone, as the set of them.
pub(crate) mod keys {
    use super::SharedMap;

    pub(crate) fn serialize<K: serde::Serialize + Ord, S: serde::Serializer>(
        map: &SharedMap<K, ()>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(map.keys())
    }

    pub(crate) fn deserialize<'de, K, D>(deserializer: D) -> Result<SharedMap<K, ()>, D::Error>
    where
        K: serde::Deserialize<'de> + Ord + Clone,
        D: serde::Deserializer<'de>,
    {
        let keys: Vec<K> = serde::Deserialize::deserialize(deserializer)?;
        Ok(keys.into_iter().map(|key| (key, ())).collect())
    }
}

/// An ordered set whose copies share nodes and keep the stored set shape.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SharedSet<T: Ord + Clone>(imbl::OrdSet<T>);

impl<T: Ord + Clone> Default for SharedSet<T> {
    fn default() -> Self {
        Self(imbl::OrdSet::new())
    }
}
impl<T: Ord + Clone> Deref for SharedSet<T> {
    type Target = imbl::OrdSet<T>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
impl<T: Ord + Clone> DerefMut for SharedSet<T> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}
impl<T: Ord + Clone> FromIterator<T> for SharedSet<T> {
    fn from_iter<I: IntoIterator<Item = T>>(entries: I) -> Self {
        Self(entries.into_iter().collect())
    }
}
impl<T: Ord + Clone> IntoIterator for SharedSet<T> {
    type Item = T;
    type IntoIter = <imbl::OrdSet<T> as IntoIterator>::IntoIter;
    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}
impl<'a, T: Ord + Clone> IntoIterator for &'a SharedSet<T> {
    type Item = &'a T;
    type IntoIter = <&'a imbl::OrdSet<T> as IntoIterator>::IntoIter;
    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}
impl<T: Ord + Clone + serde::Serialize> serde::Serialize for SharedSet<T> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.iter())
    }
}
impl<'de, T: Ord + Clone + serde::Deserialize<'de>> serde::Deserialize<'de> for SharedSet<T> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(std::collections::BTreeSet::<T>::deserialize(deserializer)?
            .into_iter()
            .collect())
    }
}
impl<T: Ord + Clone + schemars::JsonSchema> schemars::JsonSchema for SharedSet<T> {
    fn inline_schema() -> bool {
        std::collections::BTreeSet::<T>::inline_schema()
    }
    fn schema_name() -> std::borrow::Cow<'static, str> {
        std::collections::BTreeSet::<T>::schema_name()
    }
    fn schema_id() -> std::borrow::Cow<'static, str> {
        std::collections::BTreeSet::<T>::schema_id()
    }
    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        std::collections::BTreeSet::<T>::json_schema(generator)
    }
}

/// A history whose copies share chunks and keep the stored sequence shape.
///
/// Each element sits behind its own pointer. The library reserves a whole chunk for a list
/// of large elements, and keeps a few pointers inside the list itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedList<T: Clone>(imbl::Vector<Arc<T>>);

impl<T: Clone> Default for SharedList<T> {
    fn default() -> Self {
        Self(imbl::Vector::new())
    }
}
impl<T: Clone> SharedList<T> {
    pub fn len(&self) -> usize {
        self.0.len()
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn get(&self, at: usize) -> Option<&T> {
        self.0.get(at).map(|value| &**value)
    }
    pub fn first(&self) -> Option<&T> {
        self.get(0)
    }
    pub fn last(&self) -> Option<&T> {
        self.0.last().map(|value| &**value)
    }
    pub fn iter(&self) -> <&Self as IntoIterator>::IntoIter {
        self.into_iter()
    }
    /// Copies each element it hands out that another copy of the list still holds.
    pub fn iter_mut(&mut self) -> <&mut Self as IntoIterator>::IntoIter {
        self.into_iter()
    }
    pub(crate) fn push(&mut self, value: T) {
        self.0.push_back(Arc::new(value));
    }
    pub(crate) fn sort_by_key<K: Ord>(&mut self, mut key: impl FnMut(&T) -> K) {
        // A merge keeps the survivor first when two writes have the same ordinal.
        let mut order: Vec<_> = (0..self.len()).collect();
        order.sort_by_key(|at| key(&self[*at]));
        let mut destinations = vec![0; self.len()];
        for (to, from) in order.into_iter().enumerate() {
            destinations[from] = to;
        }
        for at in 0..self.len() {
            while destinations[at] != at {
                let to = destinations[at];
                self.0.swap(at, to);
                destinations.swap(at, to);
            }
        }
    }
}
impl<T: Clone> Index<usize> for SharedList<T> {
    type Output = T;
    fn index(&self, at: usize) -> &T {
        &self.0[at]
    }
}
impl<T: Clone> IndexMut<usize> for SharedList<T> {
    fn index_mut(&mut self, at: usize) -> &mut T {
        Arc::make_mut(&mut self.0[at])
    }
}
impl<T: Clone> FromIterator<T> for SharedList<T> {
    fn from_iter<I: IntoIterator<Item = T>>(entries: I) -> Self {
        Self(entries.into_iter().map(Arc::new).collect())
    }
}
impl<T: Clone> IntoIterator for SharedList<T> {
    type Item = T;
    type IntoIter =
        std::iter::Map<<imbl::Vector<Arc<T>> as IntoIterator>::IntoIter, fn(Arc<T>) -> T>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter().map(Arc::unwrap_or_clone)
    }
}
impl<'a, T: Clone> IntoIterator for &'a SharedList<T> {
    type Item = &'a T;
    type IntoIter = std::iter::Map<
        <&'a imbl::Vector<Arc<T>> as IntoIterator>::IntoIter,
        fn(&'a Arc<T>) -> &'a T,
    >;
    fn into_iter(self) -> Self::IntoIter {
        self.0.iter().map(|value| &**value)
    }
}
impl<'a, T: Clone> IntoIterator for &'a mut SharedList<T> {
    type Item = &'a mut T;
    type IntoIter = std::iter::Map<
        <&'a mut imbl::Vector<Arc<T>> as IntoIterator>::IntoIter,
        fn(&'a mut Arc<T>) -> &'a mut T,
    >;
    fn into_iter(self) -> Self::IntoIter {
        self.0.iter_mut().map(Arc::make_mut)
    }
}
impl<T: Clone + serde::Serialize> serde::Serialize for SharedList<T> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.iter())
    }
}
impl<'de, T: Clone + serde::Deserialize<'de>> serde::Deserialize<'de> for SharedList<T> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(Vec::<T>::deserialize(deserializer)?.into_iter().collect())
    }
}
impl<T: Clone + schemars::JsonSchema> schemars::JsonSchema for SharedList<T> {
    fn inline_schema() -> bool {
        Vec::<T>::inline_schema()
    }
    fn schema_name() -> std::borrow::Cow<'static, str> {
        Vec::<T>::schema_name()
    }
    fn schema_id() -> std::borrow::Cow<'static, str> {
        Vec::<T>::schema_id()
    }
    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        Vec::<T>::json_schema(generator)
    }
}

#[cfg(test)]
mod tests {
    use super::SharedSet;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn a_shared_set_copies_only_the_changed_path_and_keeps_its_wire_shape() {
        static COPIES: AtomicUsize = AtomicUsize::new(0);
        #[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
        struct Counted(u64);
        impl Clone for Counted {
            fn clone(&self) -> Self {
                COPIES.fetch_add(1, Ordering::Relaxed);
                Self(self.0)
            }
        }
        let original: SharedSet<_> = (0..4096).map(Counted).collect();
        COPIES.store(0, Ordering::Relaxed);
        let mut changed = original.clone();
        changed.insert(Counted(4096));
        changed.remove(&Counted(0));
        let copied = COPIES.load(Ordering::Relaxed);
        assert!(copied < 512, "copied {copied} entries for two changes");
        assert_eq!(original.len(), 4096);
        assert!(original.contains(&Counted(0)));
        assert!(!original.contains(&Counted(4096)));
        assert!(!changed.contains(&Counted(0)));
        assert!(changed.contains(&Counted(4096)));

        let old = std::collections::BTreeSet::from([1_u64, 3, 8]);
        let shared: SharedSet<_> = old.iter().copied().collect();
        let wire = serde_json::to_vec(&old).unwrap();
        assert_eq!(serde_json::to_vec(&shared).unwrap(), wire);
        assert_eq!(
            serde_json::from_slice::<SharedSet<u64>>(&wire).unwrap(),
            shared
        );
        assert_eq!(
            schemars::schema_for!(SharedSet<u64>),
            schemars::schema_for!(std::collections::BTreeSet<u64>)
        );
    }
}

#[cfg(test)]
mod list_tests {
    use super::SharedList;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn a_shared_list_copies_only_the_changed_path_and_keeps_its_wire_shape() {
        static COPIES: AtomicUsize = AtomicUsize::new(0);
        #[derive(Debug, PartialEq, Eq)]
        struct Counted(u64);
        impl Clone for Counted {
            fn clone(&self) -> Self {
                COPIES.fetch_add(1, Ordering::Relaxed);
                Self(self.0)
            }
        }
        let original: SharedList<_> = (0..4096).map(Counted).collect();
        COPIES.store(0, Ordering::Relaxed);
        let mut changed = original.clone();
        changed.push(Counted(4096));
        assert_eq!(COPIES.load(Ordering::Relaxed), 0, "adding copies no record");
        changed[0] = Counted(4097);
        assert_eq!(COPIES.load(Ordering::Relaxed), 1, "a change copies its own");
        assert_eq!(original.len(), 4096);
        assert_eq!(original[0], Counted(0));
        assert_eq!(changed.len(), 4097);
        assert_eq!(changed[0], Counted(4097));
        assert_eq!(changed[4096], Counted(4096));

        let old = vec![1_u64, 3, 8];
        let shared: SharedList<_> = old.iter().copied().collect();
        let wire = serde_json::to_vec(&old).unwrap();
        assert_eq!(serde_json::to_vec(&shared).unwrap(), wire);
        assert_eq!(
            serde_json::from_slice::<SharedList<u64>>(&wire).unwrap(),
            shared
        );
        assert_eq!(
            schemars::schema_for!(SharedList<u64>),
            schemars::schema_for!(Vec<u64>)
        );
    }
}
