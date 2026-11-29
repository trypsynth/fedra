use std::{cell::RefCell, rc::Rc};

use wx_utils::{add_ok_cancel_footer, build_ok_cancel_buttons_on};
use wxdragon::prelude::*;

use super::user_actions;
use crate::{
	mastodon::{Account as MastodonAccount, Mention, Tag},
	network::{mute_tag, unmute_tag},
	responses::{tag_following_changed, tag_muted_changed},
	ui::{commands::Requests, dialogs::UserLookupAction},
};

pub struct ProfileDialog {
	dialog: Dialog,
	relationship: Rc<RefCell<Option<crate::mastodon::Relationship>>>,
	profile_text: TextCtrl,
	account: Rc<RefCell<MastodonAccount>>,
	/// The names of the hashtags the account features, once they've loaded.
	featured_tags: Rc<RefCell<Vec<String>>>,
	is_own_account: bool,
}

impl ProfileDialog {
	pub fn new<F, C>(
		frame: &Frame,
		account: MastodonAccount,
		current_user_id: Option<&str>,
		requests: Requests,
		ui_tx: crate::ui_wake::UiCommandSender,
		on_view_timeline: F,
		on_close: C,
	) -> Self
	where
		F: Fn() + 'static + Clone,
		C: Fn() + 'static + Clone,
	{
		let is_own_account = current_user_id.is_some_and(|id| id == account.id);
		let title = format!("Profile for {}", account.display_name_or_username());
		let dialog = Dialog::builder(frame, &title).with_size(500, 400).build();
		let panel = Panel::builder(&dialog).build();
		let main_sizer = BoxSizer::builder(Orientation::Vertical).build();
		let profile_text = TextCtrl::builder(&panel)
			.with_style(TextCtrlStyle::MultiLine | TextCtrlStyle::ReadOnly | TextCtrlStyle::DontWrap)
			.build();
		profile_text.set_value(&account.profile_display());
		let button_sizer = BoxSizer::builder(Orientation::Horizontal).build();
		let actions_button = Button::builder(&panel).with_label("&Actions...").build();
		let timeline_button = Button::builder(&panel).with_id(ID_OK).with_label("View &Timeline").build();
		let close_button = Button::builder(&panel).with_id(ID_CANCEL).with_label("&Close").build();
		close_button.set_default();
		button_sizer.add(&actions_button, 0, SizerFlag::Right, 8);
		button_sizer.add(&timeline_button, 0, SizerFlag::Right, 8);
		button_sizer.add_stretch_spacer(1);
		button_sizer.add(&close_button, 0, SizerFlag::Right, 8);
		main_sizer.add(&profile_text, 1, SizerFlag::Expand | SizerFlag::All, 8);
		main_sizer.add_sizer(
			&button_sizer,
			0,
			SizerFlag::Expand | SizerFlag::Left | SizerFlag::Right | SizerFlag::Bottom,
			8,
		);
		panel.set_sizer(main_sizer, true);
		let dialog_sizer = BoxSizer::builder(Orientation::Vertical).build();
		dialog_sizer.add(&panel, 1, SizerFlag::Expand, 0);
		dialog.set_sizer(dialog_sizer, true);
		dialog.set_escape_id(ID_CANCEL);
		let relationship: Rc<RefCell<Option<crate::mastodon::Relationship>>> = Rc::new(RefCell::new(None));
		let account_rc = Rc::new(RefCell::new(account));
		user_actions::setup_actions_button(
			panel,
			actions_button,
			account_rc.clone(),
			relationship.clone(),
			requests,
			ui_tx,
		);
		let dlg_timeline = dialog;
		let on_view_timeline = on_view_timeline;
		timeline_button.on_click(move |_| {
			on_view_timeline();
			dlg_timeline.close(true);
		});
		let dlg_close = dialog;
		close_button.on_click(move |_| {
			dlg_close.close(true);
		});
		let on_close_win = on_close;
		dialog.on_close(move |_| {
			on_close_win();
		});
		dialog.centre();
		Self { dialog, relationship, profile_text, account: account_rc, featured_tags: Rc::default(), is_own_account }
	}

