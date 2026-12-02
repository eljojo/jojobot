//! Historical schema rows read once at boot, before the log declares them.

use jojobot_domain::memory::{
    MemoryError,
    types::{DeclaredType, Field, Fold, Origin, ValueType},
};
use sqlx::{MySqlPool, Row};

/// **A declaration as the type table holds it, with the origin each key's row says.** The
/// boot keeps a key of a shipped name only when a caller added it, and a row says so key by
/// key: a caller's key reads `Declared`, a key a build shipped reads `Shipped`. `owner` is
/// `kind` for the keys of a kind and `type` for a declared schema, so the two halves of one
/// name are never folded into one declaration.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredDeclaration {
    /// The keys of the rows, in their order, as one declaration.
    pub declaration: DeclaredType,
    /// Which half owns the rows: `kind` or `type`.
    pub owner: String,
    /// The origin each key's own row says.
    pub key_origins: std::collections::BTreeMap<String, Origin>,
}

/// **The type table, read by owner and gathered with each key's origin.** The boot's one
/// reader of the declarations a store holds until they are events.
pub async fn type_field_rows_by_key(
    pool: &MySqlPool,
) -> Result<Vec<StoredDeclaration>, MemoryError> {
    let rows = sqlx::query(
        "SELECT type_name, key_name, holds, folds, origin, owner, required, one_of, must FROM type_field
         ORDER BY type_name, owner, ordinal",
    )
    .fetch_all(pool)
    .await
    .map_err(store)?;
    let mut held: Vec<StoredDeclaration> = Vec::new();
    let mut start = 0;
    while start < rows.len() {
        let name: String = rows[start].get("type_name");
        let owner: String = rows[start].get("owner");
        let end = rows[start..]
            .iter()
            .position(|row| {
                row.get::<String, _>("type_name") != name || row.get::<String, _>("owner") != owner
            })
            .map_or(rows.len(), |at| start + at);
        let group = &rows[start..end];
        let declaration = gather_types(group)?
            .into_iter()
            .next()
            .expect("a group of rows holds a declaration");
        let key_origins = group
            .iter()
            .map(|row| {
                (
                    row.get::<String, _>("key_name"),
                    Origin::of_token(&row.get::<String, _>("origin")).unwrap_or(Origin::Shipped),
                )
            })
            .collect();
        held.push(StoredDeclaration {
            declaration,
            owner,
            key_origins,
        });
        start = end;
    }
    Ok(held)
}

/// **The kind table, read.** The one reader of it: the boot reads it once, as the source
/// of the kinds a caller declared that the claims State does not hold yet.
pub async fn kind_table_rows(pool: &MySqlPool) -> Result<Vec<(String, Origin)>, MemoryError> {
    let rows: Vec<(String, String)> =
        sqlx::query_as("SELECT token, origin FROM kind ORDER BY token")
            .fetch_all(pool)
            .await
            .map_err(store)?;
    Ok(rows.into_iter().map(kind_row).collect())
}

/// **A kind row as the port reports it.** A row whose origin names nothing this
/// build knows reads as a caller's, which is the weaker claim: it says the
/// software does not vouch for the kind rather than that it does.
pub(crate) fn kind_row((token, origin): (String, String)) -> (String, Origin) {
    (token, Origin::of_token(&origin).unwrap_or(Origin::Declared))
}

/// **One stored key, read back as the field it declares.**
pub(crate) fn field_of_row(row: &sqlx::mysql::MySqlRow) -> Result<Field, MemoryError> {
    field_of_cells(
        &row.get::<String, _>("key_name"),
        &row.get::<String, _>("holds"),
        &row.get::<String, _>("folds"),
        row.get::<bool, _>("required"),
        row.get::<Option<String>, _>("one_of").as_deref(),
    )
}

/// **A field out of the five cells a store keeps for it**, whether they sit in a
/// `type_field` row or in a `type_write` account of one: the one decoder of both.
pub(crate) fn field_of_cells(
    key: &str,
    holds_token: &str,
    folds: &str,
    required: bool,
    one_of: Option<&str>,
) -> Result<Field, MemoryError> {
    let held = Field::of_token(key, holds_token);
    Ok(Field {
        folds: Fold::of_token(folds).unwrap_or_default(),
        required,
        one_of: Field::one_of_from_cell(one_of),
        ..held.unwrap_or_else(|| Field::new(key, ValueType::Text))
    })
}

/// Rows into the types they are — **one reader**, so the roster a write is
/// screened against and the roster a caller lists cannot come to be assembled
/// two different ways.
///
/// **A row whose `holds` names no value type reads as text** rather than
/// dropping the key. Text holds anything, so the key still describes what a
/// writer should fill and still matches a record — where dropping it would
/// quietly shrink a type and report the key as one no record carries.
///
/// **A row whose `folds` names no fold reads as newest-wins**, which is the
/// unconfigured behaviour and the one every key had before there was a choice.
/// A token this build does not know must not turn a key into a counter.
///
/// **Refuses rather than retyping a reference this process cannot resolve
/// because it has loaded no kinds.** The fallback above is for a token that
/// is genuinely malformed; an unloaded set is a different failure; retyping
/// it to text would silently hand back a type's schema as something other
/// than what was declared, with nothing saying so.
pub(crate) fn gather_types(
    rows: &[sqlx::mysql::MySqlRow],
) -> Result<Vec<DeclaredType>, MemoryError> {
    let mut types: Vec<DeclaredType> = Vec::new();
    for row in rows {
        let name: String = row.get("type_name");
        let field = field_of_row(row)?;
        match types.last_mut() {
            Some(last) if last.name == name => last.fields.push(field),
            _ => types.push(DeclaredType {
                origin: Origin::of_token(&row.get::<String, _>("origin"))
                    .unwrap_or(Origin::Shipped),
                must: row.get::<Option<String>, _>("must"),
                ..DeclaredType::new(&name, vec![field])
            }),
        }
    }
    Ok(types)
}

pub(crate) fn store(e: sqlx::Error) -> MemoryError {
    if e.as_database_error().and_then(|db| db.code()).as_deref() == Some("40001") {
        tracing::warn!(error = %e, "a write conflicted with another landing the same instant");
        return MemoryError::Conflict;
    }
    if let Some(rule) = super::refused_rule(&e) {
        tracing::error!(error = %e, rule, "the memory store refused a write on a rule it enforces");
        return MemoryError::Refused(rule.to_string());
    }
    tracing::error!(error = %e, "the memory store failed");
    crate::writer::sql::store_error(e)
}
