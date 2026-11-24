//! Whether a real use case is reachable at all — not whether a part behaves.
//!
//! Run through the served surface as a real client, because the last field
//! failure was invisible to every in-process test.
//!
//! What cannot be done yet is commented out in place, marked `// GAP —`. Those
//! blocks are the roadmap's raw material. A story that runs clean tells us less
//! than one that stops.
//!
//! Handles come from the fixture roster, which scans commented-out code too.

// The issuer and the login round trip, shared with the listing's own suite:
// one story reads the operator's page, and it logs in the way a browser does.
mod support;

// A test target's root file does not get the `foo.rs` + `foo/` convention, so
// the folder is named explicitly.
#[path = "user_stories/a_nickname_beside_its_full_name.rs"]
mod a_nickname_beside_its_full_name;
/// "Is this value still good?" — the day the store learned a thing, and the day
/// of a value older than the thing.
/// The claim a retraction, a fold, a restore, a role move or a due clear leaves
/// names the run that made it.
#[path = "user_stories/acting_session.rs"]
mod acting_session;
#[path = "user_stories/age_of_a_value.rs"]
mod age_of_a_value;
#[path = "user_stories/amend_beats.rs"]
mod amend_beats;
#[path = "user_stories/an_answer_asked_today_is_written_today.rs"]
mod an_answer_asked_today_is_written_today;
/// An outside app records a deploy event; a colleague finds it, sees who recorded
/// it, cannot rewrite it, and a retry writes nothing.
#[path = "user_stories/app_deploy_events.rs"]
mod app_deploy_events;
#[path = "user_stories/archive_keeps_details.rs"]
mod archive_keeps_details;
#[path = "user_stories/archive_reason_is_the_engines.rs"]
mod archive_reason_is_the_engines;
#[path = "user_stories/archiving.rs"]
mod archiving;
#[path = "user_stories/around_a_day.rs"]
mod around_a_day;
/// A run that is not happening now, and the day it says it is in.
#[path = "user_stories/backdated.rs"]
mod backdated;
#[path = "user_stories/bikes.rs"]
mod bikes;
#[path = "user_stories/boot.rs"]
mod boot;
/// A boot names the recovery read for mail delivered and never finished.
#[path = "user_stories/boot_owed_mail.rs"]
mod boot_owed_mail;
#[path = "user_stories/bot_home.rs"]
mod bot_home;
/// A bot's box counted by the bot itself, through the served verb.
#[path = "user_stories/box_as.rs"]
mod box_as;
/// A cold session numbers a collection, asks a view and repeats a write from served text alone.
#[path = "user_stories/capabilities_from_served_text.rs"]
mod capabilities_from_served_text;
#[path = "user_stories/card_number.rs"]
mod card_number;
#[path = "user_stories/carried_role.rs"]
mod carried_role;
#[path = "user_stories/catching_up.rs"]
mod catching_up;
#[path = "user_stories/chain_of_trust.rs"]
mod chain_of_trust;
#[path = "user_stories/challenge.rs"]
mod challenge;
#[path = "user_stories/chart.rs"]
mod chart;
/// A rule settled by reading it at its address, not by taking somebody's word.
#[path = "user_stories/citing.rs"]
mod citing;
#[path = "user_stories/clearing_a_key.rs"]
mod clearing_a_key;
#[path = "user_stories/clearing_a_key_with_an_empty_value.rs"]
mod clearing_a_key_with_an_empty_value;
#[path = "user_stories/closing_mail.rs"]
mod closing_mail;
#[path = "user_stories/colleagues.rs"]
mod colleagues;
/// A write the store took is answered as done when what reads it cannot follow.
#[path = "user_stories/commit_then_refresh_fails.rs"]
mod commit_then_refresh_fails;
/// A run that reports its context was compacted is taught and shown afresh and
/// keeps its key.
#[path = "user_stories/compaction.rs"]
mod compaction;
/// The days jojobot computes for a loop can be asked of every kind.
#[path = "user_stories/computed_dates.rs"]
mod computed_dates;
#[path = "user_stories/container_decisions.rs"]
mod container_decisions;
/// How big an answer is allowed to get, and what a list does at the edge.
#[path = "user_stories/contract_answer_ceiling.rs"]
mod contract_answer_ceiling;
/// How much the boot may weigh, and what it names when it leaves something out.
#[path = "user_stories/contract_boot_budget.rs"]
mod contract_boot_budget;
/// A claim must fit one ordinary answer, or it is refused when written.
#[path = "user_stories/contract_claim_room.rs"]
mod contract_claim_room;
/// A container of sixty decisions stays under the ceiling and says how to read on.
#[path = "user_stories/contract_container_decisions.rs"]
mod contract_container_decisions;
/// How much a standard boot and a standard records read may weigh.
#[path = "user_stories/contract_lean_defaults.rs"]
mod contract_lean_defaults;
/// The line a write ends with when it sets a due moment.
#[path = "user_stories/contract_owed_receipt.rs"]
mod contract_owed_receipt;
#[path = "user_stories/contract_session_edges.rs"]
mod contract_session_edges;
/// What a story begins with: one call starts it and opens the one first session.
#[path = "user_stories/contract_story_begin.rs"]
mod contract_story_begin;
/// What ends a story: a dropped story stops its server, and a failure still fails.
#[path = "user_stories/contract_story_drop.rs"]
mod contract_story_drop;
#[path = "user_stories/contracts.rs"]
mod contracts;
#[path = "user_stories/coordinating.rs"]
mod coordinating;
/// Whether a record was always right, or was wrong and got fixed.
#[path = "user_stories/corrected.rs"]
mod corrected;
/// A read of a missing document opens as a read does, and the first capture
/// names all three corrections.
#[path = "user_stories/corrections_and_a_missing_document.rs"]
mod corrections_and_a_missing_document;
#[path = "user_stories/counting.rs"]
mod counting;
#[path = "user_stories/creating_with_fields.rs"]
mod creating_with_fields;
#[path = "user_stories/curveball.rs"]
mod curveball;
#[path = "user_stories/dead_handle.rs"]
mod dead_handle;
/// Defrag marks several things reviewed in one call and reads its queue by container.
#[path = "user_stories/defrag_bulk_review.rs"]
mod defrag_bulk_review;
/// A key that stopped opening its run says what is in flight.
/// Defrag's queue: what another bot wrote since defrag last looked.
#[path = "user_stories/defrag_review_queue.rs"]
mod defrag_review_queue;
/// Defrag ships with jojobot: charter, one-liner and manager from the first day.
#[path = "user_stories/defrag_ships.rs"]
mod defrag_ships;
#[path = "user_stories/degraded.rs"]
mod degraded;
/// One thing filed twice, put back together — and what a repair costs.
/// A markdown file held by section, put whole and read back whole.
#[path = "user_stories/document_edges.rs"]
mod document_edges;
#[path = "user_stories/document_merge.rs"]
mod document_merge;
/// A document's page reads as the document, and what a section holds is never markup.
#[path = "user_stories/document_page.rs"]
mod document_page;
#[path = "user_stories/documents.rs"]
mod documents;
#[path = "user_stories/documents_seams.rs"]
mod documents_seams;
#[path = "user_stories/documents_testimony_append.rs"]
mod documents_testimony_append;
#[path = "user_stories/dsl.rs"]
mod dsl;
#[path = "user_stories/duplicates.rs"]
mod duplicates;
/// A thing that ended stops being owed and keeps its date.
#[path = "user_stories/ending_what_is_owed.rs"]
mod ending_what_is_owed;
#[path = "user_stories/entitlements.rs"]
mod entitlements;
/// A thing's own writes: what it was called before, and which run changed it.
#[path = "user_stories/entity_history.rs"]
mod entity_history;
/// The first claim on a bot made with settings is found by a default search.
#[path = "user_stories/first_claim_found.rs"]
mod first_claim_found;
#[path = "user_stories/first_post.rs"]
mod first_post;
#[path = "user_stories/folded_bot_box.rs"]
mod folded_bot_box;
/// A call that left a required argument off, and what it is told to send.
#[path = "user_stories/forgotten_arguments.rs"]
mod forgotten_arguments;
/// A trace asked by a name the thing no longer wears.
#[path = "user_stories/former_handle_history.rs"]
mod former_handle_history;
#[path = "user_stories/gigs.rs"]
mod gigs;
#[path = "user_stories/handover.rs"]
mod handover;
#[path = "user_stories/handshake.rs"]
mod handshake;
#[path = "user_stories/investigating.rs"]
mod investigating;
/// The three loops a person actually keeps, and the one with no cadence.
#[path = "user_stories/keeping_up.rs"]
mod keeping_up;
/// What a record pointed at and stood for at each write of it.
#[path = "user_stories/kept_marks.rs"]
mod kept_marks;
/// A question over the values things hold, answered from the values kept by key.
#[path = "user_stories/keys_by_value.rs"]
mod keys_by_value;
/// A listing leads with each claim; details come when asked.
#[path = "user_stories/lean_defaults.rs"]
mod lean_defaults;
#[path = "user_stories/lean_receipts.rs"]
mod lean_receipts;
/// A read names the keys of each record, and a page holds at most `limit`.
#[path = "user_stories/lean_records.rs"]
mod lean_records;
/// A merge in the history of the survivor and of the children it moved.
#[path = "user_stories/merge_history.rs"]
mod merge_history;
/// Each change of state a message went through, and the run that made it.
#[path = "user_stories/message_history.rs"]
mod message_history;
#[path = "user_stories/misspelt_parent.rs"]
mod misspelt_parent;
#[path = "user_stories/override_reason.rs"]
mod override_reason;
/// A run taken over by its name is taught and shown afresh; a wrap code is not.
#[path = "user_stories/picked_up_by_name.rs"]
mod picked_up_by_name;
/// What a run's key, its retired key and its pick-up mark do across a restart.
#[path = "user_stories/restart_durability.rs"]
mod restart_durability;
#[path = "user_stories/role_takeover.rs"]
mod role_takeover;
#[path = "user_stories/session_edges.rs"]
mod session_edges;
#[path = "user_stories/session_key.rs"]
mod session_key;
#[path = "user_stories/supplied_name.rs"]
mod supplied_name;
/// A key set on a record the software ships is found by that key.
#[path = "user_stories/supplied_search.rs"]
mod supplied_search;
#[path = "user_stories/supplied_sets.rs"]
mod supplied_sets;
#[path = "user_stories/two_shared_words.rs"]
mod two_shared_words;
#[path = "user_stories/waiting_on_work.rs"]
mod waiting_on_work;