	pub fn show(&self) {
		self.dialog.show(true);
	}

	pub const fn dialog_handle(&self) -> Dialog {
		self.dialog
	}

	pub fn destroy(&self) {
		self.dialog.destroy();
	}

	pub fn update_account(&self, account: &MastodonAccount) {
		self.account.replace(account.clone());
		self.dialog.set_label(&format!("Profile for {}", account.display_name_or_username()));
		self.refresh_text();
	}

	pub fn update_relationship(&self, relationship: &crate::mastodon::Relationship) {
		*self.relationship.borrow_mut() = Some(relationship.clone());
		self.refresh_text();
	}

	pub fn update_featured_tags(&self, names: Vec<String>) {
		*self.featured_tags.borrow_mut() = names;
		self.refresh_text();
	}

	/// The profile as far as it's known, since the relationship and featured hashtags each arrive in their own time.
	fn refresh_text(&self) {
		let mut text = self.account.borrow().profile_display();
		let featured = self.featured_tags.borrow();
		if !featured.is_empty() {
			let tags: Vec<String> = featured.iter().map(|name| format!("#{name}")).collect();
			text.push_str("\nFeatured hashtags: ");
			text.push_str(&tags.join(", "));
		}
		if let Some(relationship) = self.relationship.borrow().as_ref() {
			user_actions::append_relationship_text(&mut text, relationship, self.is_own_account);
		}
		self.profile_text.set_value(&text);
	}
}

pub fn prompt_for_mentions(
	frame: &Frame,
	mentions: &[crate::mastodon::Mention],
) -> Option<(Mention, UserLookupAction)> {
	const ID_VIEW_TIMELINE: i32 = 10041;
	let dialog = Dialog::builder(frame, "Mentions").with_size(500, 300).build();
	let panel = Panel::builder(&dialog).build();
	let main_sizer = BoxSizer::builder(Orientation::Vertical).build();
	let list_label = StaticText::builder(&panel).with_label("Users mentioned in post:").build();
	let mention_list = ListBox::builder(&panel).build();
	for mention in mentions {
		mention_list.append(&format!("@{}", mention.acct));
	}
	if !mentions.is_empty() {
		mention_list.set_selection(0, true);
	}
	let button_sizer = BoxSizer::builder(Orientation::Horizontal).build();
	let open_button = Button::builder(&panel).with_id(ID_OK).with_label("View &Profile").build();
	open_button.set_default();
	let timeline_button = Button::builder(&panel).with_id(ID_VIEW_TIMELINE).with_label("View &Timeline").build();
	let close_button = Button::builder(&panel).with_id(ID_CANCEL).with_label("Close").build();
	button_sizer.add(&open_button, 0, SizerFlag::Right, 8);
	button_sizer.add(&timeline_button, 0, SizerFlag::Right, 8);
	button_sizer.add_stretch_spacer(1);
	button_sizer.add(&close_button, 0, SizerFlag::Right, 8);
	main_sizer.add(&list_label, 0, SizerFlag::Expand | SizerFlag::All, 8);
	main_sizer.add(&mention_list, 1, SizerFlag::Expand | SizerFlag::Left | SizerFlag::Right, 8);
	main_sizer.add_sizer(&button_sizer, 0, SizerFlag::Expand | SizerFlag::All, 8);
	panel.set_sizer(main_sizer, true);
	let dialog_sizer = BoxSizer::builder(Orientation::Vertical).build();
	dialog_sizer.add(&panel, 1, SizerFlag::Expand, 0);
	dialog.set_sizer(dialog_sizer, true);
	dialog.set_affirmative_id(ID_OK);
	dialog.set_escape_id(ID_CANCEL);
	let dialog_timeline = dialog;
	timeline_button.on_click(move |_| {
		dialog_timeline.end_modal(ID_VIEW_TIMELINE);
	});
	dialog.centre();
	let result = dialog.show_modal();
	let selection = mention_list.get_selection();
	dialog.destroy();
	if result == ID_CANCEL {
		return None;
	}
	let mention = selection.and_then(|sel| mentions.get(sel as usize).cloned())?;
	let action = if result == ID_VIEW_TIMELINE { UserLookupAction::Timeline } else { UserLookupAction::Profile };
	Some((mention, action))
}

