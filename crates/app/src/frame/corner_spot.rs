//! The corner card: one at a time in the window's bottom right corner, so the page is never covered
//! by more than one. The card that wants the corner most shows (`card_to_show`). When it is
//! answered, or another wants the corner more, it leaves with the look's pop move, and only then does
//! the next come in with it. Under reduced motion the next fades in over it as it fades out.
//!
//! A card rests whole only where it would lie over none of the page (`form_at_rest`): on the space
//! page, as the page tells where its parts would lie under it; on every other page it rests as its
//! title. Pressing the title opens the whole card over the page, which keeps only the title's room;
//! a press outside it or Esc closes it, and it stays open through a resize until then.

use std::collections::HashSet;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

use gpui_kit::{AnyElement, App, AvailableSpace, Context, Pixels, SharedString, Size, Window, px, size};

use super::Frame;
use super::check_offer::{OfferAnswer, checked_space_name};
use crate::derive::corner_card::{CardForm, CornerCard, card_to_show, form_at_rest, gap_to_show, overdue_to_ask, room_beside, title_max_width};
use crate::derive::space_page::Rect;
use crate::kit::corner_card::{Drawn, Stand, most_height, title_row};
use crate::kit::corner_room;
use crate::kit::gap_notice::{GapCardModel, gap_card};
use crate::kit::notice::{Corner, MARGIN, Pop, SpotCard};
use crate::kit::old_setup_notice::{OldSetupNoticeModel, old_setup_notice};
use crate::kit::overdue_notice::{OverdueModel, overdue_notice};
use crate::kit::popup::OnAction;
use crate::kit::space_check::{SpaceCheckMode, SpaceCheckOfferView, SpaceCheckView, space_check_card, space_check_offer_card};
use crate::kit::update_banner::{UpdateBannerModel, update_banner};
use crate::look::ActiveLook as _;
use crate::motion::{self, Travel};
use crate::pages::{Place, SpacePage};

/// A card in the corner: what it is drawn from, its pop, the count it came in at, how it rests,
/// whether its grown face holds the `×` close key (only when opened from its title row, kept while
/// closing back down), and how it stood last frame.
struct Held {
	card: CardModel,
	pop: Pop,
	came: u64,
	form: Option<CardForm>,
	had_close: bool,
	stand: Stand,
}

/// Everything that can change a corner card's measured size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct MeasureKey {
	card_hash: u64,
	text_size_bits: u32,
	body_size_bits: u32,
	scale_bits: u32,
	rem_bits: u32,
	card_w_bits: u32,
	card_pad_bits: u32,
	most_h_bits: u32,
}

/// Cached layout sizes for the active corner card so scroll frames never re-measure unchanged trees.
#[derive(Default)]
struct SizeCache {
	key: Option<MeasureKey>,
	whole: Option<Size<Pixels>>,
	grown_whole: Option<Size<Pixels>>,
	title: Option<(u32, Size<Pixels>)>,
}

impl SizeCache {
	fn prepare(&mut self, key: MeasureKey) {
		if self.key != Some(key) {
			*self = Self { key: Some(key), ..Self::default() };
		}
	}

	fn whole(&mut self, card: &CardModel, window: &mut Window, cx: &mut App) -> Option<Size<Pixels>> {
		if let Some(sz) = self.whole {
			return Some(sz);
		}
		let sz = size_of(card.clone().draw(None, window, cx)?.card, window, cx);
		self.whole = Some(sz);
		Some(sz)
	}

	fn grown_whole(&mut self, card: &CardModel, noop: &OnAction, window: &mut Window, cx: &mut App) -> Option<Size<Pixels>> {
		if let Some(sz) = self.grown_whole {
			return Some(sz);
		}
		let sz = size_of(card.clone().draw(Some(noop.clone()), window, cx)?.card, window, cx);
		self.grown_whole = Some(sz);
		Some(sz)
	}

	fn title(&mut self, title: SharedString, max_w: Pixels, noop: &OnAction, window: &mut Window, cx: &mut App) -> Size<Pixels> {
		let max_w_bits = f32::from(max_w).to_bits();
		if let Some((cached_w, sz)) = self.title
			&& cached_w == max_w_bits
		{
			return sz;
		}
		let sz = size_of(title_row(title, max_w, noop.clone(), cx), window, cx);
		self.title = Some((max_w_bits, sz));
		sz
	}
}

