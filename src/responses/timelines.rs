use std::collections::HashSet;

use super::{
	NetworkResponseContext,
	helpers::{merge_status_snapshots, summarize_api_error},
	lists,
};
use crate::{
	AppState, UiCommand,
	mastodon::{SearchResults, SearchType, Status},
	network::{TimelineData, fetch_newest, fetch_thread, fetch_timeline},
	read_position::{MAX_RESTORE_PAGES, is_older},
	timeline::{Timeline, TimelineEntry, TimelineType},
	ui::{
		commands::{Requests, deferred},
		dialogs,
		menu::update_menu_labels,
		timeline_view::update_active_timeline_ui,
	},
};

/// Loads a page of `timeline_type`, the newest unless `max_id` asks for the posts older than it,
/// then shows it in the open timeline.
pub fn fetch(requests: &Requests, timeline_type: TimelineType, limit: Option<u32>, max_id: Option<String>) {
	let (asked, asked_max_id) = (timeline_type.clone(), max_id.clone());
	requests.request(
		move |client, token| fetch_timeline(client, token, &asked, limit, asked_max_id.as_deref()),
		move |ctx, result| match result {
			Ok(data) => loaded(ctx, &timeline_type, data, max_id.as_deref()),
			Err(err) => load_failed(ctx, &timeline_type, &err, max_id.is_some()),
		},
	);
}

/// Loads the newest posts of `timeline_type`, going back to ones it already has, if there's an account to load them
/// for. A timeline with none gets as many as the user asked for.
pub fn refresh(state: &mut AppState, timeline_type: TimelineType) {
	let Some(requests) = state.requests() else { return };
	let limit = Some(u32::from(state.config.fetch_limit));
	let (known, fills_gap) = state
		.timeline_manager
		.get_mut(&timeline_type)
		.map(|timeline| (timeline.start_catching_up(), timeline.catching_up.is_some()))
		.unwrap_or_default();
	// Whatever arrives between this and the stream coming up is missed, even if it's up by the answer.
	let was_down = stream_down(state, &timeline_type);
	let asked = timeline_type.clone();
	let wanted = known.clone();
	requests.request(
		move |client, token| fetch_newest(client, token, &asked, limit, &wanted),
		move |ctx, result| match result {
			Ok((data, complete)) => {
				loaded(ctx, &timeline_type, data, None);
				if let Some(timeline) = ctx.state.timeline_manager.get_mut(&timeline_type) {
					if fills_gap {
						timeline.catching_up = None;
					}
					if was_down && timeline.catching_up.is_none() {
						timeline.missed_since = Some(known.union(&timeline.seen).cloned().collect());
					}
				}
				if was_down && !stream_down(ctx.state, &timeline_type) {
					refresh(ctx.state, timeline_type.clone());
				}
				// The public timelines can move faster than they load, so something is always missing from them.
				if !complete && timeline_type.keeps_position() {
					ctx.announce(&format!(
						"{}: too many new posts to load them all, so some are missing",
						timeline_type.display_name()
					));
				}
			}
			Err(err) => load_failed(ctx, &timeline_type, &err, false),
		},
	);
}

/// Whether new posts aren't arriving in `timeline_type`, which would get them from a stream.
fn stream_down(state: &AppState, timeline_type: &TimelineType) -> bool {
	timeline_type.fed_by(state.current_user_id.as_deref()).is_some_and(|source| {
		!state.timeline_manager.timelines().iter().any(|t| t.timeline_type == source && t.stream_connected)
	})
}

/// Loads the thread around `focus`, which is already known.
pub fn load_thread(requests: &Requests, timeline_type: TimelineType, focus: Status) {
	requests.request(
		move |client, token| fetch_thread(client, token, focus),
		move |ctx, result| match result {
			Ok(data) => loaded(ctx, &timeline_type, data, None),
			Err(err) => load_failed(ctx, &timeline_type, &err, false),
		},
	);
}