pub fn prompt_for_account_list(
	frame: &Frame,
	title: &str,
	label: &str,
	accounts: &[MastodonAccount],
) -> Option<(MastodonAccount, UserLookupAction)> {
	const ID_VIEW_TIMELINE: i32 = 10043;
	let dialog = Dialog::builder(frame, title).with_size(500, 300).build();
	let panel = Panel::builder(&dialog).build();
	let main_sizer = BoxSizer::builder(Orientation::Vertical).build();
	let list_label = StaticText::builder(&panel).with_label(label).build();
	let account_list = ListBox::builder(&panel).build();
	for account in accounts {
		let name = account.display_name_or_username();
		let entry =
			if name.is_empty() { format!("@{}", account.acct) } else { format!("{} (@{})", name, account.acct) };
		account_list.append(&entry);
	}
	if !accounts.is_empty() {
		account_list.set_selection(0, true);
	}
	let button_sizer = BoxSizer::builder(Orientation::Horizontal).build();
	let open_button = Button::builder(&panel).with_id(ID_OK).with_label("View &Profile").build();
	open_button.set_default();
	let timeline_button = Button::builder(&panel).with_id(ID_VIEW_TIMELINE).with_label("View &Timeline").build();
	let close_button = Button::builder(&panel).with_id(ID_CANCEL).with_label("Close").build();
	button_sizer.add(&open_button, 0, SizerFlag::Right, 8);
	button_sizer.add(&timeline_button, 0, SizerFlag::Right, 8);
	button_sizer.add_stretch_spacer(1);
	button_sizer.add(&close_button, 0, SizerFlag::Right, 8);
	main_sizer.add(&list_label, 0, SizerFlag::Expand | SizerFlag::All, 8);
	main_sizer.add(&account_list, 1, SizerFlag::Expand | SizerFlag::Left | SizerFlag::Right, 8);
	main_sizer.add_sizer(&button_sizer, 0, SizerFlag::Expand | SizerFlag::All, 8);
	panel.set_sizer(main_sizer, true);
	let dialog_sizer = BoxSizer::builder(Orientation::Vertical).build();
	dialog_sizer.add(&panel, 1, SizerFlag::Expand, 0);
	dialog.set_sizer(dialog_sizer, true);
	dialog.set_affirmative_id(ID_OK);
	dialog.set_escape_id(ID_CANCEL);
	let dialog_timeline = dialog;
	timeline_button.on_click(move |_| {
		dialog_timeline.end_modal(ID_VIEW_TIMELINE);
	});
	dialog.centre();
	let result = dialog.show_modal();
	let selection = account_list.get_selection();
	dialog.destroy();
	if result == ID_CANCEL {
		return None;
	}
	let account = selection.and_then(|sel| accounts.get(sel as usize).cloned())?;
	let action = if result == ID_VIEW_TIMELINE { UserLookupAction::Timeline } else { UserLookupAction::Profile };
	Some((account, action))
}

