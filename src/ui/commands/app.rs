//! Application-level commands: window visibility, help, and shutdown.

use std::{
	cell::RefCell,
	time::{Duration, Instant},
};

use wx_utils::{
	confirm, post_to_ui,
	tasks::{sleep, spawn_for},
};
use wxdragon::prelude::*;

use super::{UiCommand, UiCommandContext, deferred, post};
use crate::{
	AppState, PendingPost,
	ui::{dialogs, menu::relabel_menus},
};

pub(super) fn show_or_hide_window(ctx: &mut UiCommandContext<'_>) {
	let tray_hidden = ctx.tray_hidden;
	if let Some(app_shell) = ctx.state.app_shell.clone() {
		app_shell.show_or_hide(tray_hidden);
	}
	// Saved right away rather than on exit, since a Windows shutdown can end the process before
	// AppClosing runs, and that's the case where an autostarted Fedra needs to remember it.
	if ctx.state.config.saved_window_hidden != tray_hidden.get() {
		ctx.state.config.saved_window_hidden = tray_hidden.get();
		let _ = ctx.state.save_config();
	}
}

pub(super) fn set_quick_action_keys_enabled(ctx: &mut UiCommandContext<'_>, enabled: bool) {
	let state = &mut *ctx.state;
	let frame = ctx.frame;
	let live_region = ctx.live_region;
	let quick_action_keys_enabled = ctx.quick_action_keys_enabled;
	state.config.quick_action_keys = enabled;
	quick_action_keys_enabled.set(enabled);
	let _ = state.save_config();
	let msg = if enabled { "Quick keys enabled" } else { "Quick keys disabled" };
	live_region.announce(msg);
	if let Some(mb) = frame.get_menu_bar() {
		relabel_menus(&mb, state);
	}
}

pub(super) fn view_help(ctx: &mut UiCommandContext<'_>) {
	let live_region = ctx.live_region;
	let path = crate::resource_dir().join("readme.html");
	if path.exists() {
		live_region.announce("Opening help");
		let _ = wxdragon::utils::launch_default_browser(
			&path.to_string_lossy(),
			wxdragon::utils::BrowserLaunchFlags::Default,
		);
	} else {
		live_region.announce("Help file not found");
		deferred::error(ctx, anyhow::anyhow!("The help file is missing. Try reinstalling Fedra."));
	}
}

pub(super) fn show_window(ctx: &mut UiCommandContext<'_>) {
	if let Some(app_shell) = ctx.state.app_shell.clone() {
		app_shell.come_forward(ctx.tray_hidden);
		return;
	}
	let frame = ctx.frame;
	if !frame.is_shown() {
		frame.show(true);
		ctx.tray_hidden.set(false);
	}
	if frame.is_iconized() {
		frame.iconize(false);
	}
	frame.raise();
}

pub(super) fn check_for_updates(ctx: &mut UiCommandContext<'_>) {
	crate::ui::update_check::run_update_check(*ctx.frame, ctx.state.config.update_channel, false, ctx.ui_tx.clone());
}

pub(super) fn app_closing(ctx: &mut UiCommandContext<'_>) {
	let _ = ctx.state.save_config();
	crate::read_position::sync_before_exit(ctx.state);
	crate::exit_now();
}

thread_local! {
	/// The question about exiting that's waiting for an answer, and the window it's asked over.
	static EXIT_QUESTION: RefCell<Option<(Frame, String)>> = const { RefCell::new(None) };
}

/// How long an update waits for the server to answer, out of the 15 seconds before the installer ends Fedra itself.
const UPDATE_WAIT: Duration = Duration::from_secs(8);

/// Asks first if exiting would lose something.
pub(super) fn exit_app(ctx: &mut UiCommandContext<'_>) {
	let Some(warning) = exit_warning(ctx.state, ctx.handles.unanswered.get()) else {
		ctx.frame.close(true);
		return;
	};
	show_window(ctx);
	let asking = EXIT_QUESTION.replace(Some((*ctx.frame, format!("{warning} Exit anyway?")))).is_some();
	if !asking {
		// Not through `deferred`, where it would wait for the compose dialog it's about to close.
		post_to_ui(ask_to_exit);
	}
}

fn ask_to_exit() {
	let Some((frame, question)) = EXIT_QUESTION.with_borrow(Clone::clone) else { return };
	let exit = dialogs::open_compose_dialog()
		.map_or_else(|| confirm(&frame, &question, "Exit Fedra"), |dialog| confirm(&dialog, &question, "Exit Fedra"));
	EXIT_QUESTION.set(None);
	if exit {
		frame.close(true);
	}
}

/// What exiting now would lose, if anything. `unanswered` is how many things the server hasn't answered.
pub(super) fn exit_warning(state: &AppState, unanswered: usize) -> Option<String> {
	let mut warnings = Vec::new();
	if state.config.confirm_discard && dialogs::open_draft().is_some() {
		warnings.push("The post you're writing will be lost.");
	}
	if !state.pending_posts.is_empty() {
		warnings.push("A post is still being sent, and may not go through.");
	} else if unanswered > 0 {
		warnings.push("Your last change is still being sent, and may not go through.");
	}
	if held_drafts(state).next().is_some() || !post::waiting_drafts().is_empty() {
		warnings.push("A post that failed to send hasn't been reopened yet, and will be lost.");
	}
	(!warnings.is_empty()).then(|| warnings.join(" "))
}

/// Posts that failed to send from accounts that haven't been shown since.
fn held_drafts(state: &AppState) -> impl Iterator<Item = &PendingPost> {
	state.held_commands.values().flatten().filter_map(|command| match command {
		UiCommand::RecoverDraft(post) => Some(&**post),
		_ => None,
	})
}

/// Waits a little for what's being sent, then exits, keeping anything unsent to reopen after the update.
pub(super) fn exit_for_update(ctx: &UiCommandContext<'_>) {
	let handles = ctx.handles.clone();
	spawn_for(ctx.frame, async move {
		let started = Instant::now();
		while handles.unanswered.get() > 0 && started.elapsed() < UPDATE_WAIT {
			sleep(Duration::from_millis(100)).await;
		}
		handles
			.with_ctx(|ctx| {
				let state = &mut *ctx.state;
				let mut unsent: Vec<PendingPost> = held_drafts(state).cloned().collect();
				unsent.extend(state.pending_posts.values().cloned());
				unsent.extend(post::waiting_drafts());
				unsent.extend(post::open_draft());
				state.config.unsent_posts = unsent;
				ctx.frame.close(true);
			})
			.await;
	});
}