/// The corner card that shows and the one leaving the corner, each with how it came and leaves.
#[derive(Default)]
pub(super) struct Spot {
	shown: Option<Held>,
	leaving: Option<Held>,
	/// The learner opened the card that shows from its title.
	opened: bool,
	/// How many cards have come in, so each one grows on its own motion.
	came: u64,
	/// The rooms kept under the corner last frame: the card's as it rests, kept while the next card
	/// waits for one leaving, and the whole card's.
	rooms: (Pixels, Pixels),
	/// Cached layout measurements for the current card so scroll frames stay zero-layout.
	sizes: SizeCache,
}

impl Spot {
	/// Closes the card the learner opened from its title, and tells whether one stood open.
	pub(super) fn close(&mut self) -> bool {
		let open = self.opened && self.shown.as_ref().is_some_and(|held| held.form == Some(CardForm::Title));
		if open {
			self.opened = false;
		}
		open
	}
}

/// Where the page's parts would lie under the whole card.
enum Under {
	/// The space page's parts in the window's points: `all` includes an open file pane (so opening
	/// a file keeps the card in its title row), while `obstacles` holds the words' and the
	/// panel's boxes as drawn, which the resting title yields to.
	Parts { all: Vec<Rect>, obstacles: Vec<Rect> },
	/// A page that does not tell: the card rests as its title.
	Untold,
	/// The space page, not yet told for this window's size: the card keeps how it rests.
	NotYet,
}

/// What a corner card is drawn from, kept to draw it while it leaves.
#[derive(Clone)]
pub(super) enum CardModel {
	CheckResult(SpaceCheckView),
	CheckOffer(SpaceCheckOfferView),
	Gap(GapCardModel),
	Overdue(OverdueModel),
	Update(UpdateBannerModel),
	OldSetup(OldSetupNoticeModel),
}

impl CardModel {
	fn kind(&self) -> CornerCard {
		match self {
			Self::CheckResult(_) => CornerCard::CheckResult,
			Self::CheckOffer(_) => CornerCard::CheckOffer,
			Self::Gap(_) => CornerCard::Gap,
			Self::Overdue(_) => CornerCard::Overdue,
			Self::Update(_) => CornerCard::Update,
			Self::OldSetup(_) => CornerCard::OldSetup,
		}
	}

	/// Whether `other` is this same card. A check's run, an offer's space and a gap's key tell two of
	/// a kind apart, so the next of a kind comes in as a new card; the overdue, update and old-setup
	/// cards change in place.
	fn same_card(&self, other: &Self) -> bool {
		match (self, other) {
			(Self::CheckResult(one), Self::CheckResult(two)) => one.check.run == two.check.run,
			(Self::CheckOffer(one), Self::CheckOffer(two)) => one.offer.space_id == two.offer.space_id,
			(Self::Gap(one), Self::Gap(two)) => one.gap.key == two.gap.key,
			(one, two) => one.kind() == two.kind(),
		}
	}

	fn fingerprint(&self) -> u64 {
		let mut h = DefaultHasher::new();
		std::mem::discriminant(self).hash(&mut h);
		match self {
			Self::CheckResult(v) => {
				(v.check.run.as_ref(), &v.check.lines, &v.check.said, v.teacher.as_ref(), v.space_name.as_ref()).hash(&mut h);
				match &v.mode {
					SpaceCheckMode::Ready => 0u8.hash(&mut h),
					SpaceCheckMode::Busy => 1u8.hash(&mut h),
					SpaceCheckMode::Undone { title, left } => (2u8, title.as_ref(), left.as_deref()).hash(&mut h),
					SpaceCheckMode::Error(msg) => (3u8, msg.as_ref()).hash(&mut h),
				}
			}
			Self::CheckOffer(v) => {
				(v.offer.space_id.as_ref(), v.offer.title.as_ref(), std::mem::discriminant(&v.offer.tier), v.offer.scope.as_ref(), &v.offer.reasons, v.busy, v.error.as_deref()).hash(&mut h);
			}
			Self::Gap(m) => {
				(m.gap.key.as_str(), m.gap.title.as_str(), m.gap.line.as_str(), m.gap.answer.as_str(), m.gap.close, m.teacher.as_ref(), m.busy, m.error.as_deref()).hash(&mut h);
			}
			Self::Overdue(m) => {
				(m.deadlines.len(), m.busy, m.error.as_deref(), m.here.as_deref()).hash(&mut h);
				for (d, _) in &m.deadlines {
					(d.id.as_ref(), d.name.as_ref(), d.space_name.as_ref()).hash(&mut h);
				}
			}
			Self::Update(m) => (std::mem::discriminant(&m.snapshot.status), &m.snapshot.version, m.snapshot.percent).hash(&mut h),
			Self::OldSetup(m) => (m.plugin, m.codex, m.removed, m.busy, m.error.as_deref()).hash(&mut h),
		}
		h.finish()
	}

