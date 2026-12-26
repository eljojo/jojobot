//! One browser UI test binary shares its issuer and browser helpers across the area.

mod html_assertions;
#[path = "../support/served_tools.rs"]
mod served_tools;
#[path = "../support/mod.rs"]
mod support;
#[path = "../ui.rs"]
mod ui;
mod ui_bot_pages;
mod ui_client_id_is_not_the_audience;
mod ui_home;
mod ui_node_pages;
mod ui_operator_mail;
mod ui_org;
mod ui_pages_as_they_stand;
mod ui_project_pages;
mod ui_rhythm_pages;
mod ui_search_query;
mod ui_shell;
mod ui_thread_pages;
mod ui_topic_pages;
mod ui_view_query;
#[path = "../support/ui_views.rs"]
mod ui_views;
mod ui_work_pages;