fn loaded(
	ctx: &mut NetworkResponseContext<'_>,
	timeline_type: &TimelineType,
	data: TimelineData,
	max_id: Option<&str>,
) {
	let count = match &data {
		TimelineData::Statuses(items, _) => items.len(),
		TimelineData::Notifications(items, _) => items.len(),
		TimelineData::Conversations(items, _) => items.len(),
	};
	tracing::debug!(timeline = timeline_type.display_name(), count, older = max_id.is_some(), "loaded timeline");
	let mut should_find_next = false;
	let mut should_find_prev = false;
	let status_snapshots = {
		let state = &mut *ctx.state;
		let timeline_list = &ctx.timeline_list;
		let live_region = ctx.live_region;
		let suppress_selection = ctx.suppress_selection;
		let is_active = state.timeline_manager.active().is_some_and(|t| &t.timeline_type == timeline_type);
		let mut status_snapshots: Vec<Status> = Vec::new();
		let view_options = state.timeline_view_options_for(timeline_type);
		let load_older_to_restore = state.config.load_older_to_restore;
		let mut older_than = None;
		if let Some(timeline) = state.timeline_manager.get_mut(timeline_type) {
			let filter_context = timeline_type.filter_context();
			let template_key = timeline_type.template_key();
			let timeline_filter = state.config.filters.resolve(template_key);
			let current_user_id_string = state
				.config
				.active_account_id
				.as_deref()
				.and_then(|id| state.config.accounts.iter().find(|a| a.id == id).and_then(|a| a.user_id.clone()));
			let current_user_id = current_user_id_string.as_deref();
			let fetched: HashSet<String> = data.ids().into_iter().map(ToOwned::to_owned).collect();
			let (new_entries, next_max_id): (Vec<TimelineEntry>, Option<String>) = match data {
				TimelineData::Statuses(statuses, next) => (
					statuses
						.into_iter()
						.filter(|s| {
							!s.should_hide(&filter_context) && s.matches_filter(&timeline_filter, current_user_id)
						})
						.map(|s| TimelineEntry::Status(Box::new(s)))
						.collect(),
					next,
				),
				TimelineData::Notifications(notifications, next) => (
					notifications
						.into_iter()
						.filter(|n| {
							state.config.notification_kind_enabled(&n.kind)
								&& n.status.as_ref().is_none_or(|s| !s.should_hide(&filter_context))
								&& n.matches_filter(&timeline_filter, current_user_id)
						})
						.map(|n| TimelineEntry::Notification(Box::new(n)))
						.collect(),
					next,
				),
				TimelineData::Conversations(conversations, next) => (
					conversations
						.into_iter()
						.filter_map(|c| {
							c.last_status
								.filter(|s| {
									!s.should_hide(&filter_context)
										&& s.matches_filter(&timeline_filter, current_user_id)
								})
								.map(|mut s| {
									s.conversation_id = Some(c.id);
									TimelineEntry::Status(Box::new(s))
								})
						})
						.collect(),
					next,
				),
			};
			for entry in &new_entries {
				if let Some(status) = entry.as_status() {
					status_snapshots.push(status.clone());
				}
			}
			if max_id.is_some() {
				let existing_ids: HashSet<&str> =
					timeline.entries.iter().map(crate::timeline::TimelineEntry::id).collect();
				let filtered: Vec<TimelineEntry> =
					new_entries.into_iter().filter(|entry| !existing_ids.contains(entry.id())).collect();
				if filtered.is_empty() {
					live_region.announce("No more posts");
				} else {
					timeline.entries.extend(filtered);
				}
				timeline.next_max_id = next_max_id;
			} else {
				// A fresh fetch of the newest posts (initial open, or a manual/background
				// refresh). If the timeline already has entries loaded, merge instead of
				// replacing outright, so posts the user has already scrolled past (and their
				// selection/scroll position) survive a refresh instead of being wiped by a
				// full page of just-fetched newest posts.
				let was_initial_load = timeline.entries.is_empty() && !timeline.cleared;
				timeline.merge_newest(new_entries);
				timeline.seen = fetched;
				// Only the initial load adopts the new pagination cursor; a merge keeps the
				// existing (older) cursor, which still points past the combined list's oldest
				// entry for "load more".
				if was_initial_load {
					timeline.next_max_id = next_max_id;
				}
			}
			if let Some(mut restore) = timeline.restore.take() {
				let may_load_older = load_older_to_restore && restore.pages < MAX_RESTORE_PAGES;
				if let Some(cursor) = restore_position(timeline, &restore.post_id, may_load_older) {
					if is_active {
						if restore.pages == 0 {
							live_region.announce("Finding your place");
						}
						restore.pages += 1;
						older_than = Some(cursor);
					} else {
						restore.waiting = Some(cursor);
					}
					timeline.restore = Some(restore);
				}
			}
			let finding_place = older_than.is_some();
			if !finding_place && is_active {
				update_active_timeline_ui(
					timeline_list,
					timeline,
					suppress_selection,
					&view_options,
					&state.cw_expanded,
				);
			}
			timeline.loading_more = finding_place;
			timeline.loading_more_in_background = false;
			if is_active && timeline.pending_find_next {
				timeline.pending_find_next = false;
				should_find_next = true;
			}
			if is_active && timeline.pending_find_prev {
				timeline.pending_find_prev = false;
				should_find_prev = true;
			}
		}
		if let Some(older_than) = older_than
			&& let Some(requests) = state.requests()
		{
			fetch(&requests, timeline_type.clone(), Some(u32::from(state.config.fetch_limit)), Some(older_than));
		}
		status_snapshots
	};
	merge_snapshots(ctx, &status_snapshots);
	if let Some(mb) = ctx.frame.get_menu_bar() {
		update_menu_labels(&mb, ctx.state);
	}
	if should_find_next {
		ctx.dispatch(UiCommand::FindNext);
	}
	if should_find_prev {
		ctx.dispatch(UiCommand::FindPrev);
	}
}

