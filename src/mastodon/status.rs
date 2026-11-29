//! Statuses and the values embedded in them.

use std::{cell::OnceCell, fmt::Write};

use serde::Deserialize;

use crate::{
	config::{ContentWarningDisplay, TimestampFormat},
	html::strip_html,
	mastodon::{
		Account, Filter, FilterAction, FilterContext, FilterResult, Poll, Tag,
		serde_util::{deserialize_string_or_none, deserialize_u64_or_zero},
		time::friendly_time,
	},
	template::{PostTemplateVars, render_template},
	text::strip_post_emojis,
	timeline::TimelineTextOptions,
};

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Quote {
	pub quoted_status: Option<Box<Status>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct QuoteApproval {
	#[serde(default, deserialize_with = "deserialize_string_or_none")]
	pub current_user: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ScheduledStatus {
	#[serde(default)]
	pub id: String,
	pub scheduled_at: String,
	#[serde(default)]
	pub params: ScheduledParams,
	#[serde(default)]
	pub media_attachments: Vec<MediaAttachment>,
}

/// What a scheduled post will say when it goes out.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct ScheduledParams {
	#[serde(default)]
	pub text: String,
	#[serde(default)]
	pub spoiler_text: Option<String>,
	#[serde(default)]
	pub visibility: Option<String>,
	/// Some servers send a number here and others a string, and only whether there is one matters.
	#[serde(default)]
	pub in_reply_to_id: Option<serde_json::Value>,
	#[serde(default)]
	pub poll: Option<ScheduledPoll>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ScheduledPoll {
	#[serde(default)]
	pub options: Vec<String>,
}

impl ScheduledStatus {
	pub fn is_reply(&self) -> bool {
		self.params.in_reply_to_id.as_ref().is_some_and(|id| !id.is_null())
	}

	/// The start of what it says, on one line, for a list of scheduled posts.
	pub fn preview(&self) -> String {
		let text = self.params.text.split_whitespace().collect::<Vec<_>>().join(" ");
		let text = if text.is_empty() && self.params.poll.is_some() { "Poll".to_string() } else { text };
		let text = if text.is_empty() && !self.media_attachments.is_empty() { "Media".to_string() } else { text };
		if text.chars().count() > 80 { format!("{}\u{2026}", text.chars().take(80).collect::<String>()) } else { text }
	}

	/// Everything it will say, as plain text to read through.
	pub fn details(&self) -> String {
		let mut out = format!(
			"Scheduled for {}",
			friendly_time(&self.scheduled_at, TimestampFormat::Absolute).unwrap_or_default()
		);
		if self.is_reply() {
			out.push_str("\nA reply");
		}
		if let Some(visibility) = self.params.visibility.as_deref().filter(|v| !v.is_empty()) {
			let _ = write!(out, "\nVisibility: {}", visibility_name(visibility));
		}
		if let Some(cw) = self.params.spoiler_text.as_deref().map(str::trim).filter(|cw| !cw.is_empty()) {
			let _ = write!(out, "\n\nContent warning: {cw}");
		}
		let _ = write!(out, "\n\n{}", self.params.text.trim());
		if let Some(poll) = &self.params.poll {
			out.push_str("\n\nPoll:");
			for option in &poll.options {
				let _ = write!(out, "\n- {option}");
			}
		}
		for (i, media) in self.media_attachments.iter().enumerate() {
			let description = media.description.as_deref().map(str::trim).filter(|d| !d.is_empty());
			let _ = write!(out, "\n\nAttachment {}: {}", i + 1, description.unwrap_or("no description"));
		}
		out
	}
}

fn visibility_name(visibility: &str) -> &str {
	match visibility {
		"public" => "Public",
		"unlisted" => "Unlisted",
		"private" => "Followers only",
		"direct" => "Direct",
		other => other,
	}
}

/// A toggle a user can apply to a post, named after the API endpoint it hits.
#[derive(Debug, Clone, Copy)]
pub enum StatusAction {
	Favorite,
	Unfavorite,
	Bookmark,
	Unbookmark,
	Pin,
	Unpin,
	Boost,
	Unboost,
	MuteConversation,
	UnmuteConversation,
}

impl StatusAction {
	pub const fn endpoint(self) -> &'static str {
		match self {
			Self::Favorite => "favourite",
			Self::Unfavorite => "unfavourite",
			Self::Bookmark => "bookmark",
			Self::Unbookmark => "unbookmark",
			Self::Pin => "pin",
			Self::Unpin => "unpin",
			Self::Boost => "reblog",
			Self::Unboost => "unreblog",
			Self::MuteConversation => "mute",
			Self::UnmuteConversation => "unmute",
		}
	}
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum PostSubmission {
	Published(Box<Status>),
	Scheduled(ScheduledStatus),
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[allow(clippy::struct_excessive_bools, reason = "mirrors the fields the Mastodon API sends")]
pub struct Status {
	pub id: String,
	pub url: Option<String>,
	pub content: String,
	pub created_at: String,
	/// When the post was last edited, if it ever was.
	#[serde(default)]
	pub edited_at: Option<String>,
	pub account: Account,
	pub spoiler_text: String,
	pub reblog: Option<Box<Self>>,
	pub quote: Option<Quote>,
	pub quote_approval: Option<QuoteApproval>,
	#[serde(default)]
	pub media_attachments: Vec<MediaAttachment>,
	pub application: Option<Application>,
	pub visibility: String,
	#[serde(default)]
	pub sensitive: bool,
	#[serde(default)]
	pub pinned: bool,
	#[serde(deserialize_with = "deserialize_u64_or_zero")]
	pub reblogs_count: u64,
	#[serde(deserialize_with = "deserialize_u64_or_zero")]
	pub favourites_count: u64,
	#[serde(deserialize_with = "deserialize_u64_or_zero")]
	pub replies_count: u64,
	#[serde(default)]
	pub favourited: bool,
	#[serde(default)]
	pub reblogged: bool,
	#[serde(default)]
	pub bookmarked: bool,
	/// Whether the user stopped notifications from this post's conversation.
	#[serde(default)]
	pub muted: bool,
	#[serde(default)]
	pub conversation_id: Option<String>,
	pub in_reply_to_id: Option<String>,
	pub in_reply_to_account_id: Option<String>,
	#[serde(default)]
	pub language: Option<String>,
	#[serde(default)]
	pub mentions: Vec<Mention>,
	#[serde(default)]
	pub tags: Vec<Tag>,
	/// The custom emoji the post uses.
	#[serde(default)]
	pub emojis: Vec<CustomEmoji>,
	pub poll: Option<Poll>,
	#[serde(default)]
	pub card: Option<Card>,
	#[serde(default)]
	pub filtered: Vec<FilterResult>,
	#[serde(skip)]
	plain_text: PlainText,
}

/// A post's text without its HTML, worked out on first use: parsing every row's HTML on every
/// redraw was most of what a redraw cost.
#[derive(Debug, Clone, Default)]
struct PlainText(OnceCell<String>);

// A cache, so never part of whether two copies of a post differ.
impl PartialEq for PlainText {
	fn eq(&self, _: &Self) -> bool {
		true
	}
}

impl Eq for PlainText {}

#[derive(Debug, Clone, Deserialize)]
pub struct StatusSource {
	#[serde(default)]
	pub text: String,
	#[serde(default)]
	pub spoiler_text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Card {
	#[serde(default)]
	pub url: Option<String>,
	#[serde(default)]
	pub title: Option<String>,
	#[serde(default)]
	pub description: Option<String>,
	#[serde(default)]
	pub provider_name: Option<String>,
	#[serde(default)]
	pub author_name: Option<String>,
	#[serde(default, rename = "type")]
	pub kind: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Mention {
	pub id: String,
	pub username: String,
	pub acct: String,
	pub url: String,
}

impl Mention {
	pub fn full_acct(&self) -> String {
		if !self.acct.contains('@')
			&& let Ok(url) = reqwest::Url::parse(&self.url)
			&& let Some(host) = url.host_str()
		{
			return format!("{}@{}", self.acct, host);
		}
		self.acct.clone()
	}
}

#[derive(Debug, Clone, Deserialize)]
pub struct Conversation {
	pub id: String,
	pub last_status: Option<Status>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Application {
	pub name: String,
	pub website: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct MediaAttachment {
	pub id: String,
	#[serde(rename = "type")]
	pub kind: String,
	pub url: String,
	#[serde(default)]
	pub preview_url: Option<String>,
	#[serde(default)]
	pub description: Option<String>,
}

/// One version of an edited post, as the post's edit history gives it.
#[derive(Debug, Clone, Deserialize)]
pub struct StatusVersion {
	pub content: String,
	#[serde(default)]
	pub spoiler_text: String,
	pub created_at: String,
	#[serde(default)]
	pub media_attachments: Vec<MediaAttachment>,
	#[serde(default)]
	pub poll: Option<VersionPoll>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct VersionPoll {
	pub options: Vec<VersionPollOption>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct VersionPollOption {
	pub title: String,
}

impl StatusVersion {
	pub fn relative_time(&self) -> String {
		friendly_time(&self.created_at, TimestampFormat::Relative).unwrap_or_default()
	}

	/// Everything this version said, as plain text to read through: when, the content warning, the text, the poll's
	/// options and the media descriptions.
	pub fn text(&self) -> String {
		let mut out = friendly_time(&self.created_at, TimestampFormat::Absolute).unwrap_or_default();
		if !self.spoiler_text.trim().is_empty() {
			let _ = write!(out, "\n\nContent warning: {}", self.spoiler_text.trim());
		}
		let _ = write!(out, "\n\n{}", strip_html(&self.content));
		if let Some(poll) = &self.poll {
			out.push_str("\n\nPoll:");
			for option in &poll.options {
				let _ = write!(out, "\n- {}", option.title);
			}
		}
		for (i, media) in self.media_attachments.iter().enumerate() {
			let description = media.description.as_deref().map(str::trim).filter(|d| !d.is_empty());
			let _ = write!(out, "\n\nAttachment {}: {}", i + 1, description.unwrap_or("no description"));
		}
		out
	}
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct CustomEmoji {
	pub shortcode: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct StatusContext {
	pub ancestors: Vec<Status>,
	pub descendants: Vec<Status>,
}

impl Status {
	pub fn display_text(&self) -> &str {
		self.plain_text.0.get_or_init(|| strip_html(&self.content))
	}

	pub fn simple_display(&self) -> String {
		let mut out = String::new();
		let content = self.content_with_cw(ContentWarningDisplay::Inline, true);
		if !content.is_empty() {
			out.push_str(&content);
		}
		if let Some(media) = self.media_summary(ContentWarningDisplay::Inline, true) {
			if !out.is_empty() {
				out.push(' ');
			}
			out.push_str(&media);
		}
		if let Some(poll_text) = self.poll_summary() {
			if !out.is_empty() {
				out.push(' ');
			}
			out.push_str(&poll_text);
		}
		out
	}

	/// Fills in `filtered` locally, for statuses from servers that can't apply the user's filters.
	pub fn apply_filters(&mut self, filters: &[Filter]) {
		let text = self.filterable_text().to_lowercase();
		self.filtered =
			filters.iter().filter(|f| f.matches(&text)).map(|f| FilterResult { filter: f.clone() }).collect();
	}

	fn filterable_text(&self) -> String {
		let mut parts = vec![self.spoiler_text.clone(), self.display_text().to_owned()];
		if let Some(poll) = &self.poll {
			parts.extend(poll.options.iter().map(|o| o.title.clone()));
		}
		parts.extend(self.media_attachments.iter().filter_map(|m| m.description.clone()));
		if let Some(reblog) = &self.reblog {
			parts.push(reblog.filterable_text());
		}
		parts.join(
			"

",
		)
	}

	pub fn should_hide(&self, filter_ctx: &FilterContext) -> bool {
		self.filtered.iter().any(|f| f.filter.action == FilterAction::Hide && f.filter.context.contains(filter_ctx))
	}

	pub fn matches_filter(&self, filter: &crate::config::TimelineFilter, current_user_id: Option<&str>) -> bool {
		let is_own_post = current_user_id.is_some_and(|uid| uid == self.account.id);
		let is_reply = self.in_reply_to_id.is_some();
		let is_boost = self.reblog.is_some();
		let is_quote = self.quote.is_some();
		let has_media = !self.media_attachments.is_empty();
		if is_boost {
			if !filter.boosts {
				return false;
			}
		} else if is_own_post {
			if is_reply {
				if !filter.your_replies {
					return false;
				}
			} else if !filter.your_posts {
				return false;
			}
		} else if is_reply {
			let replying_to_me = current_user_id.is_some_and(|uid| self.in_reply_to_account_id.as_deref() == Some(uid));
			let is_thread = self.in_reply_to_account_id.as_deref() == Some(&self.account.id);
			if replying_to_me {
				if !filter.replies_to_me {
					return false;
				}
			} else if is_thread {
				if !filter.threads {
					return false;
				}
			} else if !filter.replies_to_others {
				return false;
			}
		} else if !filter.original_posts {
			return false;
		}
		if is_quote && !filter.quote_posts {
			return false;
		}
		if has_media {
			if !filter.media_posts {
				return false;
			}
		} else if !filter.text_only_posts {
			return false;
		}
		true
	}

	fn filter_warning(&self, filter_ctx: &FilterContext) -> Option<String> {
		self.filtered
			.iter()
			.find(|f| f.filter.action == FilterAction::Warn && f.filter.context.contains(filter_ctx))
			.map(|f| f.filter.title.clone())
	}

	pub fn timeline_display(
		&self,
		options: &TimelineTextOptions,
		cw_expanded: bool,
		post_template: &str,
		boost_template: &str,
		quote_template: &str,
		filter_ctx: &FilterContext,
	) -> String {
		self.reblog.as_ref().map_or_else(
			|| {
				let vars = self.build_template_vars(options, cw_expanded, filter_ctx);
				if self.quote.as_ref().is_some_and(|q| q.quoted_status.is_some()) {
					render_template(quote_template, &vars)
				} else {
					render_template(post_template, &vars)
				}
			},
			|boosted| {
				let mut vars = boosted.build_template_vars(options, cw_expanded, filter_ctx);
				vars.booster = self.account.timeline_display_name(options);
				vars.booster_username = format!("@{}", self.account.acct);
				render_template(boost_template, &vars)
			},
		)
	}

	pub(crate) fn base_display(
		&self,
		options: &TimelineTextOptions,
		cw_expanded: bool,
		filter_ctx: &FilterContext,
	) -> String {
		let vars = self.build_template_vars(options, cw_expanded, filter_ctx);
		if self.quote.as_ref().is_some_and(|q| q.quoted_status.is_some()) {
			render_template(&options.quote_template, &vars)
		} else {
			render_template(&options.post_template, &vars)
		}
	}

	pub(crate) fn build_template_vars(
		&self,
		options: &TimelineTextOptions,
		cw_expanded: bool,
		filter_ctx: &FilterContext,
	) -> PostTemplateVars {
		let author = self.account.timeline_display_name(options);
		let username = format!("@{}", self.account.acct);
		let filter_cw = self.filter_warning(filter_ctx);
		let (content_warning, is_filtered) =
			filter_cw.map_or_else(|| (self.spoiler_text.trim().to_string(), false), |fw| (fw, true));
		let mut content = if is_filtered {
			self.content_with_spoiler(options.cw_display, cw_expanded, &content_warning)
		} else {
			self.content_with_cw(options.cw_display, cw_expanded)
		};
		content = self.without_emoji(&content, options);
		if options.show_link_previews
			&& let Some(card) = self.card_summary()
		{
			if !content.is_empty() {
				content.push(' ');
			}
			content.push_str(&card);
		}
		let relative_time = friendly_time(&self.created_at, TimestampFormat::Relative).unwrap_or_default();
		let absolute_time = if options.uses_absolute_time() {
			friendly_time(&self.created_at, TimestampFormat::Absolute).unwrap_or_default()
		} else {
			String::new()
		};
		let visibility = self.visibility_display();
		let reply_count = count_label(self.replies_count, "reply", "replies");
		let boost_count = count_label(self.reblogs_count, "boost", "boosts");
		let favorite_count = count_label(self.favourites_count, "favorite", "favorites");
		let client = self.client_name().unwrap_or_default();
		let media = self.media_summary(options.cw_display, cw_expanded).unwrap_or_default();
		let poll = self.poll_summary().map_or_else(String::new, |p| format!(" {p}"));
		let (quote_author, quote_username, quote_content, quote_media, quote_poll) =
			self.quote.as_ref().and_then(|q| q.quoted_status.as_ref()).map_or_else(
				|| (String::new(), String::new(), String::new(), String::new(), String::new()),
				|quote| {
					strip_re_prefix(&mut content);
					let author = quote.account.timeline_display_name(options);
					let username = format!("@{}", quote.account.acct);
					let mut content =
						quote.without_emoji(&quote.content_with_cw(options.cw_display, cw_expanded), options);
					// The quoted post can itself be a quote of another post, in which case its
					// content carries the same plain-text "RE: <link>" fallback that ours does.
					strip_re_prefix(&mut content);
					let media = quote
						.media_summary(options.cw_display, cw_expanded)
						.map(|s| format!(" {s}"))
						.unwrap_or_default();
					let poll = quote.poll_summary().map_or_else(String::new, |p| format!(" {p}"));
					(author, username, content, media, poll)
				},
			);
		let favorited = if self.favourited { "favorited".to_owned() } else { String::new() };
		let boosted = if self.reblogged { "boosted".to_owned() } else { String::new() };
		let bookmarked = if self.bookmarked { "bookmarked".to_owned() } else { String::new() };
		let pinned = if self.pinned { "pinned".to_owned() } else { String::new() };
		PostTemplateVars {
			author,
			username,
			content,
			content_warning,
			relative_time,
			absolute_time,
			visibility,
			reply_count,
			boost_count,
			favorite_count,
			client,
			media,
			poll,
			booster: String::new(),
			booster_username: String::new(),
			favoriter: String::new(),
			favoriter_username: String::new(),
			quote_author,
			quote_username,
			quote_content,
			quote_media,
			quote_poll,
			favorited,
			boosted,
			bookmarked,
			pinned,
		}
	}

	fn visibility_display(&self) -> String {
		match self.visibility.as_str() {
			"public" => "Public".to_string(),
			"unlisted" => "Unlisted".to_string(),
			"private" => "Followers only".to_string(),
			"direct" => "Direct".to_string(),
			other => other.to_string(),
		}
	}

	/// `text` from this post, with the emoji the user hides in posts taken out.
	fn without_emoji(&self, text: &str, options: &TimelineTextOptions) -> String {
		let shortcodes: Vec<String> = self.emojis.iter().map(|emoji| emoji.shortcode.clone()).collect();
		strip_post_emojis(text, &shortcodes, options.post_emoji_mode)
	}

	pub fn content_with_cw(&self, cw_display: ContentWarningDisplay, cw_expanded: bool) -> String {
		self.content_with_spoiler(cw_display, cw_expanded, self.spoiler_text.trim())
	}

	fn content_with_spoiler(&self, cw_display: ContentWarningDisplay, cw_expanded: bool, spoiler: &str) -> String {
		let content = self.display_text().to_owned();
		if spoiler.is_empty() {
			return content;
		}
		match cw_display {
			ContentWarningDisplay::Inline => format!("Content warning: {spoiler} - {content}"),
			ContentWarningDisplay::Hidden => content,
			ContentWarningDisplay::WarningOnly => {
				if cw_expanded {
					content
				} else {
					format!("Content warning: {spoiler}")
				}
			}
		}
	}

	fn client_name(&self) -> Option<String> {
		self.application
			.as_ref()
			.map(|app| app.name.as_str())
			.filter(|name| !name.trim().is_empty())
			.map(std::string::ToString::to_string)
	}

	fn media_summary(&self, cw_display: ContentWarningDisplay, cw_expanded: bool) -> Option<String> {
		if self.media_attachments.is_empty() {
			return None;
		}
		let count = self.media_attachments.len();
		let types = self
			.media_attachments
			.iter()
			.map(|media| media.kind.as_str())
			.filter(|kind| !kind.trim().is_empty())
			.collect::<Vec<_>>()
			.join(", ");
		let alt_texts = self
			.media_attachments
			.iter()
			.enumerate()
			.filter_map(|(index, media)| {
				let text = media.description.as_deref().map(str::trim).filter(|text| !text.is_empty())?;
				Some(format!("alt {}: {text}", index + 1))
			})
			.collect::<Vec<_>>()
			.join("; ");
		let mut summary = format!("media {count}");
		if !types.is_empty() {
			let _ = write!(summary, " ({types})");
		}
		if !alt_texts.is_empty() {
			let _ = write!(summary, " [{alt_texts}]");
		}
		if self.sensitive {
			match cw_display {
				ContentWarningDisplay::Inline => Some(format!("Sensitive media - {summary}")),
				ContentWarningDisplay::Hidden => Some(format!("{summary} (marked as sensitive)")),
				ContentWarningDisplay::WarningOnly => {
					if cw_expanded {
						Some(format!("{summary} (marked as sensitive)"))
					} else {
						Some(format!("{count} sensitive media"))
					}
				}
			}
		} else {
			Some(summary)
		}
	}

	fn poll_summary(&self) -> Option<String> {
		let poll = self.poll.as_ref()?;
		let show_results = poll.voted.unwrap_or(false) || poll.expired;
		if show_results {
			let total = poll.votes_count.max(1);
			let options: Vec<String> = poll
				.options
				.iter()
				.map(|opt| {
					let votes = opt.votes_count.unwrap_or(0);
					let pct = votes.saturating_mul(100).saturating_add(total / 2) / total;
					format!("{}: {}%", opt.title, pct)
				})
				.collect();
			Some(format!("[Poll Results: {}]", options.join(", ")))
		} else {
			let options: Vec<String> = poll.options.iter().map(|opt| opt.title.clone()).collect();
			Some(format!("[Poll: {}]", options.join(", ")))
		}
	}

	fn card_summary(&self) -> Option<String> {
		let card = self.card.as_ref()?;
		let title = card.title.as_deref().map(str::trim).filter(|s| !s.is_empty()).unwrap_or("Link preview");
		let mut summary = format!("[Preview: {title}");
		if let Some(provider) = card.provider_name.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
			let _ = write!(summary, " ({provider})");
		}
		if let Some(description) = card.description.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
			let _ = write!(summary, " - {description}");
		}
		summary.push(']');
		Some(summary)
	}
}

/// Strips the plain-text "RE: <link>" fallback that quote posts carry in their content for
/// clients that don't understand structured quotes, leaving just the post's own text.
fn strip_re_prefix(content: &mut String) {
	if content.starts_with("RE: http") {
		if let Some(url_end) = content.find('\n') {
			*content = content[url_end..].trim().to_string();
		} else if content.split_whitespace().count() <= 2 {
			content.clear();
		}
	}
}

fn count_label(count: u64, singular: &str, plural: &str) -> String {
	if count == 0 {
		String::new()
	} else if count == 1 {
		format!("{count} {singular}")
	} else {
		format!("{count} {plural}")
	}
}

#[cfg(test)]
mod tests {
	use super::{QuoteApproval, ScheduledStatus};

	#[test]
	fn a_scheduled_post_reads_whichever_way_the_server_sends_its_reply_id() {
		let post: ScheduledStatus = serde_json::from_value(serde_json::json!({
			"id": "7",
			"scheduled_at": "2026-11-18T17:00:00.000Z",
			"params": {
				"text": "Hello\n  there",
				"spoiler_text": "",
				"visibility": "unlisted",
				"in_reply_to_id": 12345,
				"poll": { "options": ["Yes", "No"], "expires_in": 3600 },
			},
			"media_attachments": [],
		}))
		.unwrap();
		assert!(post.is_reply());
		assert_eq!(post.preview(), "Hello there");
		let details = post.details();
		assert!(details.contains("A reply\nVisibility: Unlisted"), "{details}");
		assert!(details.ends_with("Poll:\n- Yes\n- No"), "{details}");
		assert!(!details.contains("Content warning"), "{details}");
	}

	#[test]
	fn a_scheduled_post_with_nothing_but_media_says_so() {
		let post: ScheduledStatus = serde_json::from_value(serde_json::json!({
			"id": "8",
			"scheduled_at": "2026-11-18T17:00:00.000Z",
			"params": { "text": "", "in_reply_to_id": null },
			"media_attachments": [{ "id": "1", "type": "image", "url": "https://example.social/a.png" }],
		}))
		.unwrap();
		assert!(!post.is_reply());
		assert_eq!(post.preview(), "Media");
	}

	fn approval(json: &str) -> QuoteApproval {
		serde_json::from_str(json).expect("quote_approval should parse")
	}

	#[test]
	fn reads_a_string_current_user() {
		assert_eq!(approval(r#"{"current_user": "denied"}"#).current_user.as_deref(), Some("denied"));
	}

	#[test]
	fn tolerates_a_non_string_current_user() {
		assert_eq!(approval(r#"{"current_user": 5}"#).current_user, None);
		assert_eq!(approval(r#"{"current_user": null}"#).current_user, None);
		assert_eq!(approval("{}").current_user, None);
	}
}
