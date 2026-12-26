//! `list_sent` — What a sender has sent, and where it got to — without touching any of it.
//!
//! One verb, one file: its arguments, the description a caller reads,
//! and an entrypoint that chains the systems below it.

use super::*;
use crate::answer::compose::{Answer, Kind, Layer, Page, PageItem, Tier};
use jojobot_domain::mailbox::visibility::MessageVisibility;

/// How many messages come back when the caller does not say — the same twenty
/// `search` answers with, and for the same reason: an answer nobody sized is an
/// answer that grows until it is unreadable.
const DEFAULT_LIMIT: usize = 20;

/// Arguments to `list_sent`.
#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
pub struct ListSentArgs {
    /// Whose outgoing mail to show, matched **exactly** against the sender
    /// recorded on each message. Omit it for your own — your `sid` says who
    /// that is, and your own mail is what this verb is for.
    ///
    /// Omit it for your own mail: your `sid` already says who that is. Pass one to
    /// ask after somebody else's outgoing mail; it is matched exactly against the
    /// bot handle recorded on each message (`bot:gamma`). Only messages in your
    /// own or descendant boxes are returned; the rest are counted as withheld.
    #[serde(default)]
    pub(crate) sender: Option<String>,
    /// **Only what you sent to this bot, or the operator** — a bare name like
    /// `gamma`, or its full handle. Omit for everyone you have written to. You addressed a
    /// colleague, so this is how you ask after them.
    #[serde(default)]
    pub(crate) to: Option<String>,
    #[schemars(description = concat!(crate::arguments::clauses::limit_clause!(), " Defaults to 20 messages, newest first. When messages are left to show it carries at least one: one that does not fit comes without its body, and if it still passes the ceiling it is served and the answer says `over_budget`."))]
    #[serde(default)]
    pub(crate) limit: Option<u32>,
    #[schemars(description = concat!(crate::arguments::clauses::offset_clause!(), " Counts messages, newest first."))]
    #[serde(default)]
    pub(crate) offset: Option<u32>,
    /// Ship permitted bodies too. Off by default: receipts and digests usually
    /// answer where your report got to.
    ///
    /// Each message may also carry `sender_mail_waiting_at_send`, stamped once when
    /// it was posted; see `post_message`'s `sid` for what it means (`null` is
    /// unknown, never zero).
    #[serde(default)]
    pub(crate) include_bodies: Option<bool>,
    #[schemars(description = crate::arguments::clauses::sid_clause!(read))]
    #[serde(default)]
    pub(crate) sid: Option<String>,
}

/// What a sender has sent, and where it got to — without touching any of it.
impl Jojobot {
    pub(crate) fn list_sent_router() -> crate::answer::routes::Router<Self> {
        crate::answer::routes::Router::new()
            .with_route((Self::list_sent_tool_attr(), Self::list_sent))
    }

