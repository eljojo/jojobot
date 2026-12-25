//! The advice a refused numbered write carries.

/// **What to do about a number a write would free**, in the words of the verb
/// that asked. One place decides the text, so the verbs cannot drift.
///
/// An edit has a number to send, so it is sent back to the number the member
/// holds. A move out of the collection has none, and it is told to leave the
/// member where it is or to archive it, which keeps its number. Only a rename
/// with a new parent reaches the numbering guard that frees a number by a move. A merge has none: the survivor serves what the duplicate held, so two
/// numbered members cannot be folded into one, and a numbered member cannot be
/// folded out of its collection. The ways that work for a merge are the two that
/// leave no number to lose: take back the claim that gave one of the numbers
/// (a retraction is not held to the numbering) and merge again, or archive the
/// duplicate, which keeps its number.
pub(super) fn number_freed_advice(
    verb: &str,
    reads: &str,
    collection: &str,
    holder: &str,
    number: u64,
) -> String {
    let head = format!(
        "Nothing was written: {reads}. A number names one member for ever, so it stays with \
         {holder} while it is a member of {collection}, and no token overrides this."
    );
    let tail = format!("To read the holder, recall {collection}/{number}.");
    match verb {
        "merge_entities" => format!(
            "{head} A merge makes the survivor serve what the duplicate held, so it cannot \
             carry two numbers, and it cannot carry a number out of {collection}. Two ways go \
             on. Archive the duplicate with archive_entity: an archived member keeps its \
             number. Or take back the claim \
             that gave the duplicate's number with retract (the number is not issued again) \
             and send the merge again: the survivor then serves what the duplicate carried. \
             {tail}"
        ),
        "rename_entity" => format!(
            "{head} A move with a new `parent` takes {holder} out of {collection}, and a \
             number stays with a member only while it is a member. Two ways go on. Leave it \
             where it is: send the rename again without the new `parent`. Or, if it is \
             retired, archive it with archive_entity: an archived member keeps its number \
             and stays in {collection}. {tail}"
        ),
        _ => format!(
            "{head} Send the number it holds, or change something else. An archived member \
             keeps its number. A number given by mistake is taken back by retracting the \
             claim that gave it, and then the right one can be given. {tail}"
        ),
    }
}

/// **What to do about a number a collection issued and a retraction took back**:
/// send the next one. No token overrides this.
pub(super) fn number_retired_advice(reads: &str, collection: &str, next: u64) -> String {
    format!(
        "Nothing was written: {reads}. A number is never reused, even when the claim that \
         gave it was retracted, and no token overrides this. The next free number is \
         {next}: send that. To see the numbers in use, recall {collection}."
    )
}

#[cfg(test)]
mod tests {
    use super::number_freed_advice;

    /// The words of a text, with a tool name kept whole.
    fn words(text: &str) -> Vec<&str> {
        text.split(|c: char| !c.is_alphanumeric() && c != '_')
            .filter(|word| !word.is_empty())
            .collect()
    }

    /// A held number's refusal names an action the caller can take.
    #[test]
    fn a_held_number_names_the_archive_route_for_a_move_or_merge() {
        for verb in ["merge_entities", "rename_entity"] {
            let advice = number_freed_advice(verb, "reads", "topic:widgets", "thing:handcart", 5);
            assert!(
                words(&advice).contains(&"archive_entity"),
                "{verb}: {advice}"
            );
        }
    }

    /// The pair: a member that holds the number is still told both routes for a
    /// merge, because a retraction lets a merge into a member that stays go on.
    #[test]
    fn a_member_holding_the_number_is_still_told_both_routes_for_a_merge() {
        let advice = number_freed_advice(
            "merge_entities",
            "reads",
            "topic:widgets",
            "thing:handcart",
            5,
        );
        let said = words(&advice);
        assert!(
            said.contains(&"archive_entity") && said.contains(&"retract"),
            "{advice}"
        );
    }
}