	fn draw(self, on_close: Option<OnAction>, window: &mut Window, cx: &mut App) -> Option<Drawn> {
		match self {
			Self::CheckResult(view) => Some(space_check_card(view, cx)),
			Self::CheckOffer(view) => Some(space_check_offer_card(view, on_close, cx)),
			Self::Gap(model) => Some(gap_card(model, on_close, cx)),
			Self::Overdue(model) => overdue_notice(model, on_close, window, cx),
			Self::Update(model) => update_banner(model, on_close, cx),
			Self::OldSetup(model) => old_setup_notice(model, on_close, cx),
		}
	}
}

impl Frame {
	/// The corner at this frame. While another card is wanted, or none, the one shown leaves, and the
	/// next comes in once it has left, or at once under reduced motion, fading in over it. The page
	/// keeps its room under the corner while a card shows or waits to follow.
	pub(super) fn corner_drawn(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Corner {
		let mut wanted = self.card_wanted(cx);
		let follows = wanted.is_some();
		let spot = &mut self.corner.spot;
		if let Some(shown) = spot.shown.as_mut() {
			match wanted.take() {
				Some(card) if card.same_card(&shown.card) => shown.card = card,
				other => {
					wanted = other;
					spot.leaving = spot.shown.take().map(|mut held| {
						held.pop.leave(cx);
						held
					});
				}
			}
		}
		if spot.leaving.as_ref().is_some_and(|held| held.pop.gone(window, cx)) {
			spot.leaving = None;
		}
		// The whole card the page is told to lay out for: the one that shows, or the next, waiting.
		let coming = spot.shown.as_ref().map(|held| &held.card).or(wanted.as_ref()).cloned();
		let text_size = self.view_state.state().text_size;
		let whole = coming.as_ref().and_then(|card| {
			let key = measure_key(card, text_size, window, cx);
			let sizes = &mut self.corner.spot.sizes;
			sizes.prepare(key);
			sizes.whole(card, window, cx)
		});
		let whole_room = whole.map_or(px(0.), |whole| whole.height + px(MARGIN));
		let under = self.under_the_card(whole_room, window, cx);
		let (open_frame, close_frame) = (cx.entity(), cx.entity());
		let spot = &mut self.corner.spot;
		// A card comes in only once the page has told where its parts would lie under it, so it comes
		// in as it rests.
		if spot.shown.is_none()
			&& (spot.leaving.is_none() || cx.reduce_motion())
			&& !matches!(under, Under::NotYet)
			&& let Some(card) = wanted
		{
			spot.came += 1;
			spot.opened = false;
			spot.shown = Some(Held { card, pop: Pop::now(cx), came: spot.came, form: None, had_close: false, stand: Stand::default() });
		}
		let opened = spot.opened;
		let noop: OnAction = Rc::new(|_, _| {});
		let sizes = &mut spot.sizes;
		let shown = spot.shown.as_mut().zip(whole).and_then(|(held, whole)| {
			let (form, title_max_w) = resolve_form(held, whole, &under, window, cx);
			held.form = Some(form);
			let close: OnAction = Rc::new(move |_, cx| {
				close_frame.update(cx, |frame, cx| {
					if frame.corner.spot.close() {
						cx.notify();
					}
				});
			});
			let animating = held.stand.grown > 0. || held.stand.shown > 0.;
			let with_close = form == CardForm::Title && (opened || (held.had_close && animating));
			held.had_close = with_close;
			let grown_close = with_close.then(|| close.clone());
			let Drawn { title, card } = held.card.clone().draw(grown_close.clone(), window, cx)?;
			let title_size = sizes.title(title.clone(), title_max_w, &noop, window, cx);
			let whole_size = if with_close {
				sizes.grown_whole(&held.card, &noop, window, cx).unwrap_or(whole)
			} else {
				whole
			};
			held.stand = stand_at(held, form == CardForm::Whole || opened, (title_size, whole_size), title_max_w, window, cx);
			let open_title: OnAction = Rc::new(move |_, cx| {
				open_frame.update(cx, |frame, cx| {
					frame.corner.spot.opened = true;
					cx.notify();
				});
			});
			let floats = opened && form == CardForm::Title;
			Some(SpotCard { card: Drawn { title, card }, pop: held.pop, stand: held.stand, on_open: (form == CardForm::Title).then_some(open_title), on_close: floats.then_some(close) })
		});
		let leaving = spot.leaving.as_ref().and_then(|held| {
			let had_close = held.had_close.then(|| noop.clone());
			Some(SpotCard { card: held.card.clone().draw(had_close, window, cx)?, pop: held.pop, stand: held.stand, on_open: None, on_close: None })
		});
		let keeps_room = shown.is_some() || (leaving.is_some() && follows);
		// The page keeps the room the card rests in: the title's while it rests as its title or is
		// open over the page, the whole card's while it rests whole.
		let rests = spot.shown.as_ref().filter(|_| shown.is_some()).map(|held| if held.form == Some(CardForm::Whole) { held.stand.whole.height } else { held.stand.title.height } + px(MARGIN));
		let kept = rests.or(keeps_room.then_some(spot.rooms.0)).unwrap_or(px(0.));
		spot.rooms = (kept, whole_room);
		corner_room::keep(kept, whole_room, window, cx);
		let stands = shown.as_ref().or(leaving.as_ref().filter(|_| keeps_room)).map_or(0., |card| f32::from(card.stand.size().height) + MARGIN);
		Corner { shown, leaving, keeps_room, stands }
	}

	/// Where the page's parts would lie under the whole card: told by the space page, for this window's
	/// size and the whole card's room `whole`; every other page tells nothing.
	fn under_the_card(&self, whole: Pixels, window: &Window, cx: &App) -> Under {
		let Place::Space { id, page: SpacePage::Progress } = self.place.shown() else { return Under::Untold };
		match corner_room::told(cx) {
			Some(told) if told.space == *id && told.window == window.viewport_size() && told.whole == whole => match told.in_window() {
				Some(all) => Under::Parts { all, obstacles: told.title_obstacles_in_window() },
				None => Under::Untold,
			},
			_ => Under::NotYet,
		}
	}

	/// The card that wants the corner most, drawn from the state as it is now.
	fn card_wanted(&self, cx: &Context<Self>) -> Option<CardModel> {
		let mut wanting = self.upkeep_cards(cx);
		wanting.extend(self.app_cards(cx));
		let kind = card_to_show(wanting.iter().map(CardModel::kind), self.place.shown(), self.first_run.onboarding.is_some())?;
		wanting.into_iter().find(|card| card.kind() == kind)
	}

	/// The upkeep cards that want the corner: the first space check's result and offer, the gap of
	/// the space whose page shows, and the overdue deadlines.
	fn upkeep_cards(&self, cx: &Context<Self>) -> Vec<CardModel> {
		let data = self.feed.read(cx).data();
		let mut cards = Vec::new();
		// A result kept from a closed window waits for the names, and to know its space still exists.
		let mut results = self.corner.space_checks.iter().filter(|_| !self.names_waiting(cx));
		if let Some((check, mode, space_name)) = results.find_map(|(check, mode)| Some((check, mode, checked_space_name(data, &check.space_id)?))) {
			let (open_frame, open_space) = (cx.entity(), check.space_id.clone());
			let (undo_frame, undo_space, undo_run) = (cx.entity(), check.space_id.clone(), check.run.clone());
			let (close_frame, close_run) = (cx.entity(), check.run.clone());
			cards.push(CardModel::CheckResult(SpaceCheckView {
				check: check.clone(),
				teacher: data.teacher_name(),
				space_name,
				mode: mode.clone(),
				on_open: Rc::new(move |_, cx| {
					open_frame.update(cx, |frame, cx| frame.open_space(&open_space, cx));
				}),
				on_undo: Rc::new(move |_, cx| undo_frame.update(cx, |frame, cx| frame.undo_space_check(undo_space.clone(), undo_run.clone(), cx))),
				on_close: Rc::new(move |_, cx| close_frame.update(cx, |frame, cx| frame.dismiss_space_check(&close_run, cx))),
			}));
		}
		if let Some(offer) = self.corner.check_offers.first() {
			let (skip_frame, run_frame, space) = (cx.entity(), cx.entity(), offer.space_id.clone());
			let skip_space = space.clone();
			cards.push(CardModel::CheckOffer(SpaceCheckOfferView {
				offer: offer.clone(),
				busy: self.corner.offer_busy,
				error: self.corner.offer_error.as_ref().filter(|(of, _)| of == &offer.space_id).map(|(_, why)| why.clone()),
				on_skip: Rc::new(move |_, cx| skip_frame.update(cx, |frame, cx| frame.answer_check_offer(skip_space.clone(), OfferAnswer::Skip, cx))),
				on_run: Rc::new(move |_, cx| run_frame.update(cx, |frame, cx| frame.answer_check_offer(space.clone(), OfferAnswer::Run, cx))),
			}));
		}
		let (Some(spaces), Some(deadlines)) = (data.spaces.ready(), data.deadlines.ready()) else {
			return cards;
		};
		let open_ids: HashSet<&str> = spaces.iter().filter(|s| !s.closed).map(|s| s.id.as_ref()).collect();
		if let Some(gap) = gap_to_show(&deadlines.gaps, self.place.shown(), &open_ids, &self.corner.gap_updated) {
			let space = spaces.iter().find(|s| !s.closed && s.id.as_ref() == gap.space_id.as_str());
			cards.push(CardModel::Gap(GapCardModel {
				frame: cx.entity(),
				gap: gap.clone(),
				space_name: space.map(|s| s.name.clone()).unwrap_or_default(),
				space_color: space.map_or(0, |s| s.color_index),
				teacher: data.teacher_name(),
				busy: self.corner.gap_busy,
				error: self.corner.gap_error.as_ref().filter(|(k, _)| k.as_ref() == gap.key.as_str()).map(|(_, msg)| msg.clone()),
			}));
		}
		// Overdue deadlines wait in the corner on every page that lets the upkeep cards through.
		let color_of = |space_id: &str| spaces.iter().find(|s| !s.closed && s.id.as_ref() == space_id).map_or(0, |s| s.color_index);
		let overdue: Vec<_> = overdue_to_ask(&deadlines.open, &deadlines.overdue_asked, self.now).into_iter().map(|d| (d.clone(), color_of(&d.space_id))).collect();
		if !overdue.is_empty() {
			let error = self.corner.overdue_error.as_ref().filter(|(ids, _)| overdue.iter().any(|(d, _)| ids.contains(&d.id))).map(|(_, msg)| msg.clone());
			cards.push(CardModel::Overdue(OverdueModel {
				frame: cx.entity(),
				deadlines: overdue,
				ticked: self.corner.overdue_ticked.clone(),
				busy: self.corner.overdue_busy,
				error,
				here: self.place.shown().space().cloned(),
			}));
		}
		cards
	}
}

/// How `held` stands this frame, `open` or resting as its title, with its title row's and whole
/// card's sizes. Opening grows the glass on the look's glide, then brings the whole card's words and
/// keys in with the pop; closing takes them out first, then shrinks the glass. A card comes in
/// standing as it rests.
fn stand_at(held: &Held, open: bool, (title, whole): (Size<Pixels>, Size<Pixels>), title_max_w: Pixels, window: &mut Window, cx: &mut App) -> Stand {
	let (glide, pop) = (cx.look().moves.glide, cx.look().moves.pop);
	let grown = motion::to(format!("corner-grown-{}", held.came), if open || held.stand.shown > 0. { 1. } else { 0. }, glide, Travel::Place, window, cx);
	let shown_move = if open { pop.enter } else { pop.leave };
	let shown = motion::to(format!("corner-shown-{}", held.came), if open && grown >= 1. { 1. } else { 0. }, shown_move, Travel::Tone, window, cx);
	Stand { title, whole, title_max_w, grown, shown }
}

/// Resolves `held`'s resting form and maximum collapsed title width for this frame without snapping
/// while waiting for a newly resized space page to report its bounds (`Under::NotYet`).
fn resolve_form(held: &Held, whole: Size<Pixels>, under: &Under, window: &Window, cx: &App) -> (CardForm, Pixels) {
	let viewport = window.viewport_size();
	let card_w = cx.look().tokens.card.width;
	let card_at = Rect { x: f32::from(viewport.width - whole.width) - MARGIN, y: f32::from(viewport.height - whole.height) - MARGIN, w: f32::from(whole.width), h: f32::from(whole.height) };
	let was = held.form.unwrap_or(CardForm::Title);
	match under {
		Under::Parts { all, obstacles } => (
			form_at_rest(was, Some(room_beside(card_at, all))),
			px(title_max_width((f32::from(viewport.width), f32::from(viewport.height)), f32::from(cx.look().tokens.size.title_row), MARGIN, f32::from(card_w), cx.look().tokens.text_grow(), obstacles)),
		),
		Under::Untold => (form_at_rest(was, None), card_w),
		Under::NotYet => (was, if held.stand.title_max_w > px(0.) { held.stand.title_max_w.min(card_w) } else { card_w }),
	}
}

/// Builds the cache key for `card` at the window's current zoom, scale and height, and the card tokens.
fn measure_key(card: &CardModel, text_size: f32, window: &Window, cx: &App) -> MeasureKey {
	let tokens = &cx.look().tokens;
	MeasureKey {
		card_hash: card.fingerprint(),
		text_size_bits: text_size.to_bits(),
		body_size_bits: f32::from(tokens.type_.body.size).to_bits(),
		scale_bits: window.scale_factor().to_bits(),
		rem_bits: f32::from(window.rem_size()).to_bits(),
		card_w_bits: f32::from(tokens.card.width).to_bits(),
		card_pad_bits: f32::from(tokens.card.padding).to_bits(),
		most_h_bits: f32::from(most_height(window, cx)).to_bits(),
	}
}

/// How big `element` lays out with all the room it wants: a card's own width and height.
fn size_of(mut element: AnyElement, window: &mut Window, cx: &mut App) -> Size<Pixels> {
	element.layout_as_root(size(AvailableSpace::MaxContent, AvailableSpace::MaxContent), window, cx)
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
	use gpui_kit::prelude::*;
	use gs_json::json;

	use super::*;
	use crate::derive::space_dialog::SpaceCheckCard;
	use crate::headless;
	use crate::records::Read;
	use crate::records::feed::Snapshot;
	use crate::records::spaces::Space;

	/// A result kept from a closed window comes in only once the names are read, and one of a space
	/// deleted since never does, nor keeps the next result waiting.
	#[test]
	fn a_check_result_waits_for_the_names_and_a_deleted_spaces_never_shows() {
		let mut cx = headless::context();
		let since = cx.background_executor.now();
		let (_, frame) = headless::open(&mut cx, size(px(1440.), px(900.)), |window, cx| cx.new(|cx| Frame::fixed(Snapshot::waiting(since), window, cx)));
		cx.update(|cx| {
			frame.update(cx, |frame, cx| {
				for space in ["deleted", "calculus"] {
					let card = SpaceCheckCard { run: format!("run-{space}").into(), space_id: space.into(), lines: vec!["Added Quiz 5".into()], said: None };
					frame.push_space_check(card, cx);
				}
			});
		});
		let mut told = |change: fn(&mut Snapshot)| {
			cx.update(|cx| {
				let feed = frame.read(cx).feed.clone();
				feed.update(cx, |feed, cx| feed.change(change, cx));
				frame.update(cx, |frame, cx| {
					frame.upkeep_cards(cx).into_iter().find_map(|card| match card {
						CardModel::CheckResult(view) => Some(format!("{} updated {}", view.teacher, view.space_name)),
						_ => None,
					})
				})
			})
		};
		assert_eq!(told(|data| data.spaces = Read::Ready(vec![Space::from_summary(&json!({ "id": "calculus", "name": "Calculus" }))])), None);
		assert_eq!(told(|data| data.teacher = Read::Ready("Quigley".into())).as_deref(), Some("Quigley updated Calculus"));
		assert_eq!(told(|data| data.spaces = Read::Ready(Vec::new())), None, "the result of a deleted space shows");
	}
}