/// A manager asks for a bot by a request only its bound app reports on.
#[path = "user_stories/bot_request.rs"]
mod bot_request;
#[path = "user_stories/bulk_capture_notes.rs"]
mod bulk_capture_notes;
/// A bulk capture delivers every note its items earned, once.
#[path = "user_stories/bulk_review_mark.rs"]
mod bulk_review_mark;
/// A bot is told when another identity rewrites its charter.
#[path = "user_stories/charter_changed.rs"]
mod charter_changed;
#[path = "user_stories/declare_type_needs_a_session.rs"]
mod declare_type_needs_a_session;
#[path = "user_stories/finished_on_any_kind.rs"]
mod finished_on_any_kind;
#[path = "user_stories/folded_mail_texts.rs"]
mod folded_mail_texts;
/// "I kept editing the old handle after the two things were put together."
#[path = "user_stories/folded_row_writes.rs"]
mod folded_row_writes;
/// "If the person changes in the meantime, show me what's updated."
#[path = "user_stories/held_changed.rs"]
mod held_changed;
#[path = "user_stories/kitchensink.rs"]
mod kitchensink;
#[path = "user_stories/labels.rs"]
mod labels;
/// A type step is said once whatever the length of the type's name and keys.
#[path = "user_stories/ledger_keys_fit_the_store.rs"]
mod ledger_keys_fit_the_store;
/// Many entries or many ticks go onto a list in one call.
#[path = "user_stories/list_bulk.rs"]
mod list_bulk;
#[path = "user_stories/list_bulk_due.rs"]
mod list_bulk_due;
/// One item of a list key added or taken off without resending the rest.
#[path = "user_stories/list_delta.rs"]
mod list_delta;
/// A work item is not set done while a list hung on it has an open entry.
#[path = "user_stories/list_done_gate.rs"]
mod list_done_gate;
/// A linked list entry shows the state of the work it points at.
#[path = "user_stories/list_linked.rs"]
mod list_linked;
/// A moved list entry holds its place until it is next ticked.
#[path = "user_stories/list_moves.rs"]
mod list_moves;
#[path = "user_stories/list_named_card.rs"]
mod list_named_card;
/// Entries that hold one order key read by claim number.
#[path = "user_stories/list_order_ties.rs"]
mod list_order_ties;
/// A list of any size reads within the ceiling and pages its entries.
#[path = "user_stories/list_paging.rs"]
mod list_paging;
#[path = "user_stories/list_placement_keys.rs"]
mod list_placement_keys;
/// A plan is a list for a day or a week, and says what that period holds.
#[path = "user_stories/list_plans.rs"]
mod list_plans;
/// A bundling work reads how far along it is from the work its list links.
#[path = "user_stories/list_progress.rs"]
mod list_progress;
/// A list write's receipt does not blame the caller for the keys the server minted.
#[path = "user_stories/list_receipts.rs"]
mod list_receipts;
#[path = "user_stories/list_sent_unreadable_elsewhere.rs"]
mod list_sent_unreadable_elsewhere;
/// A tick that changes nothing is refused, and an unknown tick setting is too.
#[path = "user_stories/list_tick_edges.rs"]
mod list_tick_edges;
/// The text that makes a list says which setting fits and how to tick.
#[path = "user_stories/list_tick_text.rs"]
mod list_tick_text;
/// Reading a list says how far along it is by its own ticks.
#[path = "user_stories/list_ticked.rs"]
mod list_ticked;
/// A tick on a list entry does what the list is for.
#[path = "user_stories/list_ticks.rs"]
mod list_ticks;
/// One saved question lists every list and how far along each is.
#[path = "user_stories/list_view.rs"]
mod list_view;
/// "Will my client be told when jojobot's tools change?" — a listen on the newest
/// revision is acknowledged for the tool list and held open.
#[path = "user_stories/listening.rs"]
mod listening;
/// A list is ordered entries on the thing it is about.
#[path = "user_stories/lists.rs"]
mod lists;
/// A bot's mail is finished only by that bot.
#[path = "user_stories/mail_finished_by_its_owner.rs"]
mod mail_finished_by_its_owner;
#[path = "user_stories/mail_visible_down_the_chart.rs"]
mod mail_visible_down_the_chart;
#[path = "user_stories/mentioning.rs"]
mod mentioning;
/// A merge refusal's advice to archive the claim that sets a ceiling is advice the archive honours.
#[path = "user_stories/merge_writers.rs"]
mod merge_writers;
#[path = "user_stories/moving.rs"]
mod moving;
#[path = "user_stories/my_past_runs.rs"]
mod my_past_runs;
/// The operator names a view the software ships, and every read answers to the name.
#[path = "user_stories/naming_a_shipped_view.rs"]
mod naming_a_shipped_view;
/// A container numbers what it holds, and a member is found by its number.
#[path = "user_stories/numbered_collections.rs"]
mod numbered_collections;
/// A numbered address links its member in a message, a beat and a document.
#[path = "user_stories/numbered_mentions.rs"]
mod numbered_mentions;
/// The boot names the operator, and what waits on them is one read away.
#[path = "user_stories/operator.rs"]
mod operator;
/// Any bot names the operator while nobody is named; then only the chart's head.
#[path = "user_stories/operator_key.rs"]
mod operator_key;
/// A bot leaves the operator a message, and no bot can read it back.
#[path = "user_stories/operators_mailbox.rs"]
mod operators_mailbox;
/// A message in the operator's mailbox reaches their phone.
#[path = "user_stories/operators_phone.rs"]
mod operators_phone;
/// A write says what it made owed, in the answer to the write.
#[path = "user_stories/owed_receipt.rs"]
mod owed_receipt;
/// A thing whose schedule cannot be read is still owed, and says why.
#[path = "user_stories/owed_unreadable.rs"]
mod owed_unreadable;
#[path = "user_stories/page_bookkeeping_keys.rs"]
mod page_bookkeeping_keys;
#[path = "user_stories/page_defects.rs"]
mod page_defects;
#[path = "user_stories/paragraphs.rs"]
mod paragraphs;
/// A project says it has parts and a leaf says nothing.
#[path = "user_stories/parent_or_leaf.rs"]
mod parent_or_leaf;
/// An edit names the words to change, and only that span changes.
#[path = "user_stories/partial_edit.rs"]
mod partial_edit;
#[path = "user_stories/party.rs"]
mod party;
#[path = "user_stories/pets.rs"]
mod pets;
/// The views the software ships for work, asked by name with one project.
#[path = "user_stories/premade_views.rs"]
mod premade_views;
/// A server acting out a day, and the day it fills in when nobody types one.
#[path = "user_stories/pretending.rs"]
mod pretending;
/// What a project's dates, decisions and questions are written as.
#[path = "user_stories/projects.rs"]
mod projects;
#[path = "user_stories/promises.rs"]
mod promises;
#[path = "user_stories/quarantining.rs"]
mod quarantining;
#[path = "user_stories/quiet_answers.rs"]
mod quiet_answers;
/// A bot that quotes the operator quotes a record.
#[path = "user_stories/quoting_the_operator.rs"]
mod quoting_the_operator;
#[path = "user_stories/reading_records_by_address.rs"]
mod reading_records_by_address;
#[path = "user_stories/ready.rs"]
mod ready;
/// The assistant asks recall to count what sits under each object.
#[path = "user_stories/recall_counted.rs"]
mod recall_counted;
/// A recall that leaves prose out says so once.
#[path = "user_stories/recall_elisions.rs"]
mod recall_elisions;
/// The assistant asks recall for the roots of the tree.
#[path = "user_stories/recall_roots.rs"]
mod recall_roots;
#[path = "user_stories/recall_unreadable.rs"]
mod recall_unreadable;
#[path = "user_stories/receipt_to_a_person.rs"]
mod receipt_to_a_person;
#[path = "user_stories/receipts.rs"]
mod receipts;
#[path = "user_stories/refusal_words.rs"]
mod refusal_words;
#[path = "user_stories/refusals_name_real_routes.rs"]
mod refusals_name_real_routes;
/// A refusal names the argument of the verb called; a receipt means a settled claim.
#[path = "user_stories/refusals_name_what_the_verb_takes.rs"]
mod refusals_name_what_the_verb_takes;
#[path = "user_stories/request_id_repeat_waits.rs"]
mod request_id_repeat_waits;
#[path = "user_stories/request_ids.rs"]
mod request_ids;
#[path = "user_stories/request_ids_in_parts.rs"]
mod request_ids_in_parts;
/// A write that stopped after its first part is told from why the next part
/// stopped whether a resend finishes it.
#[path = "user_stories/resend_advice.rs"]
mod resend_advice;
/// An inference rewritten by another run stays an inference; observation and testimony still ask or refuse.
#[path = "user_stories/rewrite_keeps_inference.rs"]
mod rewrite_keeps_inference;
/// A rhythm recurs on the calendar, written as an RFC 5545 rule.
#[path = "user_stories/rhythm_calendar.rs"]
mod rhythm_calendar;
#[path = "user_stories/rhythms.rs"]
mod rhythms;
#[path = "user_stories/role_owner.rs"]
mod role_owner;
#[path = "user_stories/role_requires_agent.rs"]
mod role_requires_agent;
#[path = "user_stories/rule_seats.rs"]
mod rule_seats;
/// What a run changed, and what an entry said before it was corrected.
#[path = "user_stories/run_history.rs"]
mod run_history;
/// A write is never stamped before the run that made it.
#[path = "user_stories/run_start.rs"]
mod run_start;
/// Search keeps the archive below the live claims, like a mail client.
#[path = "user_stories/search_like_a_mail_client.rs"]
mod search_like_a_mail_client;
/// A claim that sets keys on its thing from a bag of its own.
#[path = "user_stories/set_again.rs"]
mod set_again;
#[path = "user_stories/setting.rs"]
mod setting;
/// An empty search names what shares a word with it.
#[path = "user_stories/shared_word.rs"]
mod shared_word;
/// One charter, and a session never learns which half the build supplied.
#[path = "user_stories/shipping.rs"]
mod shipping;
/// The skills' worked calls, sent as printed.
#[path = "user_stories/skill_calls.rs"]
mod skill_calls;
/// The first act a skill covers, done without having read the skill, offers it once.
#[path = "user_stories/skill_offer.rs"]
mod skill_offer;
#[path = "user_stories/sourcing.rs"]
mod sourcing;
#[path = "user_stories/spotlight.rs"]
mod spotlight;
/// An edit made against a revision the claim has moved past is refused.
#[path = "user_stories/stale_edit.rs"]
mod stale_edit;
#[path = "user_stories/stale_handle.rs"]
mod stale_handle;
#[path = "user_stories/stated_day_sweep.rs"]
mod stated_day_sweep;
#[path = "user_stories/statusbar.rs"]
mod statusbar;
#[path = "user_stories/superseding.rs"]
mod superseding;
#[path = "user_stories/synthesis.rs"]
mod synthesis;
#[path = "user_stories/talkingpast.rs"]
mod talkingpast;
/// Words the operator said are not rewritten in place by a later run.
#[path = "user_stories/testimony.rs"]
mod testimony;
/// What a testimony claim says includes its details.
#[path = "user_stories/testimony_details.rs"]
mod testimony_details;
#[path = "user_stories/thought_authorship.rs"]
mod thought_authorship;
#[path = "user_stories/thought_room.rs"]
mod thought_room;
/// Only a bot above the bots that write into a thread sets its ceiling.
#[path = "user_stories/thread_ceiling.rs"]
mod thread_ceiling;
/// A thread puts its standing decisions before the research around them.
#[path = "user_stories/thread_decisions.rs"]
mod thread_decisions;
/// A thread holds three live records unless it sets its own number.
#[path = "user_stories/thread_records.rs"]
mod thread_records;
/// One claim, two runs, two zones — and both answers are right.
#[path = "user_stories/timezones.rs"]
mod timezones;
/// Two people take turns at a chore: a key that comes back to an earlier person is told where turns live.
#[path = "user_stories/turns_on_a_key.rs"]
mod turns_on_a_key;
/// A claim reads its settings and its own labels apart; one call moves a label.
#[path = "user_stories/two_bags.rs"]
mod two_bags;
/// An outside controller sees which bots have mail waiting and since when.
#[path = "user_stories/watchbot_mailbox_counts.rs"]
mod watchbot_mailbox_counts;
/// An outside controller reads a working card, records what it saw on a role and
/// pages the operator, as itself, through the app API's unstable tier.
#[path = "user_stories/watchbot_three_calls.rs"]
mod watchbot_three_calls;
#[path = "user_stories/working_on.rs"]
mod working_on;
/// A piece of work's page names the bots working on it, rolled up to its project.
#[path = "user_stories/working_on_page.rs"]
mod working_on_page;
#[path = "user_stories/writer_identity.rs"]
mod writer_identity;

