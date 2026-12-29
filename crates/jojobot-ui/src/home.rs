//! **The homepage and the page of a kind**, both listings of what the store
//! holds.
//!
//! The homepage is the root of the filesystem: a box for each kind that has
//! members (how many, the three written last, a link to all of them), the box of
//! what is due, and the top level below them. **jojobot ranks nothing here**: the
//! only order is when a thing was last written, or its handle.
//!
//! A thing's **last write** is the moment jojobot took in the newest claim on
//! it. It is read for every thing in one pass of the store's scan, so a page of
//! many things costs one read and not one for each.

use std::cell::OnceCell;
use std::collections::{BTreeMap, HashMap, HashSet};

use axum::{
    extract::{Path, Query, State},
    response::Response,
};
use jiff::Timestamp;
use jojobot_domain::memory::graph::ChildCounts;
use jojobot_domain::memory::{Entity, EntityId};
use jojobot_query_api::Moment;

use crate::PageState;
use crate::{org, pages, shell, tree};

/// Where the page of a kind lives: `/ui/kind/<kind>/`. It is no entity's path,
/// so the gate knows the prefix ([`crate::require_browser`]).
pub const KIND_PATH: &str = "/ui/kind/";

/// The most a kind's box shows of its members.
const SHOWN: usize = 3;

/// The viewer's choice of order for a listing: `?sort=name` (the default) or
/// `?sort=written`.
#[derive(Debug, Default, serde::Deserialize)]
pub struct Sort {
    #[serde(default)]
    sort: Option<String>,
}

impl Sort {
    fn by_write(&self) -> bool {
        self.sort.as_deref() == Some("written")
    }
}

/// **One moment's things, as one page reads them.**
pub(crate) struct Directory<'m> {
    pub(crate) state: &'m PageState,
    pub(crate) now: &'m Moment,
    pub(crate) rows: &'m [Entity],
    pub(crate) by_id: HashMap<&'m EntityId, &'m Entity>,
    /// Made by [`Self::day`], at most once for a page.
    day: OnceCell<Box<dyn Fn(Timestamp) -> String>>,
}

/// A thing that stands, as a listing shows it.
struct Line<'m> {
    row: &'m Entity,
    newest: Option<Timestamp>,
    inside: Option<ChildCounts>,
}

impl<'m> Directory<'m> {
    pub(crate) fn new(state: &'m PageState, now: &'m Moment, rows: &'m [Entity]) -> Self {
        let by_id = rows.iter().map(|row| (&row.id, row)).collect();
        Directory {
            state,
            now,
            rows,
            by_id,
            day: OnceCell::new(),
        }
    }

    /// [`day_of_in_the_instance_zone`], made at the first day the page shows.
    pub(crate) fn day(&self, at: Timestamp) -> String {
        let made = || Box::new(day_of_in_the_instance_zone(self.state, self.now)) as Box<_>;
        self.day.get_or_init(made)(at)
    }

    pub(crate) fn anchor(&self, row: &Entity, label: &str) -> String {
        tree::anchor(row, &self.by_id, label)
    }

    /// **The things that stand**, of one kind or of all, in handle order: not archived, not
    /// folded into another. Every count, box and listing here is made of these and no others.
    fn lines(&self, kind: Option<&str>) -> Vec<Line<'m>> {
        let mut lines: Vec<Line<'m>> = self
            .rows
            .iter()
            .filter(|row| row.browsable() && kind.is_none_or(|kind| row.kind.as_token() == kind))
            .map(|row| {
                let thing = self.now.found(&row.id);
                Line {
                    row,
                    newest: thing.as_ref().and_then(|thing| thing.ages().newest),
                    inside: thing.and_then(|thing| thing.counts()),
                }
            })
            .collect();
        lines.sort_by(|a, b| a.row.id.cmp(&b.row.id));
        lines
    }
}

/// **The day a moment fell on, in the operator's own zone**: UTC when the instance's record names
/// none, one this build cannot resolve, or cannot be read.
pub(crate) fn day_of_in_the_instance_zone(
    state: &PageState,
    now: &Moment,
) -> impl Fn(Timestamp) -> String + use<> {
    let frame = now.frame();
    let clock = state.clock;
    move |moment| clock.day_of(moment, &frame).to_string()
}

/// **Things in the order a listing is asked for**: by handle, or the thing
/// written last first with ties in handle order.
fn ordered<'a, 'm>(
    lines: impl IntoIterator<Item = &'a Line<'m>>,
    by_write: bool,
) -> Vec<&'a Line<'m>> {
    let mut lines: Vec<_> = lines.into_iter().collect();
    // They arrive in handle order and the sort is stable, so ties stay in it.
    if by_write {
        lines.sort_by_key(|line| std::cmp::Reverse(line.newest));
    }
    lines
}

