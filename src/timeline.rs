use std::{collections::HashSet, time::Instant};

use serde::{Deserialize, Serialize};

use crate::{
	config::{Config, ContentWarningDisplay, DisplayNameEmojiMode, SortOrder},
	mastodon::{Account, FilterContext, Notification, SearchType, Status, Tag},
	read_position::is_older,
	streaming::StreamHandle,
	template::{DEFAULT_BOOST_TEMPLATE, DEFAULT_FAVORITE_TEMPLATE, DEFAULT_POST_TEMPLATE, DEFAULT_QUOTE_TEMPLATE},
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum TimelineType {
	Home,
	Notifications,
	Mentions,
	Direct,
	Local,
	InstanceLocal { instance: String },
	Federated,
	Bookmarks,
	Favorites,
	User { id: String, name: String },
	Thread { id: String, name: String },
	List { id: String, title: String },
	Search { query: String, search_type: SearchType },
	Hashtag { name: String },
}

impl TimelineType {
	pub fn display_name(&self) -> String {
		match self {
			Self::Home => "Home".to_string(),
			Self::Notifications => "Notifications".to_string(),
			Self::Mentions => "Mentions".to_string(),
			Self::Direct => "Direct Messages".to_string(),
			Self::Local => "Local".to_string(),
			Self::InstanceLocal { instance } => format!("Local ({instance})"),
			Self::Federated => "Federated".to_string(),
			Self::Bookmarks => "Bookmarks".to_string(),
			Self::Favorites => "Favorites".to_string(),
			Self::User { name, .. } | Self::Thread { name, .. } => name.clone(),
			Self::List { title, .. } => format!("List: {title}"),
			Self::Search { query, .. } => format!("Search: {query}"),
			Self::Hashtag { name } => format!("#{name}"),
		}
	}

	/// Local and Federated move too fast for a spot saved last session to still mean anything.
	pub const fn keeps_position(&self) -> bool {
		!matches!(self, Self::Local | Self::Federated | Self::InstanceLocal { .. })
	}

	pub const fn filter_context(&self) -> FilterContext {
		match self {
			Self::Home | Self::List { .. } => FilterContext::Home,
			Self::Notifications | Self::Mentions => FilterContext::Notifications,
			Self::Local | Self::Federated | Self::Search { .. } | Self::Hashtag { .. } | Self::InstanceLocal { .. } => {
				FilterContext::Public
			}
			Self::Thread { .. } => FilterContext::Thread,
			Self::User { .. } => FilterContext::Account,
			Self::Direct | Self::Bookmarks | Self::Favorites => FilterContext::Unknown,
		}
	}

	pub fn api_path(&self) -> String {
		match self {
			Self::Home => "api/v1/timelines/home".to_string(),
			Self::Notifications | Self::Mentions => "api/v1/notifications".to_string(),
			Self::Direct => "api/v1/conversations".to_string(),
			Self::Local | Self::Federated => "api/v1/timelines/public".to_string(),
			Self::InstanceLocal { instance } => format!("https://{instance}/api/v1/timelines/public"),
			Self::Bookmarks => "api/v1/bookmarks".to_string(),
			Self::Favorites => "api/v1/favourites".to_string(),
			Self::User { id, .. } => format!("api/v1/accounts/{id}/statuses"),
			Self::Thread { id, .. } => format!("api/v1/statuses/{id}/context"),
			Self::List { id, .. } => format!("api/v1/timelines/list/{id}"),
			Self::Search { .. } => "api/v2/search".to_string(),
			Self::Hashtag { name } => format!("api/v1/timelines/tag/{name}"),
		}
	}

	pub fn api_query_params(&self) -> Vec<(&str, &str)> {
		match self {
			Self::Local | Self::InstanceLocal { .. } => vec![("local", "true")],
			Self::Mentions => vec![("types[]", "mention")],
			_ => vec![],
		}
	}
	pub fn stream_params(&self) -> Option<Vec<(&'static str, String)>> {
		match self {
			Self::Home | Self::Notifications => Some(vec![("stream", "user".to_string())]),
			Self::Direct => Some(vec![("stream", "direct".to_string())]),
			Self::Local => Some(vec![("stream", "public:local".to_string())]),
			Self::Federated => Some(vec![("stream", "public".to_string())]),
			Self::List { id, .. } => Some(vec![("stream", "list".to_string()), ("list", id.clone())]),
			Self::Mentions
			| Self::Bookmarks
			| Self::Favorites
			| Self::User { .. }
			| Self::Thread { .. }
			| Self::Search { .. }
			| Self::Hashtag { .. }
			| Self::InstanceLocal { .. } => None,
		}
	}

	/// The timeline whose stream brings new posts to this one, which for most that update live is itself. `user_id` is
	/// the signed-in user's.
	pub fn fed_by(&self, user_id: Option<&str>) -> Option<Self> {
		match self {
			Self::Mentions => Some(Self::Notifications),
			Self::User { id, .. } if Some(id.as_str()) == user_id => Some(Self::Home),
			_ => self.stream_params().map(|_| self.clone()),
		}
	}

	pub const fn requires_auth(&self) -> bool {
		!matches!(self, Self::InstanceLocal { .. })
	}

	pub const fn supports_paging(&self) -> bool {
		!matches!(self, Self::Thread { .. })
	}

	pub fn template_key(&self) -> &str {
		match self {
			Self::Home => "Home",
			Self::List { .. } => "List Timelines",
			Self::Notifications => "Notifications",
			Self::Mentions => "Mentions",
			Self::Direct => "Direct Messages",
			Self::Local | Self::InstanceLocal { .. } => "Local",
			Self::Federated => "Federated",
			Self::Bookmarks => "Bookmarks",
			Self::Favorites => "Favorites",
			Self::User { name, .. } if name == "Sent" => "Sent",
			Self::User { .. } => "User Timelines",
			Self::Thread { .. } => "Threads",
			Self::Search { .. } => "Search Results",
			Self::Hashtag { .. } => "Hashtag Timelines",
		}
	}
}

#[derive(Debug, Clone)]
pub enum TimelineEntry {
	Status(Box<Status>),
	Notification(Box<Notification>),
	Account(Box<Account>),
	Hashtag(Tag),
}

#[derive(Debug, Clone)]
pub struct TimelineTextOptions {
	pub cw_display: ContentWarningDisplay,
	pub display_name_emoji_mode: DisplayNameEmojiMode,
	pub post_emoji_mode: DisplayNameEmojiMode,
	pub user_aliases: std::collections::BTreeMap<String, String>,
	pub show_link_previews: bool,
	pub post_template: String,
	pub boost_template: String,
	pub quote_template: String,
	pub favorite_template: String,
	pub filter_context: FilterContext,
}

impl TimelineTextOptions {
	pub fn from_config(config: &Config, timeline_type: &TimelineType) -> Self {
		let key = timeline_type.template_key();
		Self {
			cw_display: config.content_warning_display,
			display_name_emoji_mode: config.display_name_emoji_mode,
			post_emoji_mode: config.post_emoji_mode,
			user_aliases: config.user_aliases.clone(),
			show_link_previews: config.show_link_previews,
			post_template: config.templates.resolve_post_template(key).to_string(),
			boost_template: config.templates.resolve_boost_template(key).to_string(),
			quote_template: config.templates.resolve_quote_template(key).to_string(),
			favorite_template: config.templates.resolve_favorite_template(key).to_string(),
			filter_context: timeline_type.filter_context(),
		}
	}

	/// Whether any of the templates shows the absolute time, which is slow to format for every row.
	pub fn uses_absolute_time(&self) -> bool {
		[&self.post_template, &self.boost_template, &self.quote_template, &self.favorite_template]
			.iter()
			.any(|template| template.contains("absolute_time"))
	}

	pub fn from_config_default(config: &Config) -> Self {
		Self {
			cw_display: config.content_warning_display,
			display_name_emoji_mode: config.display_name_emoji_mode,
			post_emoji_mode: config.post_emoji_mode,
			user_aliases: config.user_aliases.clone(),
			show_link_previews: config.show_link_previews,
			post_template: DEFAULT_POST_TEMPLATE.to_string(),
			boost_template: DEFAULT_BOOST_TEMPLATE.to_string(),
			quote_template: DEFAULT_QUOTE_TEMPLATE.to_string(),
			favorite_template: DEFAULT_FAVORITE_TEMPLATE.to_string(),
			filter_context: FilterContext::Unknown,
		}
	}
}

impl TimelineEntry {
	pub const fn id(&self) -> &str {
		match self {
			Self::Status(status) => status.id.as_str(),
			Self::Notification(notification) => notification.id.as_str(),
			Self::Account(account) => account.id.as_str(),
			Self::Hashtag(tag) => tag.name.as_str(),
		}
	}

	pub fn display_text(&self, options: &TimelineTextOptions, cw_expanded: bool) -> String {
		match self {
			Self::Status(status) => status.timeline_display(
				options,
				cw_expanded,
				&options.post_template,
				&options.boost_template,
				&options.quote_template,
				&options.filter_context,
			),
			Self::Notification(notification) => notification.timeline_display(options, cw_expanded),
			Self::Account(account) => {
				let name = account.timeline_display_name(options);
				format!("[Account] {} (@{}) - {} followers", name, account.acct, account.followers_count)
			}
			Self::Hashtag(tag) => {
				let following_str = if tag.following { "following" } else { "not following" };
				format!("[Hashtag] #{} ({})", tag.name, following_str)
			}
		}
	}

	pub fn as_status(&self) -> Option<&Status> {
		match self {
			Self::Status(status) => Some(status),
			Self::Notification(notification) => notification.status.as_deref(),
			Self::Account(_) | Self::Hashtag(_) => None,
		}
	}

	pub fn as_status_mut(&mut self) -> Option<&mut Status> {
		match self {
			Self::Status(status) => Some(status),
			Self::Notification(notification) => notification.status.as_deref_mut(),
			Self::Account(_) | Self::Hashtag(_) => None,
		}
	}

	/// `query` must already be lowercase.
	pub fn matches_query(&self, query: &str) -> bool {
		match self {
			Self::Status(status) => Self::status_matches(status, query),
			Self::Notification(notification) => {
				if notification.account.display_name.to_lowercase().contains(query)
					|| notification.account.username.to_lowercase().contains(query)
					|| notification.account.acct.to_lowercase().contains(query)
				{
					return true;
				}
				notification.status.as_ref().is_some_and(|s| Self::status_matches(s, query))
			}
			Self::Account(account) => {
				account.display_name.to_lowercase().contains(query)
					|| account.username.to_lowercase().contains(query)
					|| account.acct.to_lowercase().contains(query)
			}
			Self::Hashtag(tag) => tag.name.to_lowercase().contains(query),
		}
	}

	fn status_matches(status: &Status, query: &str) -> bool {
		let target = status.reblog.as_ref().map_or(status, std::convert::AsRef::as_ref);
		if target.display_text().to_lowercase().contains(query)
			|| target.spoiler_text.to_lowercase().contains(query)
			|| target.account.display_name.to_lowercase().contains(query)
			|| target.account.username.to_lowercase().contains(query)
			|| target.account.acct.to_lowercase().contains(query)
		{
			return true;
		}
		if let Some(quote) = &target.quote
			&& let Some(quoted_status) = &quote.quoted_status
			&& (quoted_status.display_text().to_lowercase().contains(query)
				|| quoted_status.spoiler_text.to_lowercase().contains(query)
				|| quoted_status.account.display_name.to_lowercase().contains(query)
				|| quoted_status.account.username.to_lowercase().contains(query)
				|| quoted_status.account.acct.to_lowercase().contains(query))
		{
			return true;
		}
		false
	}
}

#[allow(clippy::struct_field_names)]
#[allow(clippy::struct_excessive_bools, reason = "independent per-timeline state flags")]
pub struct Timeline {
	pub timeline_type: TimelineType,
	pub entries: Vec<TimelineEntry>,
	pub stream_handle: Option<StreamHandle>,
	/// Whether the WebSocket for this timeline is currently connected. A handle
	/// exists as soon as the thread spawns, so it says nothing about whether a
	/// connection ever succeeded; this does, and it decides whether the
	/// periodic poll has to cover this timeline.
	pub stream_connected: bool,
	pub selected_index: Option<usize>,
	pub selected_id: Option<String>,
	pub loading_more: bool,
	pub loading_more_in_background: bool,
	pub last_load_attempt: Option<Instant>,
	pub next_max_id: Option<String>,
	pub find_query: Option<String>,
	pub pending_find_next: bool,
	pub pending_find_prev: bool,
	/// A post to select once it loads, such as where the user left off last session.
	pub restore: Option<Restore>,
	/// The posts last fetched as the newest, and any the user has cleared, which aren't all in `entries`.
	pub seen: HashSet<String>,
	/// Whether the user emptied the timeline, so only posts newer than those belong in it until they refresh it.
	pub cleared: bool,
	/// What was known when new posts stopped arriving, while there may be some after it that were missed.
	pub missed_since: Option<HashSet<String>>,
	/// `missed_since` while what was missed is being fetched.
	pub catching_up: Option<HashSet<String>>,
	pub last_reconnect: Option<Instant>,
}

/// Finding a post in a timeline, loading older pages for it if the user allows that.
#[derive(Debug, Clone)]
pub struct Restore {
	pub post_id: String,
	/// Older pages loaded so far in looking for it.
	pub pages: u8,
	/// Where to look next, kept until the user first switches to the timeline, so timelines nobody
	/// looks at don't load pages at startup.
	pub waiting: Option<String>,
}

impl Restore {
	pub const fn new(post_id: String) -> Self {
		Self { post_id, pages: 0, waiting: None }
	}
}

impl Timeline {
	pub const fn effective_sort_order(&self, config: &Config) -> SortOrder {
		if config.preserve_thread_order && matches!(self.timeline_type, TimelineType::Thread { .. }) {
			SortOrder::OldestToNewest
		} else {
			config.sort_order
		}
	}

	pub fn new(timeline_type: TimelineType) -> Self {
		Self {
			timeline_type,
			entries: Vec::new(),
			stream_handle: None,
			stream_connected: false,
			selected_index: None,
			selected_id: None,
			loading_more: false,
			loading_more_in_background: false,
			last_load_attempt: None,
			next_max_id: None,
			find_query: None,
			pending_find_next: false,
			pending_find_prev: false,
			restore: None,
			seen: HashSet::new(),
			cleared: false,
			missed_since: None,
			catching_up: None,
			last_reconnect: None,
		}
	}

	/// How many pinned posts lead a user timeline, which new posts go after. Elsewhere `pinned` only marks the user's own
	/// pins, which don't lead the timeline.
	pub fn pinned_count(&self) -> usize {
		if !matches!(self.timeline_type, TimelineType::User { .. }) {
			return 0;
		}
		self.entries.iter().take_while(|entry| entry.as_status().is_some_and(|s| s.pinned)).count()
	}

	/// Every post the timeline has had, apart from leading pinned ones, which say nothing about how up to date it is.
	pub fn known(&self) -> HashSet<String> {
		let entries = self.entries.iter().skip(self.pinned_count()).map(|entry| entry.id().to_string());
		self.seen.iter().cloned().chain(entries).collect()
	}

	/// Notes that new posts have stopped arriving, for the next refresh to fetch everything since.
	pub fn mark_missed(&mut self) {
		if self.missed_since.is_none() {
			self.missed_since = Some(self.known());
		}
	}

	/// The posts a refresh has to get back to for nothing to be missing.
	pub fn start_catching_up(&mut self) -> HashSet<String> {
		if self.catching_up.is_none() {
			self.catching_up = self.missed_since.take();
		}
		self.catching_up.clone().unwrap_or_else(|| self.known())
	}

	/// Leaves what was missed for the next refresh, when this one didn't get it.
	pub fn stop_catching_up(&mut self) {
		if let Some(known) = self.catching_up.take() {
			self.missed_since = Some(known);
		}
	}

	/// Takes out any post from here or `page` that the other has a later one from the same conversation than.
	fn keep_latest_of_each_conversation(&mut self, page: &mut Vec<TimelineEntry>) {
		let superseded = |entry: &TimelineEntry, others: &[TimelineEntry]| {
			let conversation = entry.as_status().and_then(|s| s.conversation_id.as_deref());
			conversation.is_some()
				&& others.iter().any(|other| {
					other.as_status().and_then(|s| s.conversation_id.as_deref()) == conversation
						&& is_older(entry.id(), other.id())
				})
		};
		page.retain(|entry| !superseded(entry, &self.entries));
		self.entries.retain(|entry| !superseded(entry, page));
	}

	/// Adds the newest posts, `page`, to the timeline, each beside its neighbors in the page. What's already there stays,
	/// so the user keeps their place.
	pub fn merge_newest(&mut self, mut page: Vec<TimelineEntry>) {
		if self.cleared {
			let known = self.catching_up.clone().unwrap_or_else(|| self.known());
			let first_known = page.iter().position(|entry| known.contains(entry.id()));
			page.truncate(first_known.unwrap_or(page.len()));
		}
		if self.timeline_type == TimelineType::Direct {
			self.keep_latest_of_each_conversation(&mut page);
		}
		let pinned = self.pinned_count();
		// Posts that have streamed in since the gap go above it.
		let gap = self.catching_up.as_ref().map_or(pinned, |known| {
			let old = self.entries.iter().skip(pinned).position(|entry| known.contains(entry.id()));
			old.map_or(self.entries.len(), |index| pinned + index)
		});
		let entries = &mut self.entries;
		let mut at = page
			.iter()
			.rev()
			.find_map(|entry| entries.iter().position(|e| e.id() == entry.id()))
			.map_or(gap, |index| index + 1);
		for entry in page.into_iter().rev() {
			match entries.iter().position(|e| e.id() == entry.id()) {
				Some(index) => at = index,
				None => entries.insert(at, entry),
			}
		}
	}

	/// Stops the stream and forgets what was being loaded, since another account is about to be shown and the answers
	/// to this one's requests will be dropped.
	pub fn put_aside(&mut self) {
		self.stream_handle = None;
		self.stream_connected = false;
		self.loading_more = false;
		self.loading_more_in_background = false;
		self.pending_find_next = false;
		self.pending_find_prev = false;
		self.stop_catching_up();
		self.mark_missed();
	}

	pub fn find_next(&self, start_index: usize, config: &Config) -> Option<usize> {
		let query = self.find_query.as_ref()?.to_lowercase();
		let effective_sort_order = self.effective_sort_order(config);
		let len = self.entries.len();
		for visual_index in start_index..len {
			let entry_index = match effective_sort_order {
				SortOrder::NewestToOldest => visual_index,
				SortOrder::OldestToNewest => len - 1 - visual_index,
			};
			if let Some(entry) = self.entries.get(entry_index)
				&& entry.matches_query(&query)
			{
				return Some(entry_index);
			}
		}
		None
	}

	pub fn find_prev(&self, start_visual_index: usize, config: &Config) -> Option<usize> {
		let query = self.find_query.as_ref()?.to_lowercase();
		let effective_sort_order = self.effective_sort_order(config);
		let len = self.entries.len();
		for visual_index in (0..start_visual_index.min(len)).rev() {
			let entry_index = match effective_sort_order {
				SortOrder::NewestToOldest => visual_index,
				SortOrder::OldestToNewest => len - 1 - visual_index,
			};
			if let Some(entry) = self.entries.get(entry_index)
				&& entry.matches_query(&query)
			{
				return Some(entry_index);
			}
		}
		None
	}
}

pub struct TimelineManager {
	timelines: Vec<Timeline>,
	active_index: usize,
	last_focused: Option<TimelineType>,
}

impl TimelineManager {
	pub const fn new() -> Self {
		Self { timelines: Vec::new(), active_index: 0, last_focused: None }
	}

	pub fn open(&mut self, timeline_type: TimelineType) -> bool {
		if self.timelines.iter().any(|t| t.timeline_type == timeline_type) {
			return false;
		}
		self.timelines.push(Timeline::new(timeline_type));
		true
	}

	/// Selects `post_id` in `timeline_type` once it loads, if that timeline is open.
	pub fn restore(&mut self, timeline_type: &TimelineType, post_id: String) {
		if let Some(timeline) = self.get_mut(timeline_type) {
			timeline.restore = Some(Restore::new(post_id));
		}
	}

	pub fn close(&mut self, timeline_type: &TimelineType) -> bool {
		if self.timelines.len() <= 1 {
			return false;
		}
		if let Some(index) = self.timelines.iter().position(|t| t.timeline_type == *timeline_type) {
			let closing_active = index == self.active_index;
			self.timelines.remove(index);
			if self.last_focused.as_ref() == Some(timeline_type) {
				self.last_focused = None;
			}
			if closing_active {
				if !self.focus_last_focused() {
					if self.active_index >= self.timelines.len() && !self.timelines.is_empty() {
						self.active_index = self.timelines.len() - 1;
					} else if self.active_index > 0 {
						self.active_index -= 1;
					}
				}
			} else if index < self.active_index {
				self.active_index -= 1;
			}
			return true;
		}
		false
	}

	pub fn active(&self) -> Option<&Timeline> {
		self.timelines.get(self.active_index)
	}

	pub fn active_mut(&mut self) -> Option<&mut Timeline> {
		self.timelines.get_mut(self.active_index)
	}

	pub fn set_active(&mut self, index: usize) {
		if index < self.timelines.len() && index != self.active_index {
			if let Some(current) = self.timelines.get(self.active_index) {
				self.last_focused = Some(current.timeline_type.clone());
			}
			self.active_index = index;
		}
	}

	pub fn get_mut(&mut self, timeline_type: &TimelineType) -> Option<&mut Timeline> {
		self.timelines.iter_mut().find(|t| t.timeline_type == *timeline_type)
	}

	pub fn index_of(&self, timeline_type: &TimelineType) -> Option<usize> {
		self.timelines.iter().position(|t| t.timeline_type == *timeline_type)
	}

	pub fn timelines(&self) -> &[Timeline] {
		&self.timelines
	}

	pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut Timeline> {
		self.timelines.iter_mut()
	}

	pub fn display_names(&self) -> Vec<String> {
		self.timelines.iter().map(|t| t.timeline_type.display_name()).collect()
	}

	pub fn open_timeline_types(&self) -> Vec<TimelineType> {
		self.timelines.iter().map(|t| t.timeline_type.clone()).collect()
	}

	pub const fn active_index(&self) -> usize {
		self.active_index
	}

	pub fn move_active_left(&mut self) -> Option<usize> {
		if self.timelines.len() < 2 || self.active_index == 0 {
			return None;
		}
		self.timelines.swap(self.active_index, self.active_index - 1);
		self.active_index -= 1;
		Some(self.active_index)
	}

	pub fn move_active_right(&mut self) -> Option<usize> {
		if self.timelines.len() < 2 || self.active_index >= self.timelines.len() - 1 {
			return None;
		}
		self.timelines.swap(self.active_index, self.active_index + 1);
		self.active_index += 1;
		Some(self.active_index)
	}

	pub const fn len(&self) -> usize {
		self.timelines.len()
	}

	fn focus_last_focused(&mut self) -> bool {
		let last_type = match self.last_focused.as_ref() {
			Some(last) => last.clone(),
			None => return false,
		};
		if let Some(index) = self.timelines.iter().position(|t| t.timeline_type == last_type) {
			self.active_index = index;
			return true;
		}
		false
	}
}

impl Default for TimelineManager {
	fn default() -> Self {
		Self::new()
	}
}

#[cfg(test)]
mod tests {
	use super::{Timeline, TimelineEntry, TimelineType};
	use crate::mastodon::Tag;

	fn entries(ids: &[&str]) -> Vec<TimelineEntry> {
		ids.iter()
			.map(|id| serde_json::from_value::<Tag>(serde_json::json!({ "name": id, "url": "" })).unwrap())
			.map(TimelineEntry::Hashtag)
			.collect()
	}

	fn timeline(ids: &[&str]) -> Timeline {
		let mut timeline = Timeline::new(TimelineType::Home);
		timeline.entries = entries(ids);
		timeline
	}

	fn ids(timeline: &Timeline) -> Vec<&str> {
		timeline.entries.iter().map(TimelineEntry::id).collect()
	}

	#[test]
	fn missed_posts_go_below_those_streamed_since() {
		let mut home = timeline(&["2", "1"]);
		home.mark_missed();
		home.entries.splice(0..0, entries(&["6", "5"]));
		assert!(!home.start_catching_up().contains("5"));
		home.merge_newest(entries(&["5", "4", "3", "2", "1"]));
		assert_eq!(ids(&home), ["6", "5", "4", "3", "2", "1"]);
	}

	#[test]
	fn missed_posts_with_no_neighbors_fill_the_gap() {
		let mut home = timeline(&["1"]);
		home.mark_missed();
		home.entries.splice(0..0, entries(&["9"]));
		home.start_catching_up();
		home.merge_newest(entries(&["8", "7"]));
		assert_eq!(ids(&home), ["9", "8", "7", "1"]);
	}

	#[test]
	fn a_failed_catch_up_is_tried_from_the_same_place() {
		let mut home = timeline(&["1"]);
		home.mark_missed();
		home.start_catching_up();
		home.entries.splice(0..0, entries(&["3"]));
		home.mark_missed();
		home.stop_catching_up();
		assert!(!home.start_catching_up().contains("3"));
	}

	#[test]
	fn a_cleared_timeline_only_gets_newer_posts() {
		let mut home = timeline(&[]);
		home.seen = ["2", "1"].map(String::from).into();
		home.cleared = true;
		home.merge_newest(entries(&["4", "3", "2", "1", "0"]));
		assert_eq!(ids(&home), ["4", "3"]);
	}

	#[test]
	fn mentions_and_sent_are_fed_by_other_streams() {
		let sent = TimelineType::User { id: "me".to_string(), name: "Sent".to_string() };
		assert_eq!(sent.fed_by(Some("me")), Some(TimelineType::Home));
		assert_eq!(sent.fed_by(Some("you")), None);
		assert_eq!(TimelineType::Mentions.fed_by(None), Some(TimelineType::Notifications));
		assert_eq!(TimelineType::Local.fed_by(None), Some(TimelineType::Local));
		assert_eq!(TimelineType::Bookmarks.fed_by(None), None);
	}

	#[test]
	fn only_the_fast_public_timelines_forget_their_position() {
		assert!(TimelineType::Home.keeps_position());
		assert!(TimelineType::Notifications.keeps_position());
		assert!(TimelineType::Hashtag { name: "rust".to_string() }.keeps_position());
		assert!(!TimelineType::Local.keeps_position());
		assert!(!TimelineType::Federated.keeps_position());
		assert!(!TimelineType::InstanceLocal { instance: "example.social".to_string() }.keeps_position());
	}
}