fn load_failed(
	ctx: &mut NetworkResponseContext<'_>,
	timeline_type: &TimelineType,
	err: &anyhow::Error,
	loading_more: bool,
) {
	if let Some(timeline) = ctx.state.timeline_manager.get_mut(timeline_type) {
		timeline.loading_more = false;
		if !loading_more {
			timeline.stop_catching_up();
		}
	}
	if loading_more {
		tracing::warn!(timeline = timeline_type.display_name(), error = format!("{err:#}"), "couldn't load more posts");
		ctx.announce("Failed to load more posts");
	} else {
		tracing::warn!(timeline = timeline_type.display_name(), "couldn't load timeline");
		ctx.announce_failure("Failed to load timeline", err);
	}
}

/// Searches for `query`, then shows what's found as the search timeline or, for an account search
/// started from a list, as people to add to it.
pub fn search(requests: &Requests, query: String, search_type: SearchType, limit: Option<u32>, offset: Option<u32>) {
	let asked = query.clone();
	requests.request(
		move |client, token| client.search(token, &asked, search_type, limit, offset),
		move |ctx, result| match result {
			Ok(results) => search_loaded(ctx, query, search_type, results, offset),
			Err(err) => search_failed(ctx, &query, search_type, &err),
		},
	);
}

pub(super) fn search_loaded(
	ctx: &mut NetworkResponseContext<'_>,
	query: String,
	search_type: SearchType,
	results: SearchResults,
	offset: Option<u32>,
) {
	let status_snapshots = {
		let state = &mut *ctx.state;
		let timeline_list = &ctx.timeline_list;
		let live_region = ctx.live_region;
		let suppress_selection = ctx.suppress_selection;
		if let Some(dlg) = &state.manage_list_members_dialog
			&& matches!(search_type, crate::mastodon::SearchType::Accounts)
		{
			let labels: Vec<String> =
				results.accounts.iter().map(|a| format!("{}: @{}", a.display_name_or_username(), a.acct)).collect();
			let accounts = results.accounts;
			let parent = *dlg.get_dialog();
			let list_id = dlg.get_list_id().to_string();
			deferred::dialog_some(
				ctx,
				move |_| {
					let label_refs: Vec<&str> = labels.iter().map(String::as_str).collect();
					let accounts_ref: Vec<&crate::mastodon::Account> = accounts.iter().collect();
					dialogs::prompt_for_account_choice(&parent, &accounts_ref, &label_refs)
				},
				move |ctx, account| {
					if let Some(requests) = ctx.requests() {
						lists::add_member(&requests, list_id, account.id);
					}
				},
			);
			return;
		}
		let timeline_type = TimelineType::Search { query, search_type };
		let is_active = state.timeline_manager.active().is_some_and(|t| t.timeline_type == timeline_type);
		let mut status_snapshots: Vec<Status> = Vec::new();
		let view_options = state.timeline_view_options_for(&timeline_type);
		if let Some(timeline) = state.timeline_manager.get_mut(&timeline_type) {
			let mut new_entries: Vec<TimelineEntry> = Vec::new();
			for account in results.accounts {
				new_entries.push(TimelineEntry::Account(Box::new(account)));
			}
			for hashtag in results.hashtags {
				new_entries.push(TimelineEntry::Hashtag(hashtag));
			}
			for status in results.statuses {
				new_entries.push(TimelineEntry::Status(Box::new(status)));
			}
			for entry in &new_entries {
				if let Some(status) = entry.as_status() {
					status_snapshots.push(status.clone());
				}
			}
			let is_load_more = offset.is_some_and(|offset| offset > 0);
			if is_load_more && new_entries.is_empty() {
				live_region.announce("No more results");
			} else {
				if is_load_more {
					timeline.entries.extend(new_entries);
				} else {
					timeline.entries = new_entries;
				}
				if is_active {
					update_active_timeline_ui(
						timeline_list,
						timeline,
						suppress_selection,
						&view_options,
						&state.cw_expanded,
					);
				}
			}
			timeline.loading_more = false;
		}
		status_snapshots
	};
	merge_snapshots(ctx, &status_snapshots);
	if let Some(mb) = ctx.frame.get_menu_bar() {
		update_menu_labels(&mb, ctx.state);
	}
}