pub fn prompt_for_account_selection(
	frame: &Frame,
	accounts: &[&MastodonAccount],
	labels: &[&str],
) -> Option<(MastodonAccount, UserLookupAction)> {
	const ID_VIEW_TIMELINE: i32 = 10042;
	let dialog = Dialog::builder(frame, "Select User").with_size(400, 150).build();
	let panel = Panel::builder(&dialog).build();
	let main_sizer = BoxSizer::builder(Orientation::Vertical).build();
	let list_label = StaticText::builder(&panel).with_label("User:").build();
	let choices: Vec<String> = labels.iter().map(std::string::ToString::to_string).collect();
	let combo = Choice::builder(&panel).with_choices(choices).build();
	combo.set_selection(0);
	let button_sizer = BoxSizer::builder(Orientation::Horizontal).build();
	let profile_button = Button::builder(&panel).with_id(ID_OK).with_label("View &Profile").build();
	profile_button.set_default();
	let timeline_button = Button::builder(&panel).with_id(ID_VIEW_TIMELINE).with_label("View &Timeline").build();
	let cancel_button = Button::builder(&panel).with_id(ID_CANCEL).with_label("Cancel").build();
	button_sizer.add(&profile_button, 0, SizerFlag::Right, 8);
	button_sizer.add(&timeline_button, 0, SizerFlag::Right, 8);
	button_sizer.add_stretch_spacer(1);
	button_sizer.add(&cancel_button, 0, SizerFlag::Right, 8);
	main_sizer.add(&list_label, 0, SizerFlag::Expand | SizerFlag::All, 8);
	main_sizer.add(&combo, 0, SizerFlag::Expand | SizerFlag::Left | SizerFlag::Right, 8);
	main_sizer.add_sizer(&button_sizer, 0, SizerFlag::Expand | SizerFlag::All, 8);
	panel.set_sizer(main_sizer, true);
	let dialog_sizer = BoxSizer::builder(Orientation::Vertical).build();
	dialog_sizer.add(&panel, 1, SizerFlag::Expand, 0);
	dialog.set_sizer(dialog_sizer, true);
	dialog.set_affirmative_id(ID_OK);
	dialog.set_escape_id(ID_CANCEL);
	let dialog_timeline = dialog;
	timeline_button.on_click(move |_| {
		dialog_timeline.end_modal(ID_VIEW_TIMELINE);
	});
	dialog.centre();
	#[cfg(target_os = "macos")]
	crate::ui::mac_focus::open_on(&combo);
	let result = dialog.show_modal();
	let selection = combo.get_selection();
	dialog.destroy();
	if result == ID_CANCEL {
		return None;
	}
	let account = selection.and_then(|sel| accounts.get(sel as usize).copied()).cloned()?;
	let action = if result == ID_VIEW_TIMELINE { UserLookupAction::Timeline } else { UserLookupAction::Profile };
	Some((account, action))
}

pub fn prompt_for_account_choice(
	parent: &dyn WxWidget,
	accounts: &[&MastodonAccount],
	labels: &[&str],
) -> Option<MastodonAccount> {
	let dialog = Dialog::builder(parent, "Select User").with_size(400, 150).build();
	let panel = Panel::builder(&dialog).build();
	let main_sizer = BoxSizer::builder(Orientation::Vertical).build();
	let list_label = StaticText::builder(&panel).with_label("User:").build();
	let choices: Vec<String> = labels.iter().map(std::string::ToString::to_string).collect();
	let combo = Choice::builder(&panel).with_choices(choices).build();
	combo.set_selection(0);
	let (ok_button, cancel_button) = build_ok_cancel_buttons_on(&panel, &dialog, "OK");
	main_sizer.add(&list_label, 0, SizerFlag::Expand | SizerFlag::All, 8);
	main_sizer.add(&combo, 0, SizerFlag::Expand | SizerFlag::Left | SizerFlag::Right, 8);
	add_ok_cancel_footer(main_sizer, ok_button, cancel_button);
	panel.set_sizer(main_sizer, true);
	let dialog_sizer = BoxSizer::builder(Orientation::Vertical).build();
	dialog_sizer.add(&panel, 1, SizerFlag::Expand, 0);
	dialog.set_sizer(dialog_sizer, true);
	dialog.centre();
	#[cfg(target_os = "macos")]
	crate::ui::mac_focus::open_on(&combo);
	let result = dialog.show_modal();
	let selection = combo.get_selection();
	dialog.destroy();
	if result != ID_OK {
		return None;
	}
	selection.and_then(|sel| accounts.get(sel as usize).copied()).cloned()
}

#[derive(Clone)]
pub struct HashtagDialog {
	dialog: Dialog,
	list: ListBox,
	action_button: Button,
	mute_button: Button,
	tags: Rc<RefCell<Vec<crate::mastodon::Tag>>>,
}