    #[tool(
        description = "See the mail YOU have sent and where it got to — read-only, and it \
                       moves NOTHING: no state changes, nobody's delivery is taken, and the \
                       messages stay exactly as owed as they were. Your own outbox is readable \
                       above or beside you too; naming another sender returns only messages \
                       in your own box or boxes below you along reports_to; the rest are \
                       counted as withheld, with no metadata, bodies or digests. \
                       A `to` that names no colleague comes back status: blocked with \
                       candidates, never an empty list, because an empty list would read as \
                       'it never arrived'. Messages jojobot cannot read are reported \
                       separately under `unreadable`: it cannot tell who sent them, so one of \
                       yours could be there. Damage in boxes you cannot see is only counted, \
                       under `unreadable_elsewhere`, with no box, id or sender. \
                       Newest first, each with its state (`new` = \
                       nobody has picked it up · `read` = delivered, not yet finished with · \
                       `processed` = acted on) plus notes when the consumer recorded an \
                       outcome (left out, with `notes_withheld`, for mail in a box above \
                       or beside yours); a message a read or a post delivered carries `taken_by` \
                       (`reading` = the owner opened the box or took that message by id · \
                       `posting` = it rode back with the answer to a post of the owner's \
                       own); absent says nothing was recorded, never that nobody looked, since a \
                       message processed straight from `new` and one delivered before the \
                       record existed have none. Permitted bodies are left out unless you ask for them, \
                       so each carries body_bytes and a digest of about 120 characters and says body_elided: \
                       true. MAIL TO THE OPERATOR is listed by id, time and subject only, \
                       even with include_bodies, because no bot reads the operator's box \
                       back. Twenty newest by default; an answer never cuts a message, \
                       and counts what it left out under not_shown with the \
                       `offset` that reads the next page."
    )]
    pub(crate) async fn list_sent(
        &self,
        Parameters(args): Parameters<ListSentArgs>,
    ) -> Result<Answer, McpError> {
        // **Your own mail by default.** The sender is derived from the handle
        // now, so the caller does not have to remember what they called
        // themselves. Another sender's mail is scoped by the same per-message
        // predicate as search and read_message, before paging or rendering.
        let caller = match self.caller(args.sid.as_deref()) {
            Ok(caller) => caller,
            Err(refused) => return Ok(refused),
        };
        // **A page of no messages is refused**, as `search` refuses it. It cut
        // every message and named the offset it was given as the one that reads
        // the rest, so following that pointer repeated the same call.
        if args.limit == Some(0) {
            return Ok(mailbox_blocked_body(
                "ListSent",
                "list_sent",
                None,
                "limit must be at least 1: it is the size of a page. Leave it off for the \
                 twenty newest, or send a larger limit.",
            ));
        }
        let declared = args
            .sender
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let own = caller.as_ref().map(|c| c.bot.as_str().to_string());
        let Some(sender) = declared.map(str::to_string).or(own) else {
            return Ok(session_unbound());
        };
        let sender = sender.as_str();
        // **Named as a bot, resolved to their box.** You wrote to a colleague,
        // so you ask after a colleague — what their box is called is not
        // something a sender should have to know to check on their own mail.
        //
        // This is the whole existence screen: a box that came back from a read
        // of who owns what is a box that is on the board, so nothing below has
        // a name left to check.
        let addressed_to = args.to.as_deref().map(str::trim).filter(|m| !m.is_empty());
        let mut only: Option<String> = None;
        let mut operator_unopened = false;
        if let Some(named) = addressed_to {
            let addressee = crate::mailboxes::post_message::bot_handle(named);
            match self.own_box(&addressee).await {
                OwnBox::The(name) => only = Some(name.as_str().to_string()),
                // **The operator's box opens at the first post or code request**, so
                // until then nothing has been sent to it and the true answer is
                // an empty list. A person who is not the operator has no box
                // and never will, which is the refusal below.
                OwnBox::None => match self.instance_operator().await {
                    Ok(Some(operator)) if operator == addressee => operator_unopened = true,
                    Ok(_) => return Ok(self.no_such_addressee(&addressee, OwnBox::None).await),
                    // A record that cannot be read cannot say whether this is
                    // the operator, so the answer is a failed read, not "no such
                    // addressee".
                    Err(e) => {
                        tracing::warn!(error = %e, "the instance's record could not be read for list_sent");
                        return Ok(blocked_body(
                            "ListSent",
                            &addressee,
                            &[],
                            crate::answer::WayForward::memory_store_failure(format!(
                                "Nothing was read. Whether {addressee} is the operator is {}.",
                                crate::orientation::instance_zone::operator_unreadable(),
                            )),
                        ));
                    }
                },
                // **The same refusal posting gives, and for the same reason.**
                // This verb answers "did my report land", so a typo answered
                // with a confident zero says "no, it did not" — and the sender
                // writes it again, leaving duplicate mail behind the original.
                elsewhere => return Ok(self.no_such_addressee(&addressee, elsewhere).await),
            }
        }
        let only = only.as_deref();
        let bodies = args.include_bodies.unwrap_or(false);

        // Read as ids and boxes, so only the page is ever built: narrowing and
        // counting cost little however much this sender wrote. **Newest first
        // is board order backwards**, which holds the tie inside one instant
        // too; an id is drawn, so it sorts as nothing at all.
        let (author, listed) = self
            .mailboxes
            .sent_listing(sender)
            .await
            .map_err(crate::answer::lane_error)?;
        let mut sent: Vec<_> = listed
            .into_iter()
            .rev()
            .filter(|(_, mailbox)| only.is_none_or(|name| mailbox.as_str() == name))
            .collect();
        if operator_unopened {
            sent.clear();
        }

        // **Something jojobot cannot read is not a message that was never
        // sent.** The scan leaves quarantined items out — it cannot parse them,
        // so it has nothing to return — and this verb answers "did my report
        // land". Staying silent about them means the honest answer ("something
        // here is broken") arrives as a confident "no". Their senders are
        // unreadable too, so they cannot be filtered to this caller; the count
        // is reported per box and the ids are named — `ids`, in the same
        // spelling `quarantined_json` uses, and for the same reason.
        let board = self
            .mailboxes
            .list_mailboxes()
            .await
            .map_err(crate::answer::lane_error)?;
        let visible = self
            .mail_visibility_on(caller.as_ref().map(|caller| &caller.bot), &board)
            .await?;
        let before = sent.len();
        sent.retain(|(_, mailbox)| {
            visible.message(mailbox, Some(&author)) != MessageVisibility::Withheld
        });
        let withheld = before - sent.len();
        // **The boxes whose mail this listing shows no text of.** Read from the
        // same board as the unreadable report, so one read answers both.
        let private: std::collections::BTreeSet<&mailbox::MailboxName> = board
            .iter()
            .filter(|b| b.is_private())
            .map(|b| &b.name)
            .collect();
        // The domain decision also withholds text when an owner's rename
        // leaves a message under a box name the board no longer lists.
        let unreadable: Vec<serde_json::Value> = board
            .iter()
            .filter(|_| !operator_unopened)
            .filter(|b| only.is_none_or(|name| b.name.as_str() == name))
            // A person's box is not reported: naming it names whose it is, and
            // what is wrong with a card in it is that person's to be told.
            .filter(|b| !b.is_private())
            .filter(|b| !b.quarantined.is_empty())
            .filter(|b| visible.message(&b.name, None) == MessageVisibility::Readable)
            .map(|b| {
                serde_json::json!({
                    "mailbox": b.name.as_str(),
                    "ids": b.quarantined.iter().map(|id| id.as_str()).collect::<Vec<_>>(),
                })
            })
            .collect();

        // **Damage in a box this caller cannot see is counted and never shown.**
        // A message that cannot be read has no readable sender, so one of these
        // may be the caller's own; the count is all that can be said without
        // naming a box, an id or a sender. **It is over every box the caller cannot
        // see, whatever `to` names**: filtered to the named box, the number would
        // say whether that box is the damaged one.
        let unreadable_elsewhere: usize = board
            .iter()
            .filter(|_| !operator_unopened)
            .filter(|b| {
                b.is_private() || visible.message(&b.name, None) != MessageVisibility::Readable
            })
            .map(|b| b.quarantined.len())
            .sum();

        // **The cut is the last thing that happens**, after the ordering, so
        // what comes back is the newest rather than whatever the store handed
        // over first. `limit` is the size of a page and `offset` is how many
        // messages the caller has already read, so a page is a window of the
        // ordered list and the ceiling can make it shorter.
        let limit = args.limit.map_or(DEFAULT_LIMIT, |l| l as usize);
        let offset = args.offset.map_or(0, |o| o as usize);
        let mut page = loop {
            let listed_as: std::collections::BTreeMap<_, _> =
                sent.iter().skip(offset).take(limit).cloned().collect();
            let ids: Vec<_> = listed_as.keys().cloned().collect();
            let mut page = self
                .mailboxes
                .messages_by_id(&ids)
                .await
                .map_err(crate::answer::lane_error)?;
            if page.len() == listed_as.len() {
                // **Each keeps the box name read before the board.** A box
                // renamed since is then one the board does not list, and its
                // text stays out.
                for message in &mut page {
                    if let Some(mailbox) = listed_as.get(&message.id) {
                        message.mailbox = mailbox.clone();
                    }
                }
                break page;
            }
            // **Set aside since it was listed**: it leaves the list and the
            // total with it, and the page is cut again.
            let found: std::collections::BTreeSet<_> = page.iter().map(|m| &m.id).collect();
            sent.retain(|(id, _)| !listed_as.contains_key(id) || found.contains(id));
        };
        page.reverse();
        let held = sent.len();

        // **Rendered first, so the page can be filled against the ceiling.** A
        // message with its body that cannot fit under the ceiling even alone is
        // shown with the body left out and flagged, as a write's receipt is.
        let rendered: Vec<PageItem> = page
            .iter()
            .map(|m| {
                let mut json = if visible.message(&m.mailbox, Some(&m.sender))
                    == MessageVisibility::Readable
                {
                    if bodies {
                        message_json(m)
                    } else {
                        message_receipt_json(m, None)
                    }
                } else if private.contains(&m.mailbox) {
                    private_listing_json(m)
                } else {
                    unlisted_listing_json(m)
                };
                if !visible.reads_inside(&m.mailbox) {
                    withhold_notes(&mut json);
                }
                if json["body"].is_string() {
                    let mut smaller = json.clone();
                    elide_body(&mut smaller, &m.body);
                    PageItem::new(json).degrade(smaller)
                } else {
                    PageItem::new(json)
                }
            })
            .collect();

        let core = serde_json::json!({
            "sender": sender,
            "mailbox": only,
            "sent_total": held,
            "withheld": withheld,
            "note": operator_unopened.then_some(
                "the operator's box opens at first post or code request, and nothing was \
                 sent yet",
            ),
            "unreadable": unreadable,
            "unreadable_note": "Unreadable messages in boxes you can see are not in the list above — \
                                it cannot tell who sent them. If one of yours is missing, it \
                                may be here, and a person has to repair it before any verb \
                                can act on it.",
            "unreadable_elsewhere": {
                "count": unreadable_elsewhere,
                "note": "Unreadable messages in boxes you cannot see: only their number is \
                         told. One of them may be yours; a person has to repair it before \
                         any verb can act on it.",
            },
        });
        // **The shared pager fills the page.** It serves whole messages and
        // never none, names what it left out under not_shown with the offset
        // that reads on, and says past_the_end for an offset past the last
        // message. The count and the pointer to the bodies are measured on the
        // messages it kept, so the pointer never offers a body the page does
        // not carry.
        let page = Page {
            items: rendered,
            what: "messages",
            offset,
            limit,
            total: held,
            not_shown: "not_shown",
            by_id: None,
        };
        let messages = Layer::items("messages", Kind::Core, Tier::High, "list_sent", page)
            .with_count("count")
            .with_frame(move |frame, selected| {
                let pointer = (!(bodies || selected.is_empty() && withheld > 0))
                    .then(|| how_to_read_bodies(selected));
                frame.insert("how_to_read".into(), pointer.into());
            });
        Ok(Answer::new(core, vec![messages]))
    }
}

/// **What the top of an answer says about reading bodies**, for the messages it
/// carries. Said once, beside the list: it is the same sentence for every
/// message, so carrying it on each one is most of the answer.
fn how_to_read_bodies(shown: &[&serde_json::Value]) -> String {
    let withheld = shown
        .iter()
        .filter(|m| m["private"] == true || m["withheld"] == true)
        .count();
    match (withheld, shown.len()) {
        (0, _) => BODIES_POINTER.to_string(),
        (all, total) if all == total => WITHHELD_POINTER.to_string(),
        _ => format!("{BODIES_POINTER}; the messages marked private or withheld stay out of it"),
    }
}

/// What the top of an answer says about reading bodies, for a list whose
/// messages can show one.
const BODIES_POINTER: &str = "call list_sent again with include_bodies: true — reading permitted \
                              bodies takes no delivery from anybody";

/// What it says instead for a list in which no message can show one: every
/// message is to a person's box, or its box was renamed while the list was
/// built.
const WITHHELD_POINTER: &str = "no text of these messages is shown, however it is asked for: \
                                each is marked private or withheld";

