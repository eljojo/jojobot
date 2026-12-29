//! What only the cases call.

use super::*;
#[cfg(test)]
use crate::testing::{ClaimBodySetters, build_claim_body};

/// **What a rewrite of a claim is allowed to be, decided before the patch
/// applies.**
///
/// A claim is its own session's to rewrite and nobody else's testimony. **What a
/// testimony claim says is its words, its details and the value fields it
/// carries**, in its own fields and in its setting bag alike. A patch that rewrites either is
/// refused unless the caller's session is the one that wrote the claim, and a
/// claim with no recorded session is refused the same way, because nothing says
/// the caller wrote it. The refusal names the route: archive it, then capture the
/// corrected claim derived from it. **Only testimony is protected**: an inference
/// or an observation is rewritten as it always was, whoever wrote it.
///
/// **A resend says nothing new**: words and details sent back as they stand, and
/// fields sent back with the values they hold, are not a rewrite, so a status
/// move or a describing key that carries them lands. **Archiving carries its
/// reason in the details**, so what a patch that archives writes there is not a
/// rewrite either.
///
/// **What only describes the record says nothing the operator said**, so a patch
/// that sets or clears nothing but describing keys is not a rewrite, and neither
/// is one that moves the due moment jojobot works out, or one that carries the
/// review stamp jojobot sets when defrag writes, or one that changes only
/// the order key of a document's section, which is layout, or a move of the status, which is the route itself, or of the standing, whose
/// settling asks for a receipt on its own.
///
/// A rewrite of the words that sends no provenance keeps the claim's own when
/// the session wrote the claim or the claim is an inference. Any other session
/// must say how the new words are known ([`apply_fact_patch`] asks). Another
/// session's rewrite reopens a settled inference unless it brings a receipt.
///
/// `written_in` is the session of the claim's FIRST write: the session that
/// brought the claim in. `declared` is the types the store holds, which say which
/// keys only describe their record.
pub fn settle_rewrite(
    address: &FactAddress,
    fact: &Fact,
    patch: FactPatch,
    written_in: Option<&str>,
    declared: &[types::DeclaredType],
) -> Result<FactPatch, MemoryError> {
    match settled_rewrite(address, fact, patch, written_in, declared) {
        (patch, None) => Ok(patch),
        (_, Some(refused)) => Err(refused),
    }
}

/// `patch` laid over a claim that stands, as a case holds it: what it names is what it says.
#[cfg(test)]
pub fn patch_fact(fact: &mut Fact, patch: &FactPatch) -> Result<(), MemoryError> {
    let object = |edge: &Edge| (edge.shape.to_string(), ObjectId(edge.object.0.clone()));
    let record = |address: &FactAddress| RecordId(address.to_string());
    let mut claim = build_claim_body(
        fact.id.0.clone(),
        ObjectId(fact.home.0.clone()),
        fact.content.clone(),
        fact.recorded_at,
    )
    .with_details(fact.details.clone())
    .with_provenance(fact.provenance)
    .with_standing(fact.standing)
    .with_status(fact.status)
    .with_attributes(fact.attributes.clone())
    .with_edge(fact.edge.as_ref().map(object))
    .with_derived_from(fact.derived_from.as_ref().map(record))
    .with_stands_for(fact.stands_for.iter().map(record).collect())
    .with_receipt(fact.receipt.clone())
    .with_app(fact.app_stamp.clone())
    .with_inserted_at(fact.inserted_at);
    let named = Named {
        edge: patch.edge.as_ref().map(object),
        refs: Vec::new(),
        derived_from: patch.derived_from.as_ref().map(record),
        stands_for: (patch.stands_for.as_ref()).map(|named| named.iter().map(record).collect()),
    };
    apply_fact_patch(&mut claim, Some(&fact.fields), patch, named)?;
    let address = |record: RecordId| FactAddress::parse(&record.0).expect("an address");
    fact.content = claim.content;
    fact.details = claim.details;
    fact.provenance = claim.provenance;
    fact.standing = claim.standing;
    fact.status = claim.status;
    fact.recorded_at = claim.recorded_at;
    fact.attributes = claim.attributes;
    fact.receipt = claim.receipt;
    fact.edge = claim.edge.map(|(shape, object)| Edge {
        shape: EdgeShape::from_token(&shape).expect("a shape"),
        object: EntityId(object.0),
    });
    fact.derived_from = claim.derived_from.map(address);
    fact.stands_for = claim.stands_for.into_iter().map(address).collect();
    patch.clear_fields.iter().for_each(|key| {
        fact.fields.remove(key.trim());
    });
    let set = patch.fields.iter();
    fact.fields
        .extend(set.map(|(key, value)| (key.trim().to_string(), value.clone())));
    Ok(())
}
