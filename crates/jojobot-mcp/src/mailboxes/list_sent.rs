//! `list_sent` — What a sender has sent, and where it got to — without touching any of it.
//!
//! One verb, one file: its arguments, the description a caller reads,
//! and an entrypoint that chains the systems below it.

use std::collections::BTreeMap;

use super::*;
use crate::answer::compose::{Answer, Kind, Layer, Page, PageItem, Tier};
use crate::memory::Halt;
use jojobot_domain::log::mail::Post;
use jojobot_domain::mailbox::visibility::{MailReader, MessageVisibility};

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
        let caller = match self.caller(args.sid.as_deref()) {
            Ok(caller) => caller,
            Err(refused) => return Ok(refused),
        };
        // **A page of no messages is refused**, as `search` refuses it: its pointer would repeat
        // the same call.
        if args.limit == Some(0) {
            return Ok(mailbox_blocked_body(
                "ListSent",
                "list_sent",
                "limit must be at least 1: it is the size of a page. Leave it off for the \
                 twenty newest, or send a larger limit.",
            ));
        }
        Halt::settle(self.sent(args, caller).await)
    }

    async fn sent(&self, args: ListSentArgs, caller: Option<Caller>) -> Result<Answer, Halt> {
        let given = |name: Option<String>| {
            name.map(|name| name.trim().to_string())
                .filter(|name| !name.is_empty())
        };
        // **Your own mail by default.** Another sender's is shown as far as the caller may read it.
        let own = caller.as_ref().map(|caller| caller.bot.to_string());
        let sender = given(args.sender).or(own).ok_or_else(session_unbound)?;
        // **The same refusal posting gives.** This verb answers "did my report land", so a typo
        // answered with a confident zero makes the sender write it again.
        let to = match given(args.to) {
            Some(to) => Some(self.addressee(&to).await?.addressee),
            None => None,
        };
        let bodies = args.include_bodies.unwrap_or(false);
        let limit = args.limit.map_or(DEFAULT_LIMIT, |limit| limit as usize);
        let offset = args.offset.map_or(0, |offset| offset as usize);
        let reader = self.mail_reader(caller.as_ref().map(|caller| &caller.bot))?;
        let sent = self
            .reads
            .mail(|post| Sent::of(&post, &sender, to.as_ref(), &reader, offset, limit));
        let sent = sent.map_err(crate::answer::lane_error)?;
        let rendered = sent.page.iter().map(|message| {
            if message.to.kind() == Some(EntityKind::PERSON) {
                return PageItem::new(private_listing_json(message));
            }
            let mut json = if bodies {
                message_json(message)
            } else {
                message_receipt_json(message, None)
            };
            if !reader.reads_all_of(&message.to) {
                withhold_notes(&mut json);
            }
            if !bodies {
                return PageItem::new(json);
            }
            // A body that does not fit alone is left out and flagged, as a receipt's is.
            let mut smaller = json.clone();
            elide_body(&mut smaller, &message.body);
            PageItem::new(json).degrade(smaller)
        });
        // **A message that cannot be read is not one that was never sent**, and nothing says who
        // sent it, so it is told by whose mail it is. Damage where the caller may not read is
        // counted over everybody's mail: counted for the one asked after, the number would say
        // whether theirs is the damaged one.
        let (seen, unseen): (Vec<_>, Vec<_>) = sent
            .damaged
            .into_iter()
            .partition(|(owner, _)| reader.reads_all_of(owner));
        let unreadable: Vec<_> = seen
            .into_iter()
            .filter(|(owner, _)| to.as_ref().is_none_or(|to| to == owner))
            .map(|(owner, ids)| serde_json::json!({ "mailbox": box_name(&owner), "ids": ids }))
            .collect();
        let core = serde_json::json!({
            "sender": sender,
            "mailbox": to.as_ref().map(box_name),
            "sent_total": sent.total,
            "withheld": sent.withheld,
            "unreadable": unreadable,
            "unreadable_note": "Unreadable messages in boxes you can see are not in the list above — \
                                it cannot tell who sent them. If one of yours is missing, it \
                                may be here, and a person has to repair it before any verb \
                                can act on it.",
            "unreadable_elsewhere": {
                "count": unseen.iter().map(|(_, ids)| ids.len()).sum::<usize>(),
                "note": "Unreadable messages in boxes you cannot see: only their number is \
                         told. One of them may be yours; a person has to repair it before \
                         any verb can act on it.",
            },
        });
        let page = Page {
            items: rendered.collect(),
            what: "messages",
            offset,
            limit,
            total: sent.total,
            not_shown: "not_shown",
            by_id: None,
        };
        let withheld = sent.withheld;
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

/// What one sender sent, as far as one reader may read it.
struct Sent {
    /// Newest first.
    page: Vec<Message>,
    total: usize,
    withheld: usize,
    damaged: BTreeMap<EntityId, Vec<MessageId>>,
}

impl Sent {
    fn of(
        post: &Post<'_>,
        sender: &str,
        to: Option<&EntityId>,
        reader: &MailReader,
        offset: usize,
        limit: usize,
    ) -> Self {
        let mut sent = post.sent_by(sender);
        sent.retain(|(owner, _)| to.is_none_or(|to| to == owner));
        let before = sent.len();
        sent.retain(|(_, letter)| post.seen_by(reader, letter) != MessageVisibility::Withheld);
        let page = sent
            .iter()
            .rev()
            .skip(offset)
            .take(limit)
            .filter_map(|(_, letter)| post.message(letter));
        Sent {
            page: page.collect(),
            total: sent.len(),
            withheld: before - sent.len(),
            damaged: post.damaged(),
        }
    }
}

/// **What the top of an answer says about reading bodies**, for the messages it
/// carries. Said once, beside the list: it is the same sentence for every
/// message, so carrying it on each one is most of the answer.
fn how_to_read_bodies(shown: &[&serde_json::Value]) -> String {
    let withheld = shown.iter().filter(|m| m["private"] == true).count();
    match (withheld, shown.len()) {
        (0, _) => BODIES_POINTER.to_string(),
        (all, total) if all == total => WITHHELD_POINTER.to_string(),
        _ => format!("{BODIES_POINTER}; the messages marked private stay out of it"),
    }
}

/// What the top of an answer says about reading bodies, for a list whose
/// messages can show one.
const BODIES_POINTER: &str = "call list_sent again with include_bodies: true — reading permitted \
                              bodies takes no delivery from anybody";

/// What it says instead for a list in which every message is to a person.
const WITHHELD_POINTER: &str = "no text of these messages is shown, however it is asked for: \
                                each is marked private";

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::with_args;
    use crate::harness::*;
    use crate::mailboxes::testing::*;
    use serde_json::json;

    /// **A listing counts the block it adds when it cuts, at every size of
    /// message.** Cutting adds `not_shown` to the answer after the messages are
    /// chosen. A fill that leaves room for the block and not for the key it rides
    /// under passes the ceiling by that key, but only when the messages add up
    /// inside that window, so the length of a body is swept in steps finer than
    /// the window. Both shapes of listing are swept: with bodies, and with the
    /// receipts that carry the pointer to them.
    #[test]
    fn a_listing_counts_the_block_it_adds_when_it_cuts_at_every_size_of_message() {
        let with = (100..=260).map(|len| (true, len));
        let sizes: Vec<_> = with.chain((1..=200).map(|len| (false, len))).collect();
        // Every size has a world of its own, so eight of them are swept at a time.
        std::thread::scope(|scope| {
            for part in 0..8 {
                let sizes = sizes.iter().skip(part).step_by(8).copied();
                scope.spawn(move || {
                    let runtime = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build();
                    let runtime = runtime.expect("a runtime");
                    sizes.for_each(|(bodies, len)| runtime.block_on(listed_at(bodies, len)));
                });
            }
        });
    }

    async fn listed_at(bodies: bool, body_len: usize) {
        let sent = 200;
        let jojobot = mailbox_handler();
        make_box(&jojobot, "lambda").await;
        for _ in 0..sent {
            send(&jojobot, "lambda", "otto", &"x".repeat(body_len)).await;
        }
        let args = json!({
            "limit": 1_000, "sender": "bot:otto", "include_bodies": bodies,
            "sid": as_bot(&jojobot, "otto"),
        });
        let body = json_of(&jojobot.call("list_sent", args).await.expect("list_sent ok"));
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

    /// **A page holds the window that was asked for**, newest first, beside the total.
    #[tokio::test]
    async fn a_page_of_sent_mail_holds_the_window_asked_for() {
        let jojobot = mailbox_handler();
        make_box(&jojobot, "lambda").await;
        for n in 0..10 {
            send(&jojobot, "lambda", "otto", &format!("report {n}")).await;
        }
        let sid = Some(as_bot(&jojobot, "otto"));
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
        assert_eq!(body["sent_total"], 10, "{body}");
        let served: Vec<_> = body["messages"]
            .as_array()
            .expect("messages")
            .iter()
            .map(|message| message["body"].as_str().expect("a body"))
            .collect();
        assert_eq!(served, ["report 4", "report 3"], "{body}");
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
        make_box(&jojobot, "lambda").await;
        for n in 0..3 {
            send(&jojobot, "lambda", "otto", &format!("kiln report {n}")).await;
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
                .call("list_sent", json!({"limit": 1_000,"offset": offset,"sender": "bot:otto","include_bodies": false,"sid": as_bot(jojobot, "otto")}))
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
            make_box(&jojobot, "lambda").await;
            for _ in 0..300 {
                send(&jojobot, "lambda", "otto", &"x".repeat(body_len)).await;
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
        make_box(&jojobot, "lambda").await;
        make_box(&jojobot, "kappa").await;
        send(&jojobot, "lambda", "otto", "the kiln slice is done").await;
        send(&jojobot, "kappa", "otto", "a note for somebody else").await;
        let theirs = send(&jojobot, "lambda", "delta", "not yours to see").await;

        let sent = json_of(
            &jojobot
                .call(
                    "list_sent",
                    json!({"sender": "bot:otto","sid": as_bot(&jojobot, "otto")}),
                )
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
        let pm = counts(&jojobot, "lambda").await;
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
                    .call(
                        "read_message",
                        json!({"message_id": theirs["id"].as_str().expect("an id").to_string(),// Asked of the box's OWN drainer, which is the only
// caller that can take delivery — and the only one whose
// `seen_before` answers the question being put here.
"sid": as_bot(&jojobot, "lambda")})
                    )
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
        make_box(&jojobot, "kappa").await;
        let sid = as_bot(&jojobot, "kappa");
        let straight = send(&jojobot, "kappa", "otto", "retired unread").await;
        let opened = send(&jojobot, "kappa", "otto", "opened by id").await;
        let straight_id = straight["id"].as_str().expect("an id").to_string();
        let opened_id = opened["id"].as_str().expect("an id").to_string();
        jojobot
            .call(
                "mark_processed",
                json!({"message_id": straight_id.clone(),"sid": sid.clone()}),
            )
            .await
            .expect("mark_processed ok");
        jojobot
            .call(
                "read_message",
                json!({"message_id": opened_id.clone(),"sid": sid}),
            )
            .await
            .expect("read_message ok");

        let sent = json_of(
            &jojobot
                .call(
                    "list_sent",
                    json!({"sender": "bot:otto","sid": as_bot(&jojobot, "otto")}),
                )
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
                .call(
                    "list_sent",
                    json!({"sender": "bot:otto","to": "epsilo","sid": as_bot(&jojobot, "otto")}),
                )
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
        make_box(&jojobot, "lambda").await;
        for n in 0..4 {
            send(&jojobot, "lambda", "otto", &format!("report {n}")).await;
        }

        let sent = json_of(
            &jojobot
                .call(
                    "list_sent",
                    json!({"limit": 2,"sid": as_bot(&jojobot, "otto")}),
                )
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
                .call("list_sent", json!({"sid": as_bot(&jojobot, "otto")}))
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
        make_box(&jojobot, "lambda").await;
        send(&jojobot, "lambda", "otto", "the kiln slice is done").await;

        let sent = json_of(
            &jojobot
                .call("list_sent", json!({"sender": "bot:otto","include_bodies": true,"sid": as_bot(&jojobot, "otto")}))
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
            .call(
                "add_entity",
                with_args(
                    crate::memory::testing::add_args("bot", "gamma", "gamma"),
                    json!({"aliases": ["Dev Two"]}),
                ),
            )
            .await
            .expect("add ok");

        let refused = json_of(
            &jojobot
                .call(
                    "list_sent",
                    json!({"sender": "bot:otto","to": "dev-two","sid": as_bot(&jojobot, "otto")}),
                )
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

    /// **Asking after the operator before any post lists nothing sent**: the
    /// true answer is an empty list, not a refusal that reads as if they were
    /// not the operator. The same question lists the message once it is sent.
    #[tokio::test]
    async fn asking_after_the_operator_before_any_post_lists_nothing_sent() {
        let jojobot = mailbox_handler();
        let sender = owning(&jojobot, "epsilon").await;
        name_the_operator(&jojobot, "milhouse").await;
        let ask = || async {
            json_of(
                &jojobot
                    .call(
                        "list_sent",
                        json!({"to": "person:milhouse","sid": sender.clone()}),
                    )
                    .await
                    .expect("an answer"),
            )
        };

        let before = ask().await;
        assert_ne!(before["status"], "blocked", "{before}");
        assert_eq!(before["count"], 0, "{before}");
        assert_eq!(before["messages"], serde_json::json!([]), "{before}");

        send(&jojobot, "person:milhouse", "epsilon", "for the operator").await;
        let after = ask().await;
        assert_eq!(after["count"], 1, "{after}");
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
                .call("list_sent", json!({"to": "person:lisa","sid": sender}))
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
        make_box(&jojobot, "lambda").await;
        let list = || async {
            json_of(
                &jojobot
                    .call("list_sent", json!({"sid": writer.clone()}))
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

        send(&jojobot, "lambda", "epsilon", "an ordinary report").await;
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
        make_box(&jojobot, "lambda").await;
        let writer = owning(&jojobot, "epsilon").await;
        send(&jojobot, "lambda", "epsilon", "an ordinary report").await;
        let listed = json_of(
            &jojobot
                .call("list_sent", json!({"sid": writer}))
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
                        .call(
                            "list_sent",
                            json!({"limit": 1000,"include_bodies": true,"sid": sid}),
                        )
                        .await
                        .expect("list_sent ok"),
                )
            }
        };
        // How much one message of a known body costs in a list.
        let probe = mailbox_handler();
        make_box(&probe, "lambda").await;
        let sid = owning(&probe, "otto").await;
        send(&probe, "lambda", "otto", &"x".repeat(500)).await;
        let listed = bodies(&probe, &sid).await;
        let probed = listed["messages"][0].to_string().chars().count() + 1;

        let one = 1_395usize;
        let body = "x".repeat(500 + one - probed);
        let jojobot = mailbox_handler();
        make_box(&jojobot, "lambda").await;
        let sid = owning(&jojobot, "otto").await;
        for _ in 0..25 {
            send(&jojobot, "lambda", "otto", &body).await;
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
            .call(
                "list_sent",
                json!({"limit": limit,"offset": offset,"sid": sid.to_string()}),
            )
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
        make_box(&jojobot, "lambda").await;
        send(&jojobot, "lambda", "otto", "report 0").await;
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
        make_box(&jojobot, "lambda").await;
        for n in 0..2 {
            send(&jojobot, "lambda", "otto", &format!("report {n}")).await;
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

    /// **Naming whom you wrote to never says that their mail is damaged.** Damage where
    /// the caller may not read is counted over all mail, so the count is the same whoever
    /// is named, and no id is told.
    #[tokio::test]
    async fn naming_a_recipient_never_says_that_its_mail_is_damaged() {
        let (jojobot, world) = mailbox_world();
        for name in ["pm", "marge", "bart"] {
            make_box(&jojobot, name).await;
        }
        world
            .beneath()
            .unreadable_mail(
                "bot:marge",
                &jojobot_domain::mailbox::MessageId("4213".into()),
                "its state cannot be read",
            )
            .await;
        let sid = as_bot(&jojobot, "pm");
        for to in [None, Some("bot:marge"), Some("bot:bart")] {
            let body = json_of(
                &jojobot
                    .call("list_sent", json!({"to": to, "sid": sid}))
                    .await
                    .expect("list_sent ok"),
            );
            assert_eq!(body["unreadable_elsewhere"]["count"], 1, "{to:?}: {body}");
            assert!(!body.to_string().contains("4213"), "{to:?}: {body}");
        }
    }
}

#[cfg(test)]
mod surface_tests;