/// **A message to a person's box, as a sender is allowed to see it**: its id,
/// when it was sent and its subject. No body, no opening line, no size, no
/// state, no addressee and no sender, to the bot that wrote it as to any other:
/// a later run of that bot must not be able to read what an earlier one sent.
/// The elision is said, because a reader has to tell withheld from absent.
fn private_listing_json(message: &Message) -> serde_json::Value {
    serde_json::json!({
        "id": message.id.as_str(),
        "sent_at": message.sent_at.to_string(),
        "subject": message.subject,
        "private": true,
        "how_to_read": "this message is in a person's box, so no bot reads it back, its \
                        writer included",
    })
}

/// **A message whose box the board did not list**, as a sender is allowed to see
/// it: its id and when it was sent. The box was renamed while the answer was
/// built, so nothing says whether a person owns it, and nothing of it is shown
/// until a second listing reads the box under its new name.
fn unlisted_listing_json(message: &Message) -> serde_json::Value {
    serde_json::json!({
        "id": message.id.as_str(),
        "sent_at": message.sent_at.to_string(),
        "withheld": true,
        "how_to_read": "the box this message sits in changed name while this list was built, \
                        so nothing of it is shown; call list_sent again",
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::*;
    use crate::mailboxes::testing::*;
    use jojobot_domain::log::mail::testing::take_messages_built;

    /// **A listing counts the block it adds when it cuts, at every size of
    /// message.** Cutting adds `not_shown` to the answer after the messages are
    /// chosen. A fill that leaves room for the block and not for the key it rides
    /// under passes the ceiling by that key, but only when the messages add up
    /// inside that window, so the length of a body is swept in steps finer than
    /// the window. Both shapes of listing are swept: with bodies, and with the
    /// receipts that carry the pointer to them.
    #[tokio::test]
    async fn a_listing_counts_the_block_it_adds_when_it_cuts_at_every_size_of_message() {
        let sent = 200;
        for (bodies, lengths) in [(true, 100..=260), (false, 1..=200)] {
            for body_len in lengths {
                let jojobot = mailbox_handler();
                make_box(&jojobot, "pm").await;
                for _ in 0..sent {
                    send(&jojobot, "pm", "otto", &"x".repeat(body_len)).await;
                }
                let body = json_of(
                    &jojobot
                        .list_sent(Parameters(ListSentArgs {
                            limit: Some(1_000),
                            offset: None,
                            sender: Some("bot:otto".into()),
                            to: None,
                            include_bodies: Some(bodies),
                            sid: Some(as_bot(&jojobot, "otto")),
                        }))
                        .await
                        .expect("list_sent ok"),
                );
                let size = crate::answer::served_len(&body);
                assert!(
                    size <= jojobot_domain::text::ANSWER_CEILING,
                    "bodies {bodies}, {body_len} long: the answer is {size} characters"
                );
                let carried = body["messages"].as_array().expect("messages").len();
                let left = body["not_shown"]["count"].as_u64().unwrap_or(0) as usize;
                assert_eq!(
                    carried + left,
                    sent,
                    "bodies {bodies}, {body_len} long: {body}"
                );
                assert!(
                    left > 0,
                    "bodies {bodies}, {body_len} long did not make the fill cut"
                );
            }
        }
    }

    /// **A page builds the messages it shows and no others**, so its cost does not
    /// follow how much the sender ever sent.
    #[tokio::test]
    async fn a_page_of_sent_mail_builds_only_the_messages_it_shows() {
        let jojobot = mailbox_handler();
        make_box(&jojobot, "pm").await;
        for n in 0..10 {
            send(&jojobot, "pm", "otto", &format!("report {n}")).await;
        }
        let sid = Some(as_bot(&jojobot, "otto"));
        take_messages_built();
        let body = json_of(
            &jojobot
                .list_sent(Parameters(ListSentArgs {
                    limit: Some(2),
                    offset: Some(5),
                    sender: None,
                    to: None,
                    include_bodies: Some(true),
                    sid,
                }))
                .await
                .expect("list_sent ok"),
        );
        assert_eq!(take_messages_built(), 2, "{body}");
        assert_eq!(body["sent_total"], 10, "{body}");
        let served: Vec<_> = body["messages"]
            .as_array()
            .expect("messages")
            .iter()
            .map(|message| message["body"].as_str().expect("a body"))
            .collect();
        assert_eq!(served, ["report 4", "report 3"], "{body}");
    }

    /// **A message set aside while the list is built leaves the total with it.**
    /// The page fills from the messages that are left, so the answer never counts
    /// a message it cannot serve and never names an offset it did not pass.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_message_set_aside_while_mail_is_listed_leaves_the_total_with_it() {
        let (jojobot, store) = quarantining_handler();
        let writer = owning(&jojobot, "epsilon").await;
        make_box(&jojobot, "pm").await;
        send(&jojobot, "pm", "epsilon", "the older report").await;
        let newer = send(&jojobot, "pm", "epsilon", "the newer report").await;

        // The verb reads the ids, then the board, then the page.
        store.arm(2, newer["id"].as_str().expect("an id"), "pm");
        let body = json_of(
            &jojobot
                .list_sent(Parameters(ListSentArgs {
                    limit: Some(1),
                    offset: None,
                    sender: None,
                    to: None,
                    include_bodies: Some(true),
                    sid: Some(writer),
                }))
                .await
                .expect("list_sent ok"),
        );
        assert_eq!(body["sent_total"], 1, "{body}");
        assert_eq!(body["count"], 1, "{body}");
        assert_eq!(body["messages"][0]["body"], "the older report", "{body}");
        assert!(body["not_shown"].is_null(), "{body}");
    }

    /// **A page of sent mail is cut by the call's own budget**, as every pager
    /// is: at a ceiling no message fits under, each part serves its first
    /// message whole and says it is over budget, the pointer to the bodies
    /// speaks for that message, and the parts still read every message once.
    #[tokio::test]
    async fn a_page_of_sent_mail_obeys_the_call_ceiling_and_tiles_the_list() {
        use crate::answer::compose::Budget;
        use crate::settings::{CALL_BUDGET, TokenSaving};

        let jojobot = mailbox_handler();
        make_box(&jojobot, "pm").await;
        for n in 0..3 {
            send(&jojobot, "pm", "otto", &format!("kiln report {n}")).await;
        }
        let mut seen = Vec::new();
        for offset in 0..3u32 {
            let answer = CALL_BUDGET
                .scope(
                    TokenSaving::with_budget(Budget {
                        layers: 0,
                        ceiling: 1,
                    }),
                    receipts_from(&jojobot, offset),
                )
                .await;
            let messages = answer["messages"].as_array().expect("messages");
            assert_eq!(messages.len(), 1, "{answer}");
            assert_eq!(answer["count"], 1, "{answer}");
            assert_eq!(answer["sent_total"], 3, "{answer}");
            assert!(answer["over_budget"].as_u64().is_some(), "{answer}");
            assert_eq!(answer["how_to_read"], BODIES_POINTER, "{answer}");
            seen.push(messages[0]["id"].as_str().expect("an id").to_string());
            if offset < 2 {
                assert_eq!(answer["not_shown"]["offset"], offset + 1, "{answer}");
                assert_eq!(answer["not_shown"]["count"], 2 - offset, "{answer}");
            } else {
                assert!(answer.get("not_shown").is_none(), "{answer}");
            }
        }
        let mut once = seen.clone();
        once.sort();
        once.dedup();
        assert_eq!(once.len(), 3, "every message once: {seen:?}");
    }

    /// One page of `otto`'s receipts, read as the body it served.
    async fn receipts_from(jojobot: &Jojobot, offset: u32) -> serde_json::Value {
        json_of(
            &jojobot
                .list_sent(Parameters(ListSentArgs {
                    limit: Some(1_000),
                    offset: Some(offset),
                    sender: Some("bot:otto".into()),
                    to: None,
                    include_bodies: Some(false),
                    sid: Some(as_bot(jojobot, "otto")),
                }))
                .await
                .expect("list_sent ok"),
        )
    }

    /// **The characters a page may differ from the sum of its parts by**: the
    /// digits of `count` and the brackets of the list the fill did not render.
    const PAGE_EDGE_SLACK: usize = 4;

    /// **A page of sent mail holds every message that fits under the ceiling
    /// as the answer is served.** The surface drops null keys from what it
    /// ships, so a page filled against each receipt with its nulls in stops short
    /// by the length of those keys on every message it carries. This reads the
    /// page as served and the message that begins the next page the same way,
    /// and holds that the page was under the ceiling and full to within that one
    /// message, once the room the fill reserves for the block naming what it
    /// left out, and for the pointer it counts twice, is given back. Several
    /// sizes of message put the edge of the page at several places.
    #[tokio::test]
    async fn a_page_of_sent_mail_is_full_to_within_one_message_as_the_answer_is_served() {
        for body_len in 1..=120 {
            let jojobot = mailbox_handler();
            make_box(&jojobot, "pm").await;
            for _ in 0..300 {
                send(&jojobot, "pm", "otto", &"x".repeat(body_len)).await;
            }
            let mut page = receipts_from(&jojobot, 0).await;
            let shown = page["messages"].as_array().expect("messages").len();
            let mut after = receipts_from(&jojobot, shown as u32).await;
            // What the fill reserved for the block naming what it left out, at
            // its widest, less the block this page really carries.
            let reserved = crate::answer::widest_not_shown("messages")
                - serde_json::json!({"not_shown": page["not_shown"]})
                    .to_string()
                    .chars()
                    .count();
            crate::answer::strip_nulls(&mut page);
            crate::answer::strip_nulls(&mut after);
            let served = page.to_string().chars().count();
            let next = after["messages"][0].to_string().chars().count() + 1;
            assert!(shown > 1 && shown < 300, "{body_len}: not a page: {shown}");
            assert!(
                served <= jojobot_domain::text::ANSWER_CEILING,
                "{body_len}: the page is {served} characters as served"
            );
            assert!(
                served + next + reserved + BODIES_POINTER.chars().count() + PAGE_EDGE_SLACK
                    > jojobot_domain::text::ANSWER_CEILING,
                "{body_len}: another message of {next} characters would have fit: the page is \
                 {served} of {} as served, with {shown} messages",
                jojobot_domain::text::ANSWER_CEILING
            );
        }
    }

    /// **A sender can see where their own mail got to, and seeing moves
    /// nothing.** Twice a session wanted to confirm a report had been *read*
    /// rather than merely delivered, and could not: the only verbs that show a
    /// message's state take delivery, and taking delivery of somebody else's box
    /// makes their mail yours to finish. So the question went unanswered because
    /// asking it cost more than the answer was worth.
    #[tokio::test]
    async fn a_sender_sees_where_their_mail_got_to_without_moving_any_of_it() {
        let jojobot = mailbox_handler();
        make_box(&jojobot, "pm").await;
        make_box(&jojobot, "inbox").await;
        send(&jojobot, "pm", "otto", "the kiln slice is done").await;
        send(&jojobot, "inbox", "otto", "a note for somebody else").await;
        let theirs = send(&jojobot, "pm", "delta", "not yours to see").await;

        let sent = json_of(
            &jojobot
                .list_sent(Parameters(ListSentArgs {
                    limit: None,
                    offset: None,
                    sender: Some("bot:otto".into()),
                    to: None,
                    include_bodies: None,
                    sid: Some(as_bot(&jojobot, "otto")),
                }))
                .await
                .expect("list_sent ok"),
        );
        assert_eq!(sent["count"], 2, "only what this sender sent: {sent}");
        let bodies: Vec<&str> = sent["messages"]
            .as_array()
            .expect("messages")
            .iter()
            .map(|m| m["sender"].as_str().expect("a sender"))
            .collect();
        assert_eq!(bodies, vec!["bot:otto", "bot:otto"]);

        // The body is elided, and says so rather than leaving a reader to guess.
        let first = &sent["messages"][0];
        assert!(first["body"].is_null(), "{first}");
        assert_eq!(first["body_elided"], true);
        assert!(first["body_bytes"].as_u64().expect("a size") > 0);
        assert!(
            first["body_head"]
                .as_str()
                .expect("a head")
                .contains("note for somebody else")
        );
        // **The pointer is on the answer, once.** It is the same sentence for
        // every message, so it sits beside the list rather than on each item —
        // and a reader still learns how to get a body it was not shipped.
        assert!(
            first.get("how_to_read").is_none(),
            "the per-message copy is gone: {first}"
        );
        assert!(
            sent["how_to_read"]
                .as_str()
                .expect("a pointer beside the list")
                .contains("include_bodies")
        );

        // **Nothing moved — read from the STORE, not from the verb.** Asserting
        // `state == "new"` on `list_sent`'s own response lets the verb grade
        // itself: its body is built from a snapshot taken before it returns, so
        // a version that took delivery afterwards would still report `new`. The
        // counts come from the other side of the store.
        let pm = counts(&jojobot, "pm").await;
        assert_eq!(
            pm["counts"]["read"], 0,
            "looking at your own outbox is not a delivery: {pm}"
        );
        assert_eq!(
            pm["counts"]["new"], 2,
            "…and everything is still waiting: {pm}"
        );
        assert!(
            !json_of(
                &jojobot
                    .read_message(Parameters(ReadMessageArgs {
                        history: None,
                        message_id: theirs["id"].as_str().expect("an id").to_string(),
                        // Asked of the box's OWN drainer, which is the only
                        // caller that can take delivery — and the only one whose
                        // `seen_before` answers the question being put here.
                        sid: Some(as_bot(&jojobot, "pm"))
                    }))
                    .await
                    .expect("read ok")
            )["seen_before"]
                .as_bool()
                .expect("a flag"),
            "somebody else's message was never taken"
        );
    }

    /// **`taken_by` is null for a message processed straight from `new`, and
    /// names how a message that a read delivered was taken.** Null says nothing
    /// was recorded, not that nobody looked.
    #[tokio::test]
    async fn taken_by_is_null_for_mail_processed_straight_from_new() {
        let jojobot = mailbox_handler();
        make_box(&jojobot, "inbox").await;
        let sid = as_bot(&jojobot, "inbox");
        let straight = send(&jojobot, "inbox", "otto", "retired unread").await;
        let opened = send(&jojobot, "inbox", "otto", "opened by id").await;
        let straight_id = straight["id"].as_str().expect("an id").to_string();
        let opened_id = opened["id"].as_str().expect("an id").to_string();
        jojobot
            .mark_processed(Parameters(
                crate::mailboxes::mark_processed::MarkProcessedArgs {
                    request_id: None,
                    message_id: straight_id.clone(),
                    notes: None,
                    sid: Some(sid.clone()),
                    quarantine: None,
                    message_ids: None,
                },
            ))
            .await
            .expect("mark_processed ok");
        jojobot
            .read_message(Parameters(
                crate::mailboxes::read_message::ReadMessageArgs {
                    history: None,
                    message_id: opened_id.clone(),
                    sid: Some(sid),
                },
            ))
            .await
            .expect("read_message ok");

        let sent = json_of(
            &jojobot
                .list_sent(Parameters(ListSentArgs {
                    limit: None,
                    offset: None,
                    sender: Some("bot:otto".into()),
                    to: None,
                    include_bodies: None,
                    sid: Some(as_bot(&jojobot, "otto")),
                }))
                .await
                .expect("list_sent ok"),
        );
        let taken_by = |id: &str| {
            sent["messages"]
                .as_array()
                .expect("messages")
                .iter()
                .find(|m| m["id"] == id)
                .unwrap_or_else(|| panic!("{id} is listed: {sent}"))["taken_by"]
                .clone()
        };
        assert_eq!(taken_by(&opened_id), "reading", "{sent}");
        assert!(taken_by(&straight_id).is_null(), "{sent}");
    }

    /// **A mistyped colleague is a near miss, not an empty outbox.** This
    /// verb's whole job is answering "did my report land", so answering
    /// `count: 0` for a typo says "no, it did not" — and the sender writes it
    /// again, leaving duplicate mail with the original still unprocessed.
    #[tokio::test]
    async fn a_mistyped_addressee_is_blocked_with_candidates_rather_than_answering_empty() {
        let jojobot = mailbox_handler();
        make_box(&jojobot, "epsilon").await;
        send(&jojobot, "epsilon", "otto", "the kiln slice is done").await;

        let body = json_of(
            &jojobot
                .list_sent(Parameters(ListSentArgs {
                    limit: None,
                    offset: None,
                    sender: Some("bot:otto".into()),
                    to: Some("epsilo".into()),
                    include_bodies: None,
                    sid: Some(as_bot(&jojobot, "otto")),
                }))
                .await
                .expect("a near miss is an answer, not an error"),
        );
        assert_eq!(body["status"], "blocked", "{body}");
        assert_ne!(body["count"], 0, "…and never a confident zero: {body}");
        let handles: Vec<&str> = body["candidates"]
            .as_array()
            .expect("candidates")
            .iter()
            .map(|c| c["handle"].as_str().expect("a handle"))
            .collect();
        assert!(
            handles.contains(&"bot:epsilon"),
            "the colleague they meant is named: {body}"
        );
    }

    /// **Narrowing to a colleague costs ONE read of the board.** The name is
    /// turned into a box by asking who owns what, and a box that came back from
    /// that read exists by construction — so any further check that it exists
    /// fetches the whole table to answer a question already answered.
    ///
    /// Measured as the difference against the same call without `to`, so it
    /// states what narrowing costs rather than counting whatever this verb
    /// happens to do for its own reasons. Paired with both answers, because a
    /// call that returned nothing would read the board cheaply too.
    #[tokio::test]
    async fn narrowing_to_a_colleague_costs_one_read_of_the_board() {
        let (jojobot, board) = counting_handler();
        make_box(&jojobot, "epsilon").await;
        send(&jojobot, "epsilon", "otto", "the kiln slice is done").await;
        let asking = |to: Option<String>| ListSentArgs {
            limit: None,
            offset: None,
            sender: Some("bot:otto".into()),
            to,
            include_bodies: None,
            sid: Some(as_bot(&jojobot, "otto")),
        };

        let before = board.reads();
        let everywhere = json_of(
            &jojobot
                .list_sent(Parameters(asking(None)))
                .await
                .expect("list_sent ok"),
        );
        let unscoped = board.reads() - before;

        let before = board.reads();
        let narrowed = json_of(
            &jojobot
                .list_sent(Parameters(asking(Some("epsilon".into()))))
                .await
                .expect("list_sent ok"),
        );
        let scoped = board.reads() - before;

        assert_eq!(everywhere["count"], 1, "the message is there: {everywhere}");
        assert_eq!(
            narrowed["count"], 1,
            "…and narrowing to its box still finds it: {narrowed}"
        );
        assert_eq!(narrowed["mailbox"], "epsilon", "{narrowed}");
        assert_eq!(
            scoped - unscoped,
            1,
            "naming a colleague costs the one read that resolves them"
        );
    }

    /// **Something jojobot cannot read is not a message that was never sent.**
    /// The scan cannot parse a quarantined item, so it leaves it out — and this
    /// verb would then answer "no, your report never landed" while the report
    /// sits right there, unreadable.
    #[tokio::test]
    async fn list_sent_surfaces_what_it_cannot_read_rather_than_answering_no() {
        let (jojobot, boxes) = mailbox_world();
        make_box(&jojobot, "pm").await;
        boxes.unreadable_mail(
            &MailboxName("pm".into()),
            &MessageId("4212".into()),
            "its row on the page cannot be read — a state or a sender has been edited past parsing",
        ).await;

        let body = json_of(
            &jojobot
                .list_sent(Parameters(ListSentArgs {
                    limit: None,
                    offset: None,
                    sender: Some("dev (implementer)".into()),
                    to: None,
                    include_bodies: None,
                    sid: Some(as_bot(&jojobot, "pm")),
                }))
                .await
                .expect("list_sent ok"),
        );
        assert_eq!(body["count"], 0, "nothing readable is theirs");
        assert_eq!(
            body["unreadable"][0]["mailbox"], "pm",
            "…but what cannot be read is not silence: {body}"
        );
        assert_eq!(body["unreadable"][0]["ids"][0], "4212");
        assert!(
            body["unreadable_note"]
                .as_str()
                .is_some_and(|n| n.contains("repair")),
            "…and it says what fixes it: {body}"
        );
    }

    /// **Damage in a box the caller cannot see is not listed.** A sibling's
    /// quarantined message names the sibling's box and its ids, and the chart
    /// rule keeps both from a bot beside it. **Paired**: the caller's own damaged
    /// box is listed in the same read.
    #[tokio::test]
    async fn list_sent_lists_no_damage_in_a_box_the_caller_cannot_see() {
        let (jojobot, boxes) = mailbox_world();
        make_box(&jojobot, "pm").await;
        make_box(&jojobot, "marge").await;
        for (name, id) in [("pm", "4212"), ("marge", "4213")] {
            boxes.unreadable_mail(
                &MailboxName(name.into()),
                &MessageId(id.into()),
                "its row on the page cannot be read — a state or a sender has been edited past parsing",
            ).await;
        }

        let body = json_of(
            &jojobot
                .list_sent(Parameters(ListSentArgs {
                    limit: None,
                    offset: None,
                    sender: None,
                    to: None,
                    include_bodies: None,
                    sid: Some(as_bot(&jojobot, "pm")),
                }))
                .await
                .expect("list_sent ok"),
        );
        let listed: Vec<&str> = body["unreadable"]
            .as_array()
            .expect("unreadable is a list")
            .iter()
            .filter_map(|entry| entry["mailbox"].as_str())
            .collect();
        assert!(listed.contains(&"pm"), "the caller's own damage: {body}");
        assert!(
            !listed.contains(&"marge"),
            "a box beside the caller is not named: {body}"
        );
        // **The damage out of sight is counted and nothing of it is shown**: one
        // message, and no box, id or sender of it.
        assert_eq!(body["unreadable_elsewhere"]["count"], 1, "{body}");
        for leaked in ["marge", "4213"] {
            assert!(
                !body["unreadable_elsewhere"].to_string().contains(leaked),
                "the count names {leaked}: {body}"
            );
        }
    }

    /// **A caller with no damage out of sight is told so.** The count is absent
    /// as a count and present as nothing: a sender whose own box is the only one
    /// damaged reads `unreadable_elsewhere` as zero, so the key does not appear
    /// only when something is wrong.
    #[tokio::test]
    async fn list_sent_counts_no_damage_out_of_sight_when_there_is_none() {
        let (jojobot, boxes) = mailbox_world();
        make_box(&jojobot, "pm").await;
        make_box(&jojobot, "marge").await;
        boxes.unreadable_mail(
            &MailboxName("pm".into()),
            &MessageId("4212".into()),
            "its row on the page cannot be read — a state or a sender has been edited past parsing",
        ).await;
        let body = json_of(
            &jojobot
                .list_sent(Parameters(ListSentArgs {
                    limit: None,
                    offset: None,
                    sender: None,
                    to: None,
                    include_bodies: None,
                    sid: Some(as_bot(&jojobot, "pm")),
                }))
                .await
                .expect("list_sent ok"),
        );
        assert_eq!(body["unreadable_elsewhere"]["count"], 0, "{body}");
        assert_eq!(body["unreadable"][0]["ids"][0], "4212", "{body}");
    }

    /// **Naming a box the caller cannot see does not say whether that box is the
    /// damaged one.** The count of damage out of sight is over every box the
    /// caller cannot see, whatever `to` names, so the answer for a damaged box
    /// and for a clean one is the same number. **Paired** with the read that
    /// names no box, which counts the one damaged message: a count of zero
    /// everywhere cannot pass.
    #[tokio::test]
    async fn naming_a_box_never_says_that_box_is_damaged() {
        let (jojobot, boxes) = mailbox_world();
        for name in ["pm", "marge", "bart"] {
            make_box(&jojobot, name).await;
        }
        boxes.unreadable_mail(
            &MailboxName("marge".into()),
            &MessageId("4213".into()),
            "its row on the page cannot be read — a state or a sender has been edited past parsing",
        ).await;
        let count_naming = async |to: Option<&str>| {
            let body = json_of(
                &jojobot
                    .list_sent(Parameters(ListSentArgs {
                        limit: None,
                        offset: None,
                        sender: None,
                        to: to.map(str::to_string),
                        include_bodies: None,
                        sid: Some(as_bot(&jojobot, "pm")),
                    }))
                    .await
                    .expect("list_sent ok"),
            );
            body["unreadable_elsewhere"]["count"].clone()
        };

        assert_eq!(
            count_naming(None).await,
            1,
            "the damaged message is counted"
        );
        assert_eq!(
            count_naming(Some("bot:marge")).await,
            1,
            "naming the damaged box counts what naming no box counts"
        );
        assert_eq!(
            count_naming(Some("bot:bart")).await,
            1,
            "naming the clean box counts it too, so the number says nothing of the box named"
        );
    }

    /// Equal send times use filing order, regardless of the ids a writer draws.
    #[tokio::test]
    async fn list_sent_breaks_a_tie_on_the_board_order_in_reverse() {
        let jojobot = mailbox_handler();
        make_box(&jojobot, "pm").await;
        owning(&jojobot, "gamma").await;
        let next = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let boxes = (*jojobot.mailboxes).clone().drawing(Arc::new(move || {
            if next.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 {
                "99".into()
            } else {
                "1".into()
            }
        }));
        let at = jiff::Timestamp::from_second(1_780_000_000).unwrap();
        for n in 1..=2 {
            boxes
                .post_message(NewMessage {
                    mailbox: MailboxName("pm".into()),
                    body: format!("report {n}"),
                    subject: None,
                    sender: "bot:gamma".into(),
                    sent_at: at,
                    in_reply_to: None,
                    sender_mail_waiting_at_send: None,
                    posted_by_session: None,
                    supersedes: None,
                })
                .await
                .unwrap()
                .written()
                .unwrap();
        }
        let sent = json_of(
            &jojobot
                .list_sent(Parameters(ListSentArgs {
                    limit: None,
                    offset: None,
                    sender: Some("bot:gamma".into()),
                    to: None,
                    include_bodies: None,
                    sid: Some(as_bot(&jojobot, "pm")),
                }))
                .await
                .unwrap(),
        );
        assert_eq!(
            sent["messages"][0]["id"], "1",
            "the later filing comes first: {sent}"
        );
        assert_eq!(sent["messages"][1]["id"], "99", "{sent}");
    }

    /// Asking for the bodies gets them — the elision is a default, not a rule.
    /// **A limit cuts the list and says what it cut.**
    ///
    /// One box's worth of sent mail was 144 messages and about 117,000
    /// characters with the bodies already left out, which is an answer nobody
    /// can read and every caller pays for. So the list is sized, newest first.
    ///
    /// **What is left out is counted rather than dropped.** A short list with
    /// no marker reads as "that is all there is", which is the one wrong thing
    /// a truncation can say — and the marker is absent when nothing was cut,
    /// rather than present saying zero.
    #[tokio::test]
    async fn a_limit_cuts_the_list_and_names_what_it_left_out() {
        let jojobot = mailbox_handler();
        make_box(&jojobot, "pm").await;
        for n in 0..4 {
            send(&jojobot, "pm", "otto", &format!("report {n}")).await;
        }

        let sent = json_of(
            &jojobot
                .list_sent(Parameters(ListSentArgs {
                    limit: Some(2),
                    offset: None,
                    sender: None,
                    to: None,
                    include_bodies: None,
                    sid: Some(as_bot(&jojobot, "otto")),
                }))
                .await
                .expect("list_sent ok"),
        );
        assert_eq!(sent["count"], 2, "the caller got what it asked for: {sent}");
        assert_eq!(sent["sent_total"], 4, "…out of what there is: {sent}");
        assert_eq!(sent["not_shown"]["count"], 2);
        assert_eq!(
            sent["not_shown"]["offset"], 2,
            "a cut list names the offset that reads the rest: {sent}"
        );
        assert!(
            sent["not_shown"]["how_to_proceed"]
                .as_str()
                .expect("a way on")
                .contains("offset"),
            "…and says to send it: {sent}"
        );

        // **The newest, not the first two the store handed over.** A cut that
        // kept the oldest would satisfy every count above.
        let kept: Vec<&str> = sent["messages"]
            .as_array()
            .expect("a list")
            .iter()
            .map(|m| m["body_head"].as_str().expect("a head"))
            .collect();
        assert!(
            kept.iter().any(|h| h.contains("report 3"))
                && kept.iter().any(|h| h.contains("report 2")),
            "the newest two came back: {kept:?}"
        );

        // **And a list that fits carries no marker at all**, rather than one
        // saying nothing was left out.
        let whole = json_of(
            &jojobot
                .list_sent(Parameters(ListSentArgs {
                    limit: None,
                    offset: None,
                    sender: None,
                    to: None,
                    include_bodies: None,
                    sid: Some(as_bot(&jojobot, "otto")),
                }))
                .await
                .expect("list_sent ok"),
        );
        assert_eq!(whole["count"], 4);
        assert!(
            whole["not_shown"].is_null(),
            "nothing was cut, so nothing says it was: {whole}"
        );
    }

    #[tokio::test]
    async fn a_sender_can_ask_for_the_bodies_of_their_own_mail() {
        let jojobot = mailbox_handler();
        make_box(&jojobot, "pm").await;
        send(&jojobot, "pm", "otto", "the kiln slice is done").await;

        let sent = json_of(
            &jojobot
                .list_sent(Parameters(ListSentArgs {
                    limit: None,
                    offset: None,
                    sender: Some("bot:otto".into()),
                    to: None,
                    include_bodies: Some(true),
                    sid: Some(as_bot(&jojobot, "otto")),
                }))
                .await
                .expect("list_sent ok"),
        );
        assert_eq!(sent["messages"][0]["body"], "the kiln slice is done");
        assert!(
            sent["messages"][0]["body_elided"].is_null(),
            "nothing was elided to announce"
        );
    }

    /// **The same refusal `post_message` gives, because it is the same
    /// resolver.** `to` naming a bot's alias here must read the same honest
    /// way it does there — a shared fix behind a shared call, not two copies
    /// to keep in step.
    #[tokio::test]
    async fn asking_after_mail_sent_to_a_bots_alias_names_the_bot_it_belongs_to() {
        let jojobot = mailbox_handler();
        jojobot
            .add_entity(Parameters(AddEntityArgs {
                aliases: Some(vec!["Dev Two".into()]),
                ..crate::memory::testing::add_args("bot", "gamma", "gamma")
            }))
            .await
            .expect("add ok");

        let refused = json_of(
            &jojobot
                .list_sent(Parameters(ListSentArgs {
                    limit: None,
                    offset: None,
                    sender: Some("bot:otto".into()),
                    to: Some("dev-two".into()),
                    include_bodies: None,
                    sid: Some(as_bot(&jojobot, "otto")),
                }))
                .await
                .expect("a bad address is an answer, not an error"),
        );
        assert_eq!(refused["status"], "blocked", "{refused}");
        let advice = refused["how_to_proceed"]
            .as_str()
            .expect("advice is a string");
        assert!(
            advice.contains("alias") && advice.contains("bot:gamma"),
            "the refusal has to say this is an alias and name the bot it belongs to: {advice}",
        );
    }

    /// **A message to a person's box is listed by id, time and subject, and no
    /// more, to its writer alone.** The writer sees the restricted receipt, with
    /// bodies asked for and without. A different bot asking after the writer's
    /// outbox is told the message is withheld and sees no id, time or subject.
    /// A later session must not be able to read what its predecessor sent to the
    /// person, so the text is withheld even from the sender. A message to a
    /// bot's box beside it keeps its ordinary rendering, so the withholding is
    /// the box's and not a blanket one.
    #[tokio::test]
    async fn a_message_to_a_persons_box_is_listed_by_id_time_and_subject_only() {
        let jojobot = mailbox_handler();
        let writer = owning(&jojobot, "epsilon").await;
        let held = a_persons_box(&jojobot, "milhouse").await;
        make_box(&jojobot, "pm").await;
        let other = owning(&jojobot, "sigma").await;
        let private = send_titled(
            &jojobot,
            "person:milhouse",
            "epsilon",
            Some("the quarterly figure"),
            "the secret figure is upsilon",
        )
        .await;
        send(&jojobot, "pm", "epsilon", "an ordinary report").await;
        assert_eq!(
            store_counts(&jojobot, &held).await,
            (1, 0, 0),
            "the post landed, counted from the store"
        );

        for (sid, sender) in [(Some(writer), None), (Some(other), Some("bot:epsilon"))] {
            for include_bodies in [None, Some(true)] {
                if sender.is_some() {
                    // Another bot's mail to the person is no business of this one.
                    let listed = json_of(
                        &jojobot
                            .list_sent(Parameters(ListSentArgs {
                                limit: None,
                                offset: None,
                                sender: sender.map(str::to_string),
                                to: None,
                                include_bodies,
                                sid: sid.clone(),
                            }))
                            .await
                            .expect("list_sent ok"),
                    );
                    assert_eq!(listed["count"], 0, "{listed}");
                    assert_eq!(
                        listed["withheld"], 2,
                        "both messages are withheld: {listed}"
                    );
                    assert!(
                        !listed.to_string().contains(private["id"].as_str().unwrap()),
                        "the other bot is not told the message exists: {listed}"
                    );
                    continue;
                }
                let listed = json_of(
                    &jojobot
                        .list_sent(Parameters(ListSentArgs {
                            limit: None,
                            offset: None,
                            sender: sender.map(str::to_string),
                            to: None,
                            include_bodies,
                            sid: sid.clone(),
                        }))
                        .await
                        .expect("list_sent ok"),
                );
                assert_eq!(listed["count"], 2, "{listed}");
                assert_eq!(listed["withheld"], 0, "{listed}");
                let messages = listed["messages"].as_array().expect("messages");
                let to_the_person = messages
                    .iter()
                    .find(|m| m["id"] == private["id"])
                    .unwrap_or_else(|| panic!("the message to the person is listed: {listed}"));
                let keys: std::collections::BTreeSet<&str> = to_the_person
                    .as_object()
                    .expect("an object")
                    .keys()
                    .map(String::as_str)
                    .collect();
                for allowed in &keys {
                    assert!(
                        ["id", "sent_at", "subject", "private", "how_to_read"].contains(allowed),
                        "{allowed} is shown for a message to a person: {to_the_person}"
                    );
                }
                for needed in ["id", "sent_at", "subject"] {
                    assert!(keys.contains(needed), "{needed} is shown: {to_the_person}");
                }
                for leaked in ["upsilon", "epsilon", "person-milhouse"] {
                    assert!(
                        !to_the_person.to_string().contains(leaked),
                        "the listing carries {leaked}: {to_the_person}"
                    );
                }
                // The note is a sentence somebody reads: one line, one space
                // between words.
                let note = to_the_person["how_to_read"]
                    .as_str()
                    .expect("the withholding is said");
                assert!(
                    !note.contains("  ") && !note.contains('\n'),
                    "the note reads as one line: {note:?}"
                );
                // The ordinary message beside it is rendered as it always was.
                let ordinary = messages
                    .iter()
                    .find(|m| m["id"] != private["id"])
                    .expect("the ordinary message");
                assert_eq!(ordinary["mailbox"], "pm", "{ordinary}");
                assert!(
                    ordinary.to_string().contains("ordinary report"),
                    "{ordinary}"
                );
            }
        }
    }

    /// **Asking after the operator before their box opens lists nothing sent,
    /// and says why.** The operator's box opens at the first post or code request, so
    /// until then nothing has been sent and the true answer is an empty list,
    /// not a refusal that reads as if they were not the operator. The same
    /// question lists the message once it has been sent.
    #[tokio::test]
    async fn asking_after_the_operator_before_their_box_opens_lists_nothing_sent() {
        let jojobot = mailbox_handler();
        let sender = owning(&jojobot, "epsilon").await;
        name_the_operator(&jojobot, "milhouse").await;
        let ask = || async {
            json_of(
                &jojobot
                    .list_sent(Parameters(ListSentArgs {
                        limit: None,
                        offset: None,
                        sender: None,
                        to: Some("person:milhouse".into()),
                        include_bodies: None,
                        sid: Some(sender.clone()),
                    }))
                    .await
                    .expect("an answer"),
            )
        };

        let before = ask().await;
        assert_ne!(before["status"], "blocked", "{before}");
        assert_eq!(before["count"], 0, "{before}");
        assert_eq!(before["messages"], serde_json::json!([]), "{before}");
        let note = before["note"]
            .as_str()
            .expect("the empty list is explained");
        assert!(
            !note.contains("  ") && !note.contains('\n'),
            "the note reads as one line: {note:?}"
        );

        send(&jojobot, "person:milhouse", "epsilon", "for the operator").await;
        let after = ask().await;
        assert_eq!(after["count"], 1, "{after}");
        assert!(after["note"].is_null(), "{after}");
    }

    /// **The pair: a person who is not the operator has no box and never will,
    /// so asking after them is still refused**, with the way to reach the
    /// operator instead and no suggestion to boot anybody.
    #[tokio::test]
    async fn asking_after_a_person_who_is_not_the_operator_is_still_refused() {
        let jojobot = mailbox_handler();
        let sender = owning(&jojobot, "epsilon").await;
        name_the_operator(&jojobot, "milhouse").await;
        crate::memory::testing::ensure(&jojobot, "person:lisa").await;
        let refused = json_of(
            &jojobot
                .list_sent(Parameters(ListSentArgs {
                    limit: None,
                    offset: None,
                    sender: None,
                    to: Some("person:lisa".into()),
                    include_bodies: None,
                    sid: Some(sender),
                }))
                .await
                .expect("an answer"),
        );
        assert_eq!(refused["status"], "blocked", "{refused}");
        assert_eq!(refused["fix_by"], "change", "{refused}");
        let way = refused["how_to_proceed"].as_str().expect("a way forward");
        assert!(!way.contains("start_here"), "a person is not booted: {way}");
        assert!(
            way.contains("post_message"),
            "the way forward is a post: {way}"
        );
    }

    /// **A person renamed while a sender's mail is listed does not put their
    /// mail's text on the list.** The verb reads the sender's messages, then the
    /// board, and a rename of the owner between the two leaves a message under a
    /// box name the board no longer lists. A message whose box the board does
    /// not list is shown as nothing but its id and time, with the withholding
    /// said, and the message to a bot's box beside it is rendered as always.
    /// Listed again, the box wears its new name and is listed as a person's.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_person_renamed_while_mail_is_listed_does_not_put_its_text_on_the_list() {
        let (jojobot, store) = renaming_handler();
        let writer = owning(&jojobot, "epsilon").await;
        a_persons_box(&jojobot, "milhouse").await;
        make_box(&jojobot, "pm").await;
        let private = send_titled(
            &jojobot,
            "person:milhouse",
            "epsilon",
            Some("the quarterly figure"),
            "the secret figure is upsilon",
        )
        .await;
        send(&jojobot, "pm", "epsilon", "an ordinary report").await;
        let list = || async {
            json_of(
                &jojobot
                    .list_sent(Parameters(ListSentArgs {
                        limit: None,
                        offset: None,
                        sender: None,
                        to: None,
                        include_bodies: Some(true),
                        sid: Some(writer.clone()),
                    }))
                    .await
                    .expect("list_sent ok"),
            )
        };

        crate::memory::testing::ensure(&jojobot, "person:lisa").await;
        store.arm("person:milhouse", "person:lisa");
        let midway = list().await;
        let messages = midway["messages"].as_array().expect("messages");
        assert_eq!(messages.len(), 2, "both are listed: {midway}");
        let to_the_person = messages
            .iter()
            .find(|m| m["id"] == private["id"])
            .unwrap_or_else(|| panic!("the message to the person is listed: {midway}"));
        for leaked in ["upsilon", "quarterly", "epsilon"] {
            assert!(
                !to_the_person.to_string().contains(leaked),
                "the listing carries {leaked}: {to_the_person}"
            );
        }
        let keys: std::collections::BTreeSet<&str> = to_the_person
            .as_object()
            .expect("an object")
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(
            keys,
            ["id", "sent_at", "withheld", "how_to_read"].into(),
            "{to_the_person}"
        );
        let ordinary = messages
            .iter()
            .find(|m| m["id"] != private["id"])
            .expect("the ordinary message");
        assert!(
            ordinary.to_string().contains("ordinary report"),
            "{ordinary}"
        );

        let again = list().await;
        let to_the_person = again["messages"]
            .as_array()
            .expect("messages")
            .iter()
            .find(|m| m["id"] == private["id"])
            .unwrap_or_else(|| panic!("the message to the person is listed: {again}"));
        assert_eq!(to_the_person["private"], true, "{to_the_person}");
        assert!(!to_the_person.to_string().contains("upsilon"));
    }

    /// **The pointer beside the list offers bodies only for messages that have
    /// one to give.** A message to a person's box is never shown with its text,
    /// whoever asks and whatever is passed, so a list of nothing else that says
    /// to call again with `include_bodies` sends the reader down a route that
    /// returns nothing. A list of only those says so instead, a list of both
    /// offers the bodies and says the private ones stay out, and a list of bot
    /// mail alone offers them as it always did.
    #[tokio::test]
    async fn the_pointer_beside_the_list_does_not_offer_bodies_a_persons_mail_never_has() {
        let jojobot = mailbox_handler();
        let writer = owning(&jojobot, "epsilon").await;
        a_persons_box(&jojobot, "milhouse").await;
        make_box(&jojobot, "pm").await;
        let list = || async {
            json_of(
                &jojobot
                    .list_sent(Parameters(ListSentArgs {
                        limit: None,
                        offset: None,
                        sender: None,
                        to: None,
                        include_bodies: None,
                        sid: Some(writer.clone()),
                    }))
                    .await
                    .expect("list_sent ok"),
            )
        };
        let pointer = |listed: &serde_json::Value| {
            let note = listed["how_to_read"]
                .as_str()
                .unwrap_or_else(|| panic!("a pointer beside the list: {listed}"))
                .to_string();
            assert!(
                !note.contains("  ") && !note.contains('\n'),
                "the pointer reads as one line: {note:?}"
            );
            note
        };

        send_titled(
            &jojobot,
            "person:milhouse",
            "epsilon",
            Some("the quarterly figure"),
            "the secret figure is upsilon",
        )
        .await;
        let only_private = list().await;
        assert_eq!(only_private["count"], 1, "{only_private}");
        assert!(
            !pointer(&only_private).contains("include_bodies"),
            "{only_private}"
        );

        send(&jojobot, "pm", "epsilon", "an ordinary report").await;
        let both = list().await;
        assert_eq!(both["count"], 2, "{both}");
        let note = pointer(&both);
        assert!(note.contains("include_bodies"), "{both}");
        assert!(note.contains("private"), "{both}");
    }

    /// **The pair: a list of bot mail alone offers bodies and mentions nothing
    /// private**, so the note added for the others is theirs and not a blanket.
    #[tokio::test]
    async fn the_pointer_beside_a_list_of_bot_mail_offers_bodies_and_names_nothing_private() {
        let jojobot = mailbox_handler();
        make_box(&jojobot, "pm").await;
        let writer = owning(&jojobot, "epsilon").await;
        send(&jojobot, "pm", "epsilon", "an ordinary report").await;
        let listed = json_of(
            &jojobot
                .list_sent(Parameters(ListSentArgs {
                    limit: None,
                    offset: None,
                    sender: None,
                    to: None,
                    include_bodies: None,
                    sid: Some(writer),
                }))
                .await
                .expect("list_sent ok"),
        );
        let note = listed["how_to_read"].as_str().expect("a pointer");
        assert!(note.contains("include_bodies"), "{listed}");
        assert!(!note.contains("private"), "{listed}");
    }

    /// **A page counts its own envelope against the ceiling.** The messages are
    /// sized so that twenty of them come to just under the ceiling and nineteen
    /// leave room for everything else the answer carries: a page that spent the
    /// whole ceiling on messages would pass it by the envelope.
    #[tokio::test]
    async fn a_page_counts_its_own_envelope_against_the_ceiling() {
        let bodies = |jojobot: &Jojobot, sid: &str| {
            let sid = sid.to_string();
            let jojobot = jojobot.clone();
            async move {
                json_of(
                    &jojobot
                        .list_sent(Parameters(ListSentArgs {
                            limit: Some(1000),
                            offset: None,
                            sender: None,
                            to: None,
                            include_bodies: Some(true),
                            sid: Some(sid),
                        }))
                        .await
                        .expect("list_sent ok"),
                )
            }
        };
        // How much one message of a known body costs in a list.
        let probe = mailbox_handler();
        make_box(&probe, "pm").await;
        let sid = owning(&probe, "otto").await;
        send(&probe, "pm", "otto", &"x".repeat(500)).await;
        let listed = bodies(&probe, &sid).await;
        let probed = listed["messages"][0].to_string().chars().count() + 1;

        let one = 1_395usize;
        let body = "x".repeat(500 + one - probed);
        let jojobot = mailbox_handler();
        make_box(&jojobot, "pm").await;
        let sid = owning(&jojobot, "otto").await;
        for _ in 0..25 {
            send(&jojobot, "pm", "otto", &body).await;
        }
        let page = bodies(&jojobot, &sid).await;
        let size = crate::answer::served_len(&page);
        // The native page spends the declared ceiling before the final selection.
        assert!(
            size <= jojobot_domain::text::ANSWER_CEILING,
            "the page is {size} characters"
        );
        assert!(
            page["count"].as_u64().expect("a count") >= 18,
            "the page still carries most of what fits: {}",
            page["count"]
        );
    }

    async fn page_of(
        jojobot: &Jojobot,
        sid: &str,
        limit: Option<u32>,
        offset: Option<u32>,
    ) -> Answer {
        jojobot
            .list_sent(Parameters(ListSentArgs {
                limit,
                offset,
                sender: None,
                to: None,
                include_bodies: None,
                sid: Some(sid.to_string()),
            }))
            .await
            .expect("list_sent ok")
    }

    /// **A page of no messages is refused, as `search` refuses it.** A limit of
    /// 0 cut every message and named `not_shown.offset` equal to the offset it
    /// was given, so a caller that followed the pointer repeated the same call
    /// for ever.
    #[tokio::test]
    async fn a_limit_of_zero_is_refused_with_a_way_forward() {
        let jojobot = mailbox_handler();
        make_box(&jojobot, "pm").await;
        send(&jojobot, "pm", "otto", "report 0").await;
        let sid = as_bot(&jojobot, "otto");

        let refused = page_of(&jojobot, &sid, Some(0), None).await;
        assert_fix_by("a limit of zero", &refused, "change");
        let body = blocked(&refused);
        assert_eq!(body["wrote"], false, "{body}");

        // The refusal is about the zero: a page of one is served.
        let one = json_of(&page_of(&jojobot, &sid, Some(1), None).await);
        assert_eq!(one["count"], 1, "{one}");
    }

    /// **An offset beyond the last message says so**, as `search`, `recall`
    /// and `list_entities` do. An empty page with no note reads as "nothing was
    /// ever sent".
    #[tokio::test]
    async fn an_offset_past_the_last_message_says_it_is_past_the_end() {
        let jojobot = mailbox_handler();
        make_box(&jojobot, "pm").await;
        for n in 0..2 {
            send(&jojobot, "pm", "otto", &format!("report {n}")).await;
        }
        let sid = as_bot(&jojobot, "otto");

        let past = json_of(&page_of(&jojobot, &sid, None, Some(5)).await);
        assert_eq!(past["count"], 0, "{past}");
        assert!(past["past_the_end"].is_string(), "{past}");

        // The offset that sits exactly at the end has nothing left to read.
        let at_end = json_of(&page_of(&jojobot, &sid, None, Some(2)).await);
        assert!(at_end["past_the_end"].is_string(), "{at_end}");

        // An offset inside the list reads messages and carries no such note.
        let inside = json_of(&page_of(&jojobot, &sid, None, Some(1)).await);
        assert_eq!(inside["count"], 1, "{inside}");
        assert!(inside.get("past_the_end").is_none(), "{inside}");
    }
}

#[cfg(test)]
mod surface_tests;
