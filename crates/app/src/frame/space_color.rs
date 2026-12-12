//! A space's own color, picked in the color part that opens from the space tab's menu. While a
//! strip is dragged the window follows on the same frame; a quick pick glides as a change of
//! space does. Each pick is saved as it lands, so the part has nothing to confirm.

use std::sync::Arc;

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Context, Entity, Hsla, SharedString, Window, px};
use gs_core::contracts::oklch::{Oklch, oklch_of};
use gs_core::contracts::space::SPACE_VIVID;

use super::Frame;
use crate::bridge::SaveWork;
use crate::kit::color_part::{ColorPartSpec, QuickPicks, color_part};
use crate::kit::dialog::{self, Card, Open};
use crate::kit::notice::NoticeSpec;
use crate::kit::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::look::compose::Head;
use crate::look::tint::{free_color, held_lightness, of_space, space_color};
use crate::records::spaces::{SpaceColorPick, save_space_color};

const PAGE: &str = "space-color";
/// The part's width where the window has room for it.
const WIDTH: f32 = 420.;

/// The color part while it is open or leaving.
pub(super) struct SpaceColorPart {
	open: Open,
	space: SharedString,
	/// The space's name, which a refused save's notice says.
	name: SharedString,
	/// The color the strips show, at the held lightness.
	pick: Oklch,
	/// The color the window shows for the space.
	color: Hsla,
	/// Which of the eight the color is, when it is one.
	quick: Option<usize>,
	dragging: bool,
	error: Option<SharedString>,
}

/// A space and the color picked for it, to save.
#[derive(Clone)]
pub(super) struct SpaceColorSave {
	app: Arc<gs_services::App>,
	space: SharedString,
	name: SharedString,
	pick: SpaceColorPick,
}

/// Said in the space's own color part when its color was not saved.
const NOT_SAVED: &str = "Couldn't save this color. Pick it again.";

const SPACE_COLOR_SAVES: SaveWork<Frame, SpaceColorSave, ()> = SaveWork {
	label: "save-space-color",
	line: |frame| &mut frame.space_color_saves,
	save: |job| save_space_color(&job.app, &job.space, job.pick),
	// One waiting save per space, at its newest pick.
	fold: |waiting, job| {
		if waiting.space != job.space {
			return Some(job);
		}
		*waiting = job;
		None
	},
	saved: |_, _, (), _, _| {},
	// In the space's own part when it is open; otherwise a notice that names the space.
	failed: |frame, job, why, _, cx| {
		eprintln!("[frame] couldn't save the color of space {}: {why}", job.space);
		match &mut frame.space_color {
			Some(part) if part.space == job.space => part.error = Some(NOT_SAVED.into()),
			_ => {
				let words = format!("Couldn't save the color of {}. Pick it again.", job.name).into();
				frame.notify_notice(NoticeSpec { space_color: None, words, error: true, undo: None }, cx);
			}
		}
		cx.notify();
	},
};

impl Frame {
	/// The words of the notices on screen, and the error the open color part shows.
	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn space_color_errors(&self) -> (Vec<SharedString>, Option<SharedString>) {
		(self.notices.words(), self.space_color.as_ref().and_then(|part| part.error.clone()))
	}

	/// Opens the color part for the space `id`, starting from its color now.
	pub(crate) fn open_space_color(&mut self, id: SharedString, window: &mut Window, cx: &mut Context<Self>) {
		let lists = self.space_lists(cx);
		let Some(space) = lists.all.iter().find(|space| space.id == id) else { return };
		let pick = space.tint.unwrap_or_else(|| oklch_of(SPACE_VIVID[space.color_index % SPACE_VIVID.len()]));
		let quick = space.tint.is_none().then_some(space.color_index);
		let back_to = window.focused(cx).unwrap_or_else(|| self.focus.clone());
		self.space_color = Some(SpaceColorPart {
			open: Open::new(back_to, window, cx),
			space: id,
			name: space.name.clone(),
			pick: Oklch { lightness: held_lightness(), ..pick },
			color: of_space(space),
			quick,
			dragging: false,
			error: None,
		});
		cx.notify();
	}

