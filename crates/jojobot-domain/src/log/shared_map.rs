//! An ordered map whose copies share what they hold.
//!
//! A copy of a family of the State is taken for each write batch and for each
//! snapshot. A copy of this map copies one pointer, and a change to one entry copies
//! only the nodes on the path to it.

use std::collections::BTreeMap;
use std::ops::{Deref, DerefMut};

use imbl::OrdMap;

/// It serializes, and describes its serialized shape, as the [`BTreeMap`] of the same
/// entries does, so a snapshot written over one reads back into the other.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SharedMap<K: Ord, V>(OrdMap<K, V>);

impl<K: Ord + Clone, V: Clone> SharedMap<K, V> {
    /// Takes out the entries `keep` refuses, and leaves what the others share alone.
    pub(crate) fn retain(&mut self, mut keep: impl FnMut(&K, &V) -> bool) {
        let refused: Vec<K> = self
            .iter()
            .filter(|(key, value)| !keep(key, value))
            .map(|(key, _)| key.clone())
            .collect();
        for key in &refused {
            self.remove(key);
        }
    }
}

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