#[path = "user_stories/a_claim_naming_another_thing.rs"]
mod a_claim_naming_another_thing;
/// Done is always strict: refused over an open need, landed by a token and a reason.
#[path = "user_stories/done_strict_over_needs.rs"]
mod done_strict_over_needs;
#[path = "user_stories/leftovers.rs"]
mod leftovers;
/// What a run cost, the days it was served on, and what it called and was refused.
#[path = "user_stories/release_notes.rs"]
mod release_notes;
#[path = "user_stories/run_cost.rs"]
mod run_cost;
/// A boot argument beside a skill fetch is refused by name, never dropped.
#[path = "user_stories/skill_beside_bot.rs"]
mod skill_beside_bot;
/// A skill scoped to one bot is listed for that bot only; a fetch by name answers all.
#[path = "user_stories/skill_scope.rs"]
mod skill_scope;
/// The pages the operator opens: the homepage, the org chart, a kind's page and
/// the search box, over a store bots filled.
#[path = "user_stories/the_operators_window.rs"]
mod the_operators_window;
/// A trip is a kind the software ships, not a type somebody declared.
#[path = "user_stories/trip_kind.rs"]
mod trip_kind;
/// Declaring a counter over a key things already hold asks first.
#[path = "user_stories/type_folds.rs"]
mod type_folds;
/// A type's `must` turns a claim away when its fields do not meet the rule.
#[path = "user_stories/type_must.rs"]
mod type_must;
#[path = "user_stories/typed_address_kinds.rs"]
mod typed_address_kinds;
#[path = "user_stories/typed_address_views.rs"]
mod typed_address_views;
#[path = "user_stories/typing.rs"]
mod typing;
/// A run of things of one type missing the same keys is told what they lack once.
#[path = "user_stories/unlocks_once_per_type.rs"]
mod unlocks_once_per_type;
#[path = "user_stories/unprompted.rs"]
mod unprompted;
#[path = "user_stories/unsourced.rs"]
mod unsourced;
#[path = "user_stories/unsure.rs"]
mod unsure;
/// An upgrade takes back the rows the binary owns and no longer ships.
#[path = "user_stories/upgrading.rs"]
mod upgrading;
/// What each bot's runs add up to, week by week, and who may read it.
#[path = "user_stories/usage.rs"]
mod usage;
/// Which tools each bot called and was refused on, in the same weeks.
#[path = "user_stories/usage_calls.rs"]
mod usage_calls;
/// A read that finds no week of usage names the read that lists the weeks.
#[path = "user_stories/usage_dead_ends.rs"]
mod usage_dead_ends;
/// How much each bot was served each day, in the same weeks.
#[path = "user_stories/usage_served.rs"]
mod usage_served;
#[path = "user_stories/usage_unreadable_owner.rs"]
mod usage_unreadable_owner;
/// A question you ask by name, whether the software shipped it or you did.
/// A view is a saved recall with typed inputs: asked by name, filled, refused plainly.
#[path = "user_stories/view_inputs.rs"]
mod view_inputs;
#[path = "user_stories/views.rs"]
mod views;
#[path = "user_stories/vocabulary.rs"]
mod vocabulary;
/// A write's receipt says what the write changed, so the caller never reads it again.
#[path = "user_stories/what_a_write_changed.rs"]
mod what_a_write_changed;
#[path = "user_stories/what_a_write_unlocks.rs"]
mod what_a_write_unlocks;
#[path = "user_stories/whats_next.rs"]
mod whats_next;
/// A whole read of a kind is told, once, that one `where` would have asked directly.
#[path = "user_stories/where_on_a_broad_read.rs"]
mod where_on_a_broad_read;
/// Which things, said in one line: `where`, its scope, its order and its refusals.
#[path = "user_stories/where_refusals.rs"]
mod where_refusals;
#[path = "user_stories/which_things.rs"]
mod which_things;
/// A wrap hands back a code that reopens the run for one last change.
#[path = "user_stories/wrap_code.rs"]
mod wrap_code;

#[path = "user_stories/contract_lean_receipts.rs"]
mod contract_lean_receipts;

#[path = "user_stories/contract_read_is_writable.rs"]
mod contract_read_is_writable;
#[path = "user_stories/contract_receipt_notes.rs"]
mod contract_receipt_notes;

#[path = "user_stories/contract_token_saving.rs"]
mod contract_token_saving;

#[path = "user_stories/contract_served_text.rs"]
mod contract_served_text;
