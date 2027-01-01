use wx_utils::{add_ok_cancel_footer, build_ok_cancel_buttons_on};
use wxdragon::prelude::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SetupChoices {
	pub desktop_shortcut: bool,
	pub run_at_startup: bool,
}

/// Asks what the Windows installer's Tasks page does, with the same boxes checked. `None` if it's canceled.
pub fn show_linux_setup_dialog(parent: &Frame) -> Option<SetupChoices> {
	const PADDING: i32 = 8;
	let dialog = Dialog::builder(parent, "Set Up Fedra").build();
	let panel = Panel::builder(&dialog).build();
	let intro = StaticText::builder(&panel).with_label("Fedra will be added to your applications menu.").build();
	let desktop_shortcut = CheckBox::builder(&panel).with_label("Create a &desktop shortcut").build();
	desktop_shortcut.set_value(true);
	let run_at_startup = CheckBox::builder(&panel).with_label("&Run at startup").build();
	let (ok_button, cancel_button) = build_ok_cancel_buttons_on(&panel, &dialog, "Set Up");
	let sizer = BoxSizer::builder(Orientation::Vertical).build();
	sizer.add(&intro, 0, SizerFlag::Expand | SizerFlag::All, PADDING);
	sizer.add(&desktop_shortcut, 0, SizerFlag::Expand | SizerFlag::All, PADDING);
	sizer.add(&run_at_startup, 0, SizerFlag::Expand | SizerFlag::All, PADDING);
	add_ok_cancel_footer(sizer, ok_button, cancel_button);
	panel.set_sizer(sizer, true);
	let dialog_sizer = BoxSizer::builder(Orientation::Vertical).build();
	dialog_sizer.add(&panel, 1, SizerFlag::Expand, 0);
	dialog.set_sizer_and_fit(dialog_sizer, true);
	dialog.centre();
	desktop_shortcut.set_focus();
	let choices = (dialog.show_modal() == ID_OK).then(|| SetupChoices {
		desktop_shortcut: desktop_shortcut.get_value(),
		run_at_startup: run_at_startup.get_value(),
	});
	dialog.destroy();
	choices
}