pub(super) fn search_failed(
	ctx: &mut NetworkResponseContext<'_>,
	query: &str,
	search_type: SearchType,
	err: &anyhow::Error,
) {
	let timeline_type = TimelineType::Search { query: query.to_string(), search_type };
	if let Some(timeline) = ctx.state.timeline_manager.get_mut(&timeline_type) {
		timeline.loading_more = false;
	}
	tracing::warn!(?search_type, error = format!("{err:#}"), "search failed");
	ctx.announce(&format!("Search for '{query}' failed: {}", summarize_api_error(err)));
}

/// Folds freshly fetched copies of a post into every timeline that already
/// shows it, then redraws if the active one changed.
fn merge_snapshots(ctx: &mut NetworkResponseContext<'_>, snapshots: &[Status]) {
	if merge_status_snapshots(ctx.state, snapshots) {
		ctx.refresh_active_timeline();
	}
}

/// Selects the saved post `id` if it's loaded, or the next older post if it has been deleted.
/// Otherwise returns the cursor for the next page to search, if searching further is allowed.
fn restore_position(timeline: &mut Timeline, id: &str, may_load_older: bool) -> Option<String> {
	let target = timeline.entries.iter().map(TimelineEntry::id).find(|&entry| entry == id || is_older(entry, id));
	if let Some(target) = target {
		timeline.selected_id = Some(target.to_string());
		return None;
	}
	timeline.next_max_id.clone().filter(|_| may_load_older)
}
