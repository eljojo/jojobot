// --- descending -------------------------------------------------------------

/// One table of a page, from its id to the end of that table.
///
/// **The sections are told apart by id rather than by the words around them.**
/// A heading is prose and will be improved; an id is a name, and renaming one
/// is a real change to what the page offers.
pub(crate) fn section<'a>(body: &'a str, id: &str) -> &'a str {
    let anchor = format!("id=\"{id}\"");
    let start = body
        .find(&anchor)
        .unwrap_or_else(|| panic!("no section {id} on this page: {body}"));
    let rest = &body[start..];
    match rest.find("</table>") {
        Some(end) => &rest[..end],
        None => rest,
    }
}

/// The count a page says it left out under `id`, or `None` when it says nothing.
/// Read off the element's own attribute: the sentence around it is the page's
/// wording and not what a case holds it to.
pub(crate) fn left_out(body: &str, id: &str) -> Option<usize> {
    let anchor = format!("id=\"{id}\" data-left-out=\"");
    let rest = body.split_once(&anchor)?.1;
    Some(
        rest.split_once('"')
            .expect("the attribute closes")
            .0
            .parse()
            .expect("a count"),
    )
}

/// The text of the first table row of this class on a page, or nothing.
pub(crate) fn row_of<'a>(page: &'a str, class: &str) -> Option<&'a str> {
    let anchor = format!("<tr class=\"{class}\">");
    let start = page.find(&anchor)?;
    let rest = &page[start..];
    Some(&rest[..rest.find("</tr>")?])
}

/// **Where `needle` stands in `text`, and the page must hold it.** An order
/// asserted between two `find` results compares two `Option`s, and `None` is less
/// than `Some`, so a needle the page does not hold made the order hold. This
/// panics instead, naming the needle.
pub(crate) fn place(text: &str, needle: &str) -> usize {
    text.find(needle)
        .unwrap_or_else(|| panic!("{needle:?} is not in the text: {text}"))
}

#[test]
fn a_needle_the_page_does_not_hold_fails_an_order_check_and_does_not_pass_it() {
    let page = "alpha beta";
    // The comparison `place` replaces: with the first needle absent, `None` is
    // less than `Some`, and the order held.
    assert!(page.find("gamma") < page.find("beta"));
    assert!(
        std::panic::catch_unwind(|| place(page, "gamma")).is_err(),
        "an absent needle panics"
    );
    // Paired: with both present the order is the real one, both ways.
    assert!(place(page, "alpha") < place(page, "beta"));
    assert!(place(page, "beta") > place(page, "alpha"));
}

/// **The rows of the page's answer table**, one string each.
pub(crate) fn answer_rows(page: &str) -> Vec<&str> {
    let answer = page
        .split_once("id=\"answer\"")
        .unwrap_or_else(|| panic!("the page carries the view's answer: {page}"))
        .1;
    answer
        .split_once("</table>")
        .expect("…and it closes")
        .0
        .split("<tr>")
        .skip(1)
        .collect()
}

// --- one engine answers a view for the page and for recall --------------------

/// **The handles an answer table lists, in the order it lists them.** Read off
/// the link text of each row, which is the handle the row stands for.
pub(crate) fn listed_handles(page: &str) -> Vec<String> {
    answer_rows(page)
        .into_iter()
        .skip(1)
        .map(|row| {
            row.split_once("\">")
                .and_then(|(_, rest)| rest.split_once("/</a>"))
                .unwrap_or_else(|| panic!("a row names its handle: {row}"))
                .0
                .to_string()
        })
        .collect()
}

/// The part of a page between the element with this id and its end tag.
pub(crate) fn element<'a>(page: &'a str, id: &str, tag: &str) -> &'a str {
    let anchor = format!("id=\"{id}\"");
    let start = page
        .find(&anchor)
        .unwrap_or_else(|| panic!("no element {id} on this page: {page}"));
    let rest = &page[start..];
    rest.split_once(&format!("</{tag}>"))
        .unwrap_or_else(|| panic!("element {id} never closes: {page}"))
        .0
}