impl HashtagDialog {
	/// `title` and `label` say whose hashtags these are: a post's, or the ones the user follows.
	pub fn new<F>(
		frame: &Frame,
		title: &str,
		label: &str,
		tags: Vec<Tag>,
		requests: Requests,
		ui_tx: crate::ui_wake::UiCommandSender,
		on_close: F,
	) -> Self
	where
		F: Fn() + 'static + Clone,
	{
		let dialog = Dialog::builder(frame, title).with_size(500, 300).build();
		let panel = Panel::builder(&dialog).build();
		let main_sizer = BoxSizer::builder(Orientation::Vertical).build();
		let list_label = StaticText::builder(&panel).with_label(label).build();
		let tag_list = ListBox::builder(&panel).build();
		let format_tag = |tag: &crate::mastodon::Tag| -> String {
			let mut status = String::new();
			if tag.following {
				status.push_str(" (Following)");
			}
			if tag.muted {
				status.push_str(" (Muted)");
			}
			format!("#{}{}", tag.name, status)
		};
		for tag in &tags {
			tag_list.append(&format_tag(tag));
		}
		if !tags.is_empty() {
			tag_list.set_selection(0, true);
		}
		let button_sizer = BoxSizer::builder(Orientation::Horizontal).build();
		let view_timeline_button = Button::builder(&panel).with_label("View Timeline").build();
		let action_button = Button::builder(&panel).with_label("Follow").build();
		let mute_button = Button::builder(&panel).with_label("Mute").build();
		let close_button = Button::builder(&panel).with_id(ID_CANCEL).with_label("Close").build();
		close_button.set_default();
		button_sizer.add(&view_timeline_button, 0, SizerFlag::Right, 8);
		button_sizer.add(&action_button, 0, SizerFlag::Right, 8);
		button_sizer.add(&mute_button, 0, SizerFlag::Right, 8);
		button_sizer.add_stretch_spacer(1);
		button_sizer.add(&close_button, 0, SizerFlag::Right, 8);
		main_sizer.add(&list_label, 0, SizerFlag::Expand | SizerFlag::All, 8);
		main_sizer.add(&tag_list, 1, SizerFlag::Expand | SizerFlag::Left | SizerFlag::Right, 8);
		main_sizer.add_sizer(&button_sizer, 0, SizerFlag::Expand | SizerFlag::All, 8);
		panel.set_sizer(main_sizer, true);
		let dialog_sizer = BoxSizer::builder(Orientation::Vertical).build();
		dialog_sizer.add(&panel, 1, SizerFlag::Expand, 0);
		dialog.set_sizer(dialog_sizer, true);
		let tags_rc = Rc::new(RefCell::new(tags));
		let handle = Self { dialog, list: tag_list, action_button, mute_button, tags: tags_rc.clone() };
		let update_button_state = {
			let tags = tags_rc.clone();
			let view_btn = view_timeline_button;
			let btn = action_button;
			let mute_btn = mute_button;
			let list = tag_list;
			move || {
				if let Some(sel) = list.get_selection() {
					if let Some(tag) = tags.borrow().get(sel as usize) {
						view_btn.enable(true);
						btn.enable(true);
						mute_btn.enable(true);
						if tag.following {
							btn.set_label("Unfollow");
						} else {
							btn.set_label("Follow");
						}
						if tag.muted {
							mute_btn.set_label("Unmute");
						} else {
							mute_btn.set_label("Mute");
						}
					} else {
						view_btn.enable(false);
						btn.enable(false);
						mute_btn.enable(false);
					}
				} else {
					view_btn.enable(false);
					btn.enable(false);
					mute_btn.enable(false);
				}
			}
		};
		update_button_state();
		let update_on_sel = update_button_state;
		tag_list.on_selection_changed(move |_| {
			update_on_sel();
		});
		let tags_view = tags_rc.clone();
		let list_view = tag_list;
		let ui_tx_view = ui_tx;
		let dlg_view = dialog;
		view_timeline_button.on_click(move |_| {
			if let Some(sel) = list_view.get_selection() {
				let index = sel as usize;
				let tags_borrow = tags_view.borrow();
				if let Some(tag) = tags_borrow.get(index) {
					let _ = ui_tx_view.send(crate::ui::commands::UiCommand::OpenTimeline(
						crate::timeline::TimelineType::Hashtag { name: tag.name.clone() },
					));
					dlg_view.close(true);
				}
			}
		});
		let tags_action = tags_rc.clone();
		let list_action = tag_list;
		let requests_action = requests.clone();
		action_button.on_click(move |_| {
			let Some(tag) = list_action.get_selection().and_then(|sel| tags_action.borrow().get(sel as usize).cloned())
			else {
				return;
			};
			let name = tag.name;
			let follow = !tag.following;
			requests_action.request(
				{
					let name = name.clone();
					move |client, token| {
						if follow { client.follow_tag(token, &name) } else { client.unfollow_tag(token, &name) }
					}
				},
				move |ctx, result| tag_following_changed(ctx, &name, &result, follow),
			);
		});
		let tags_mute = tags_rc;
		let list_mute = tag_list;
		mute_button.on_click(move |_| {
			let Some(tag) = list_mute.get_selection().and_then(|sel| tags_mute.borrow().get(sel as usize).cloned())
			else {
				return;
			};
			let name = tag.name;
			let mute = !tag.muted;
			requests.request(
				{
					let name = name.clone();
					move |client, token| {
						if mute { mute_tag(client, token, &name) } else { unmute_tag(client, token, &name) }
					}
				},
				move |ctx, result| tag_muted_changed(ctx, &name, &result, mute),
			);
		});
		let dlg = dialog;
		close_button.on_click(move |_| {
			dlg.close(true);
		});
		let on_close_win = on_close;
		dialog.on_close(move |_| {
			on_close_win();
		});
		handle
	}