/// **The listing table**: path, kind, how many things sit directly inside, and
/// the day of the last write.
///
/// `recall` counts only what sits directly inside, so a row says the whole subtree too when they
/// differ and never makes a deep branch look shallow.
fn listing(dir: &Directory<'_>, id: &str, lines: &[&Line<'_>]) -> String {
    let rows: Vec<Vec<(&str, String)>> = lines
        .iter()
        .map(|line| {
            let inside = line.inside.as_ref().map(|under| {
                if under.subtree > under.live {
                    format!(
                        "{}<span class=\"m\"> · {} in all</span>",
                        under.live, under.subtree
                    )
                } else {
                    under.live.to_string()
                }
            });
            let path = format!("{}/", line.row.id.as_str());
            vec![
                ("p", dir.anchor(line.row, &path)),
                ("k", pages::escape(line.row.kind.as_token())),
                ("n", inside.unwrap_or_else(|| "—".to_string())),
                ("d", line.newest.map_or("—".to_string(), |at| dir.day(at))),
            ]
        })
        .collect();
    shell::row_table(id, "fs", &["path", "kind", "inside", "last write"], &rows)
}

/// The sort links for a listing's heading.
fn sort_links(path: &str) -> String {
    format!(
        "<a href=\"{path}?sort=name\">sort by name</a> · <a href=\"{path}?sort=written\">by last write</a>"
    )
}

/// **One kind's box**: its name, how many stand, the three written last and the
/// way to all of them.
fn kind_box(dir: &Directory<'_>, kind: &str, members: &[&Line<'_>]) -> String {
    let newest = ordered(members.iter().copied(), true);
    let mut list = String::from("<ul>\n");
    for line in newest.iter().take(SHOWN) {
        list.push_str(&format!(
            "<li><span class=\"t\">{}</span><span class=\"m\">{}</span></li>\n",
            dir.anchor(line.row, &line.row.name),
            line.newest.map_or(String::new(), |at| dir.day(at)),
        ));
    }
    list.push_str("</ul>\n");
    let mut foot = format!(
        "<a href=\"{KIND_PATH}{}/\">all {}</a>",
        pages::escape(kind),
        members.len()
    );
    // The org chart is the bots' own way in.
    if kind == "bot" {
        foot.push_str(&format!(" · <a href=\"{}\">org chart</a>", org::PATH));
    }
    shell::boxed_as(
        &format!("kind-{kind}"),
        false,
        &pages::escape(kind),
        &members.len().to_string(),
        &format!("{list}<div class=\"foot\">{foot}</div>"),
    )
}

/// **The box of what is due**, from the due view run as its page runs it. A view
/// that cannot be run puts its words in the box instead.
fn due_box(dir: &Directory<'_>) -> String {
    match pages::answer_named_view(
        dir.state,
        dir.now,
        Some(dir.rows),
        "view:due",
        &BTreeMap::new(),
    ) {
        Err(why) => shell::boxed_as("due", true, "due", "", &why),
        Ok(answer) => {
            let mut list = String::from("<ul>\n");
            for found in &answer.found {
                list.push_str(&format!(
                    "<li><span class=\"t\">{}</span></li>\n",
                    dir.anchor(&found.thing.row, &found.thing.row.name),
                ));
            }
            list.push_str("</ul>\n");
            shell::boxed_as(
                "due",
                true,
                "due",
                &answer.found.len().to_string(),
                &match answer.found.is_empty() {
                    true => "<p>Nothing is due.</p>".to_string(),
                    false => list,
                },
            )
        }
    }
}

/// **Everything the homepage lists**: the roots, the kind boxes and the due box.
pub(crate) fn body(dir: &Directory<'_>, roots: &HashSet<&EntityId>, sort: &Sort) -> String {
    let lines = dir.lines(None);
    let mut kinds: BTreeMap<&str, Vec<&Line<'_>>> = BTreeMap::new();
    for line in &lines {
        kinds
            .entry(line.row.kind.as_token())
            .or_default()
            .push(line);
    }
    let mut boxes: Vec<String> = kinds
        .iter()
        .map(|(kind, members)| kind_box(dir, kind, members))
        .collect();
    boxes.push(due_box(dir));

    let top = lines.iter().filter(|line| roots.contains(&line.row.id));
    let roots = ordered(top, sort.by_write());
    let note = format!("top level · {} things · {}", roots.len(), sort_links("/"));
    let table = listing(dir, "roots", &roots);
    format!(
        "{}\n{}",
        shell::grid(&boxes),
        shell::boxed_as("top", false, "/", &note, &table)
    )
}

/// `/ui/kind/<kind>/` — every thing of one kind that stands, in the shell. A kind
/// nothing holds has no page.
pub(crate) async fn kind_page(
    State(state): State<PageState>,
    Path(kind): Path<String>,
    Query(sort): Query<Sort>,
) -> Response {
    let now = state.queries.moment();
    let rows = now.listed(None);
    let dir = Directory::new(&state, &now, &rows);
    let members = dir.lines(Some(&kind));
    if members.is_empty() {
        return pages::not_found();
    }
    let here = format!("{KIND_PATH}{}/", pages::escape(&kind));
    let members = ordered(&members, sort.by_write());
    let note = format!("{} things · {}", members.len(), sort_links(&here));
    let table = listing(&dir, "things", &members);
    pages::html(&shell::page(
        &format!("Every {kind}"),
        "",
        &shell::boxed_as("kind", false, &pages::escape(&kind), &note, &table),
    ))
}
