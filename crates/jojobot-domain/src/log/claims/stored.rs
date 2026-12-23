//! **The stored spelling of the claim event fields whose own type spells itself another way.**
//! `ClaimEvent` is its own stored form; a field that names one of these modules is stored as
//! the text or the null the log already holds, and a record already in the log cannot fail a
//! test, so these spellings are pinned by the golden bytes of the claims codec.

/// A write class is stored as its token.
pub(super) mod write_class {
    use crate::memory::WriteClass;
    use serde::{Deserialize, Deserializer, Serializer, de::Error};

    pub fn serialize<S: Serializer>(class: &WriteClass, to: S) -> Result<S::Ok, S::Error> {
        to.serialize_str(class.as_token())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<WriteClass, D::Error> {
        match String::deserialize(from)?.as_str() {
            "legacy" => Ok(WriteClass::Legacy),
            "own" => Ok(WriteClass::Own),
            "sets" => Ok(WriteClass::Sets),
            "stays" => Ok(WriteClass::Stays),
            other => Err(D::Error::custom(format!("a write class named {other}"))),
        }
    }
}

/// A written value is its text, and a cleared key is null.
pub(super) mod field_value {
    use super::super::FieldValue;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(write: &FieldValue, to: S) -> Result<S::Ok, S::Error> {
        match write {
            FieldValue::Set(value) => Some(value),
            FieldValue::Clear | FieldValue::Removed => None,
        }
        .serialize(to)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<FieldValue, D::Error> {
        Ok(match Option::<String>::deserialize(from)? {
            Some(value) => FieldValue::Set(value),
            None => FieldValue::Clear,
        })
    }
}

/// A declaration is stored by the tokens of what its fields hold, fold and point at.
/// **Reading a declared type needs the shipped kinds loaded**, as the process loads them
/// at start: a field that points at kinds is stored by their names and read back through
/// the registry.
pub(super) mod declared_type {
    use crate::memory::types::{DeclaredType, Field, Fold, Kinds, Origin, ValueType};
    use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};

    #[derive(Serialize, Deserialize)]
    struct FieldWire {
        key: String,
        holds: String,
        points_at: Option<String>,
        folds: String,
        required: bool,
        list: bool,
        one_of: Option<Vec<String>>,
    }

    #[derive(Serialize, Deserialize)]
    struct DeclaredTypeWire {
        name: String,
        fields: Vec<FieldWire>,
        origin: String,
        must: Option<String>,
    }

    pub fn serialize<S: Serializer>(declaration: &DeclaredType, to: S) -> Result<S::Ok, S::Error> {
        DeclaredTypeWire {
            name: declaration.name.clone(),
            fields: declaration
                .fields
                .iter()
                .map(|field| FieldWire {
                    key: field.key.clone(),
                    holds: field.holds.as_token().to_string(),
                    points_at: field.points_at.as_ref().map(Kinds::as_token),
                    folds: field.folds.as_token().to_string(),
                    required: field.required,
                    list: field.list,
                    one_of: field.one_of.clone(),
                })
                .collect(),
            origin: declaration.origin.as_token().to_string(),
            must: declaration.must.clone(),
        }
        .serialize(to)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<DeclaredType, D::Error> {
        let wire = DeclaredTypeWire::deserialize(from)?;
        let named = |what: &str, token: &str| D::Error::custom(format!("{what} named {token}"));
        let fields = wire
            .fields
            .into_iter()
            .map(|field| {
                Ok(Field {
                    holds: ValueType::of_token(&field.holds)
                        .ok_or_else(|| named("a value type", &field.holds))?,
                    points_at: match field.points_at {
                        Some(token) => Some(
                            Kinds::of_logged_token(&token).ok_or_else(|| named("kinds", &token))?,
                        ),
                        None => None,
                    },
                    folds: Fold::of_token(&field.folds)
                        .ok_or_else(|| named("a fold", &field.folds))?,
                    key: field.key,
                    required: field.required,
                    list: field.list,
                    one_of: field.one_of,
                })
            })
            .collect::<Result<Vec<_>, D::Error>>()?;
        Ok(DeclaredType {
            name: wire.name,
            fields,
            origin: Origin::of_token(&wire.origin)
                .ok_or_else(|| named("an origin", &wire.origin))?,
            must: wire.must,
        })
    }
}

/// **Whether a stored event failed to read for a token that names nothing**, as opposed to
/// a payload this build has no variant for. The first is a payload it knows and cannot read;
/// the second is a kind it does not know. The readers of the log tell them apart by the
/// message the shims above give.
pub fn is_unreadable_token(message: &str) -> bool {
    [
        "a write class named",
        "a value type named",
        "kinds named",
        "a fold named",
        "an origin named",
    ]
    .iter()
    .any(|start| message.starts_with(start))
}