	pub fn show(&self) {
		self.dialog.show(true);
	}

	pub fn destroy(&self) {
		self.dialog.destroy();
	}

	pub fn update_tag(&self, name: &str, following: bool) {
		let mut tags = self.tags.borrow_mut();
		let mut index = None;
		for (i, tag) in tags.iter_mut().enumerate() {
			if tag.name.eq_ignore_ascii_case(name) {
				tag.following = following;
				index = Some(i);
			}
		}
		if let Some(i) = index {
			let format_tag = |tag: &crate::mastodon::Tag| -> String {
				let mut status = String::new();
				if tag.following {
					status.push_str(" (Following)");
				}
				if tag.muted {
					status.push_str(" (Muted)");
				}
				format!("#{}{}", tag.name, status)
			};
			let sel = self.list.get_selection();
			self.list.clear();
			for t in tags.iter() {
				self.list.append(&format_tag(t));
			}
			if let Some(s) = sel {
				self.list.set_selection(s, true);
			}
			if let Ok(i_u32) = u32::try_from(i)
				&& sel == Some(i_u32)
			{
				if following {
					self.action_button.set_label("Unfollow");
				} else {
					self.action_button.set_label("Follow");
				}
			}
		}
	}

	pub fn update_tag_muted(&self, name: &str, muted: bool) {
		let mut tags = self.tags.borrow_mut();
		let mut index = None;
		for (i, tag) in tags.iter_mut().enumerate() {
			if tag.name.eq_ignore_ascii_case(name) {
				tag.muted = muted;
				index = Some(i);
			}
		}
		if let Some(i) = index {
			let format_tag = |tag: &crate::mastodon::Tag| -> String {
				let mut status = String::new();
				if tag.following {
					status.push_str(" (Following)");
				}
				if tag.muted {
					status.push_str(" (Muted)");
				}
				format!("#{}{}", tag.name, status)
			};
			let sel = self.list.get_selection();
			self.list.clear();
			for t in tags.iter() {
				self.list.append(&format_tag(t));
			}
			if let Some(s) = sel {
				self.list.set_selection(s, true);
			}
			if let Ok(i_u32) = u32::try_from(i)
				&& sel == Some(i_u32)
			{
				if muted {
					self.mute_button.set_label("Unmute");
				} else {
					self.mute_button.set_label("Mute");
				}
			}
		}
	}
}
