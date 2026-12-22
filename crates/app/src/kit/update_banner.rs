//! Auto-updater corner pop-up banner, restart confirmation dialog while a teacher
//! turn is running, and shared update status copy used by Settings -> General. Uses `tokens.bar.*`
//! dark pop-up tones and a download progress percentage.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, SharedString, TestSupportExt as _, Window, div, px, relative};

use super::corner_card::{self, Drawn};
use super::dialog::{self, Card, Open};
use super::keys;
use super::popup::OnAction;
use super::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::updater::{UpdateSnapshot, UpdateStatus};

const PAGE: &str = "update-banner";

/// Human-readable status line shared by Settings -> General and update checks.
pub(crate) fn update_status_text(snap: &UpdateSnapshot) -> Option<String> {
	match snap.status {
		UpdateStatus::Idle => None,
		UpdateStatus::Checking => Some("Checking for updates…".to_owned()),
		UpdateStatus::Downloading => Some(match (&snap.version, snap.percent) {
			(Some(v), Some(pct)) => format!("Downloading version {v} ({pct}%)…"),
			(Some(v), None) => format!("Downloading version {v}…"),
			(None, Some(pct)) => format!("Downloading an update ({pct}%)…"),
			(None, None) => "Downloading an update…".to_owned(),
		}),
		UpdateStatus::UpToDate => Some("No newer version was found at the last check.".to_owned()),
		UpdateStatus::Downloaded => Some(match &snap.version {
			Some(v) => format!("Version {v} is ready. It will install when you quit the app."),
			None => "An update is ready. It will install when you quit the app.".to_owned(),
		}),
		UpdateStatus::Error => Some("Couldn’t check for updates. Try again later.".to_owned()),
		UpdateStatus::Disabled => Some("Updates are not available in this build.".to_owned()),
		UpdateStatus::MustMove => Some("Move godspeed to your Applications folder to get updates.".to_owned()),
	}
}

/// Callbacks and state rendered by the floating update corner banner.
#[derive(Clone)]
pub(crate) struct UpdateBannerModel {
	pub(crate) snapshot: UpdateSnapshot,
	pub(crate) on_later: OnAction,
	pub(crate) on_restart: OnAction,
}

/// Draws the update corner pop-up card while downloading or once downloaded and ready. When
/// `on_close` is given (a card grown from its title row), the head includes the `×` close key.
pub(crate) fn update_banner(model: UpdateBannerModel, on_close: Option<OnAction>, cx: &App) -> Option<Drawn> {
	let ready = match model.snapshot.status {
		UpdateStatus::Downloaded => true,
		UpdateStatus::Downloading => false,
		_ => return None,
	};
	let tokens = &cx.look().tokens;
	let bar = &tokens.bar;
	let name = match &model.snapshot.version {
		Some(v) => format!("godspeed {v}"),
		None => "A new godspeed".to_owned(),
	};
	let title = SharedString::from(if ready { format!("{name} is ready") } else { format!("{name} is downloading") });
	let body = if ready {
		"Restart now to finish installing, or it installs the next time you quit."
	} else {
		"This happens in the background. Keep working."
	};

	let progress = (!ready).then(|| {
		let pct = model.snapshot.percent.unwrap_or(0).min(100);
		let pct_label = format!("{pct}%");
		v_flex()
			.w_full()
			.gap(px(4.))
			.pt(px(2.))
			.child(div().w_full().h(px(6.)).bg(bar.border).child(div().w(relative(f32::from(pct) / 100.)).h(px(6.)).bg(bar.ink)))
			.child(Words::new(pct_label, Role::Count, tokens.text.two).named(PAGE, "percent"))
	});

	let actions = ready.then(|| {
		let on_later = model.on_later;
		let on_restart = model.on_restart;
		let later = corner_card::key(PAGE, "later", "Later", cx).on_click(move |_, window, cx| on_later(window, cx));
		// A notice comes to the learner, so the page under it keeps the one lit key.
		let restart = corner_card::fit_key(PAGE, "restart", "Restart to update", cx).on_click(move |_, window, cx| on_restart(window, cx));
		corner_card::keys([later, restart])
	});

	let card = corner_card::card("update-banner", cx)
		.child(corner_card::head(PAGE, title.clone(), on_close, cx))
		.child(Words::new(body, Role::Ui, tokens.text.two).named(PAGE, "body").wraps())
		.children(progress)
		.children(actions)
		.test_support();
	Some(Drawn { title, card: card.into_any_element() })
}

/// Confirmation dialog shown when the learner clicks Restart while a teacher turn runs.
pub(crate) fn restart_confirm_dialog(
	open: &Open,
	teacher: &str,
	on_later: OnAction,
	on_restart: OnAction,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let bar = cx.look().tokens.bar;
	let width = dialog::width(px(420.), window, cx);
	let later_btn = keys::plain("restart-update", "later", "Later", cx).on_click({
		let on_later = on_later.clone();
		move |_, window, cx| on_later(window, cx)
	});
	let restart_btn = keys::main("restart-update", "now", "Restart now", cx).on_click(move |_, window, cx| on_restart(window, cx));
	let body = v_flex()
		.w_full()
		.gap(px(18.))
		.child(Words::new(format!("{teacher} is answering you. Restarting stops {teacher}."), Role::Body, bar.muted).named("restart-update", "body").wraps())
		.child(h_flex().w_full().justify_end().gap(px(8.)).child(later_btn).child(restart_btn))
		.into_any_element();
	let card = Card { name: "restart-update", title: "Restart godspeed?".into(), width, body, has_cancel: true };
	dialog::draw(open, card, move |window, cx| on_later(window, cx), window, cx)
}

#[cfg(test)]
mod tests {
	use super::*;

	fn snap(status: UpdateStatus, version: Option<&str>, percent: Option<u8>) -> UpdateSnapshot {
		UpdateSnapshot { status, version: version.map(str::to_owned), percent, revision: 1 }
	}

	#[test]
	fn update_status_text_covers_every_state() {
		assert_eq!(update_status_text(&snap(UpdateStatus::Idle, None, None)), None);
		assert_eq!(update_status_text(&snap(UpdateStatus::Checking, None, None)).as_deref(), Some("Checking for updates…"));
		assert_eq!(
			update_status_text(&snap(UpdateStatus::Downloading, Some("0.7.0"), Some(42))).as_deref(),
			Some("Downloading version 0.7.0 (42%)…")
		);
		assert_eq!(
			update_status_text(&snap(UpdateStatus::Downloading, Some("0.7.0"), None)).as_deref(),
			Some("Downloading version 0.7.0…")
		);
		assert_eq!(
			update_status_text(&snap(UpdateStatus::UpToDate, None, None)).as_deref(),
			Some("No newer version was found at the last check.")
		);
		assert_eq!(
			update_status_text(&snap(UpdateStatus::Downloaded, Some("0.7.0"), None)).as_deref(),
			Some("Version 0.7.0 is ready. It will install when you quit the app.")
		);
		assert_eq!(
			update_status_text(&snap(UpdateStatus::Error, None, None)).as_deref(),
			Some("Couldn’t check for updates. Try again later.")
		);
		assert_eq!(
			update_status_text(&snap(UpdateStatus::Disabled, None, None)).as_deref(),
			Some("Updates are not available in this build.")
		);
		assert_eq!(
			update_status_text(&snap(UpdateStatus::MustMove, None, None)).as_deref(),
			Some("Move godspeed to your Applications folder to get updates.")
		);
	}
}