	fn close_space_color(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if let Some(part) = &mut self.space_color {
			part.open.close(window, cx);
		}
		cx.notify();
	}

	/// The window follows a strip being dragged, at once; nothing is saved yet.
	fn slide_space_color(&mut self, pick: Oklch, cx: &mut Context<Self>) {
		if let Some(part) = &mut self.space_color {
			(part.pick, part.color, part.quick, part.dragging) = (pick, free_color(pick), None, true);
		}
		cx.notify();
	}

	/// Shows and saves the color picked: a strip let go or stepped, or one of the eight.
	pub(crate) fn pick_space_color(&mut self, pick: SpaceColorPick, cx: &mut Context<Self>) {
		let Some(part) = &mut self.space_color else { return };
		match pick {
			SpaceColorPick::Free(free) => (part.pick, part.color, part.quick) = (free, free_color(free), None),
			SpaceColorPick::Quick(index) => {
				let vivid = SPACE_VIVID[index % SPACE_VIVID.len()];
				(part.pick, part.color, part.quick) = (Oklch { lightness: held_lightness(), ..oklch_of(vivid) }, space_color(Some(index)), Some(index));
			}
		}
		part.dragging = false;
		part.error = None;
		cx.notify();
		let (space, name) = (part.space.clone(), part.name.clone());
		let Some(app) = self.app.clone() else { return };
		self.space_color_saves.push(SpaceColorSave { app, space, name, pick }, SPACE_COLOR_SAVES, cx);
	}

	/// The color the window is drawn in, and whether it follows at once (a strip being dragged)
	/// rather than gliding. While the color part is open it previews the part's color, whichever
	/// space the part is for; as it closes the window glides back to the open space's color. The
	/// open space's own part keeps its color while closing, which is the color just saved.
	pub(super) fn space_color_drawn(&self, head: &Head) -> (Option<Hsla>, bool) {
		let space = head.space();
		match &self.space_color {
			Some(part) if !part.open.closing() || space.is_some_and(|space| space.id == part.space) => (Some(part.color), part.dragging),
			_ => (space.map(of_space), false),
		}
	}

	/// The color part over the page, while it is open or leaving.
	pub(super) fn space_color_part(&mut self, frame: &Entity<Self>, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
		if self.space_color.as_ref().is_some_and(|part| part.open.gone(window, cx)) {
			self.space_color = None;
		}
		let part = self.space_color.as_ref()?;
		let (slide, end, quick, close) = (frame.clone(), frame.clone(), frame.clone(), frame.clone());
		let spec = ColorPartSpec {
			page: PAGE,
			name: "color",
			pick: part.pick,
			quick: Some(QuickPicks {
				current: part.quick,
				on_pick: std::rc::Rc::new(move |index, _, cx| quick.update(cx, |frame, cx| frame.pick_space_color(SpaceColorPick::Quick(index), cx))),
			}),
			on_slide: std::rc::Rc::new(move |pick, _, cx| slide.update(cx, |frame, cx| frame.slide_space_color(pick, cx))),
			on_pick: std::rc::Rc::new(move |pick, _, cx| end.update(cx, |frame, cx| frame.pick_space_color(SpaceColorPick::Free(pick), cx))),
		};
		let error = part.error.clone().map(|why| Words::new(why, Role::Ui, cx.look().tokens.error_ink()).named(PAGE, "error").wraps());
		let body = gpui_kit::component::v_flex().w_full().gap(px(16.)).child(color_part(spec, window, cx)).children(error).into_any_element();
		let card = Card { name: PAGE, title: "Color".into(), width: dialog::width(px(WIDTH), window, cx), body, has_cancel: false };
		let open = part.open.clone();
		Some(dialog::draw(&open, card, move |window, cx| close.update(cx, |frame, cx| frame.close_space_color(window, cx)), window, cx))
	}
}
