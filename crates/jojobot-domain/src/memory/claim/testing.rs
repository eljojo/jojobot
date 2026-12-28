//! What only the cases call.

use super::*;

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
