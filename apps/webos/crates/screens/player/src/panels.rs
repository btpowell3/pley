//! The player's side panels (`TvPlayerPanels.kt`, `TvPlayerExtras.kt`; the TV app's
//! `ui/player/panels.tsx`): Subtitles (with Sync, Style and Find subtitles…), Style (a preview
//! of the subtitles' look over the title's backdrop, then a step row for each of its settings),
//! Find subtitles, Audio, Quality, Speed, and Info (Playback details). Each is a list of rows
//! built from the player's state, drawn in a kit `SidePanel` and scrolled by a kit `List`.

use pley_base::{Icon, ImageRequest, Key, Point, Rect, TextOpts, TextStyle};
use pley_core::Settings;
use pley_core::format::{Fact, FactBlock, media_facts, stream_block};
use pley_core::format::{channels_label, codec_label, format_bitrate};
use pley_core::media::EngineStats;
use pley_core::model::SubtitleResult;
use pley_core::store::{SubtitleBackground, SubtitleBrightness, SubtitleFont, SubtitlePosition, SubtitleSize};
use pley_i18n::t;
use pley_kit::{Heading, List, ListRow, ListState, SidePanel, Stepper, Trailing};
use pley_player::PlayerState;
use pley_player::controller::SubtitleSearch;
use pley_player::details::{SubtitleDelivery, burned_in};
use pley_player::live::LiveDetails;
use pley_subs::{SYNC_MAX_MS, SubtitleSettings, format_offset};
use pley_ui::theme;
use pley_ui::{Dirs, FocusOpts, Id, Motion, Response, Ui};

use crate::controls::{Btn, register};
use crate::{subtitles, text};

/// A panel of the player.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Panel {
    Subtitles,
    /// The subtitles' look, opened from Subtitles' Style row.
    Style,
    Find,
    Audio,
    Quality,
    Speed,
    Info,
}

impl Panel {
    /// The side panel it is drawn in: Info's facts and Style's sample line take the wide one.
    pub fn side(self) -> SidePanel {
        match self {
            Panel::Info | Panel::Style => SidePanel::wide(),
            _ => SidePanel::new(),
        }
        .back_closes(false)
    }

    /// The control row's button it opens from, where focus goes back when it closes.
    pub fn button(self) -> Btn {
        match self {
            Panel::Subtitles | Panel::Style | Panel::Find => Btn::Subtitles,
            Panel::Audio => Btn::Audio,
            Panel::Quality => Btn::Quality,
            Panel::Speed => Btn::Speed,
            Panel::Info => Btn::Info,
        }
    }

    /// The panel a button opens.
    pub fn of(b: Btn) -> Option<Panel> {
        Some(match b {
            Btn::Subtitles => Panel::Subtitles,
            Btn::Audio => Panel::Audio,
            Btn::Quality => Panel::Quality,
            Btn::Speed => Panel::Speed,
            Btn::Info => Panel::Info,
            _ => return None,
        })
    }
}

/// What a row does when chosen.
#[derive(Clone, Debug, PartialEq)]
pub enum Pick {
    Subtitle(Option<i64>),
    /// Opens the Style panel.
    Style,
    Find,
    Size(SubtitleSize),
    Background(SubtitleBackground),
    Font(SubtitleFont),
    Position(SubtitlePosition),
    Brightness(SubtitleBrightness),
    Result(usize),
    Audio(i64),
    PlayOriginal,
    Quality(&'static str),
    Speed(f32),
}

impl Pick {
    /// Choosing it leaves the panel open: Style and the look's choices in it, and the search's rows
    /// (the panel closes once the subtitles are added).
    pub fn keeps_open(&self) -> bool {
        matches!(
            self,
            Pick::Style
                | Pick::Size(_)
                | Pick::Background(_)
                | Pick::Font(_)
                | Pick::Position(_)
                | Pick::Brightness(_)
                | Pick::Find
                | Pick::Result(_)
        )
    }
}

/// A setting of the subtitles' look in the Style panel: its choices in order and the one in force,
/// stepped through with Left and Right (and OK, on round to the first).
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub title: &'static str,
    /// What each choice sets, and its name.
    pub choices: Vec<(Pick, String)>,
    /// The choice in force.
    pub at: usize,
}

impl Step {
    fn new<T: Copy + PartialEq>(
        title: &'static str,
        values: impl IntoIterator<Item = T>,
        current: T,
        pick: impl Fn(T) -> Pick,
        label: impl Fn(T) -> String,
    ) -> Step {
        let values: Vec<T> = values.into_iter().collect();
        let at = values.iter().position(|v| *v == current).unwrap_or(0);
        Step { title, choices: values.into_iter().map(|v| (pick(v), label(v))).collect(), at }
    }

    /// The choice `step` presses away (−1 Left, +1 Right), held at the ends; OK (`wrap`) goes on
    /// round to the first after the last. `None` when that is the one in force.
    pub fn stepped(&self, step: i32, wrap: bool) -> Option<&Pick> {
        let n = self.choices.len();
        if n == 0 {
            return None;
        }
        let to =
            if wrap { (self.at + 1) % n } else { (self.at as i64 + i64::from(step)).clamp(0, n as i64 - 1) as usize };
        (to != self.at).then(|| &self.choices[to].0)
    }
}

/// A row of a panel.
#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    Title(String),
    Note(String),
    /// The subtitle Sync row, with its value.
    Sync(i32),
    /// Subtitles' Style row, with the size in force.
    Style(String),
    /// The Style panel's preview of the look: under the panel's title, as wide as the rows, never
    /// scrolled.
    Preview(SubtitleSettings),
    /// A setting of the look, in the Style panel.
    Step(Step),
    Choice {
        pick: Pick,
        label: String,
        hint: String,
        checked: bool,
        icon: Option<Icon>,
        enabled: bool,
    },
}

impl Row {
    fn choice(pick: Pick, label: impl Into<String>, checked: bool) -> Row {
        Row::Choice { pick, label: label.into(), hint: String::new(), checked, icon: None, enabled: true }
    }

    fn hint(self, text: impl Into<String>) -> Row {
        match self {
            Row::Choice { pick, label, checked, icon, enabled, .. } => {
                Row::Choice { pick, label, hint: text.into(), checked, icon, enabled }
            }
            other => other,
        }
    }

    fn icon(self, i: Icon) -> Row {
        match self {
            Row::Choice { pick, label, hint, checked, enabled, .. } => {
                Row::Choice { pick, label, hint, checked, icon: Some(i), enabled }
            }
            other => other,
        }
    }

    /// Whether focus can land on it.
    fn focusable(&self) -> bool {
        matches!(self, Row::Sync(_) | Row::Style(_) | Row::Step(_) | Row::Choice { enabled: true, .. })
    }

    fn checked(&self) -> bool {
        matches!(self, Row::Choice { checked: true, .. })
    }
}

/// What the panels need besides the player's state.
pub struct PanelInput<'a> {
    pub state: &'a PlayerState,
    pub settings: &'a Settings,
    /// The fonts the TV can draw subtitles in.
    pub fonts: &'a [SubtitleFont],
    /// Find subtitles… is offered (the server can search).
    pub can_find: bool,
    /// The last results found, kept while one is being added.
    pub found: &'a [SubtitleResult],
    /// Why adding the last one failed.
    pub add_failed: Option<&'a str>,
}

/// The rows of `panel`.
pub fn rows(panel: Panel, i: &PanelInput) -> Vec<Row> {
    let s = i.state;
    let mut out = Vec::new();
    match panel {
        Panel::Subtitles => {
            out.push(Row::Title(t!("player.controls.subtitles").into()));
            if s.subtitle_sync {
                out.push(Row::Sync(s.subtitle_offset_ms));
            }
            // Pictures keep their own look, and subtitles off have none.
            if s.subtitle_styled {
                out.push(Row::Style(i.settings.subtitle_size.label().into()));
            }
            for t in &s.subtitles {
                let mut r = Row::choice(Pick::Subtitle(t.index), &t.label, t.selected);
                if t.burn_in {
                    r = r.hint(burned_in());
                } else if t.added {
                    r = r.hint(t!("player.subtitles.added"));
                }
                out.push(r);
            }
            if i.can_find {
                out.push(Row::choice(Pick::Find, t!("player.subtitles.find"), false).icon(Icon::Search));
            }
        }
        Panel::Style => {
            let set = i.settings;
            out.push(Row::Title(t!("player.subtitles.style").into()));
            out.push(Row::Preview(subtitles::look_of(set)));
            out.push(Row::Step(Step::new(
                t!("player.subtitles.size"),
                SubtitleSize::ALL,
                set.subtitle_size,
                Pick::Size,
                |v| v.label().into(),
            )));
            out.push(Row::Step(Step::new(
                t!("player.subtitles.background"),
                SubtitleBackground::ALL,
                set.subtitle_background,
                Pick::Background,
                |v| v.label().into(),
            )));
            // The faces this TV has, and the one in force even if it no longer has it; no row when
            // the TV has the default alone.
            let fonts = SubtitleFont::ALL.into_iter().filter(|v| i.fonts.contains(v) || *v == set.subtitle_font);
            let fonts: Vec<SubtitleFont> = fonts.collect();
            if fonts.len() > 1 {
                let title = t!("player.subtitles.font");
                out.push(Row::Step(Step::new(title, fonts, set.subtitle_font, Pick::Font, |v| v.label().into())));
            }
            out.push(Row::Step(Step::new(
                t!("player.subtitles.position"),
                SubtitlePosition::ALL,
                set.subtitle_position,
                Pick::Position,
                |v| v.label().into(),
            )));
            out.push(Row::Step(Step::new(
                t!("player.subtitles.brightness"),
                SubtitleBrightness::ALL,
                set.subtitle_brightness,
                Pick::Brightness,
                SubtitleBrightness::label,
            )));
        }
        Panel::Find => {
            out.push(Row::Title(t!("player.subtitles.find").into()));
            if let Some(why) = i.add_failed {
                out.push(Row::Note(why.into()));
            }
            match &s.search {
                SubtitleSearch::Idle | SubtitleSearch::Searching => {
                    out.push(Row::Note(t!("player.find.searching").into()));
                }
                SubtitleSearch::Failed(e) if i.add_failed.is_none() => out.push(Row::Note(text::search_problem(e))),
                SubtitleSearch::Found(r) if r.is_empty() => {
                    out.push(Row::Note(t!("player.find.nothing").into()));
                }
                _ => {
                    let adding = match &s.search {
                        SubtitleSearch::Adding(id) => Some(id.as_str()),
                        _ => None,
                    };
                    for (n, r) in i.found.iter().enumerate() {
                        let mine = adding == Some(r.id.as_str());
                        let hint = if mine { t!("player.find.adding").to_string() } else { text::result_hint(r) };
                        let row = Row::Choice {
                            pick: Pick::Result(n),
                            label: text::result_label(r),
                            hint,
                            checked: false,
                            icon: None,
                            enabled: adding.is_none() || mine,
                        };
                        out.push(row);
                    }
                }
            }
        }
        Panel::Audio => {
            out.push(Row::Title(t!("player.controls.audio").into()));
            for t in &s.audio {
                if let Some(index) = t.index {
                    out.push(Row::choice(Pick::Audio(index), &t.label, t.selected));
                }
            }
        }
        Panel::Quality => {
            out.push(Row::Title(t!("player.controls.quality").into()));
            if let Some(note) = &s.note {
                out.push(Row::Note(note.clone()));
            }
            if s.can_play_original {
                out.push(
                    Row::choice(Pick::PlayOriginal, t!("player.quality.playOriginal"), false)
                        .hint(t!("player.quality.tryOriginal"))
                        .icon(Icon::RotateCcw),
                );
            }
            for q in &s.qualities {
                out.push(
                    Row::choice(Pick::Quality(q.id), &q.label, q.selected).hint(q.hint.clone().unwrap_or_default()),
                );
            }
        }
        Panel::Speed => {
            out.push(Row::Title(t!("player.controls.speed").into()));
            if s.speeds.is_empty() {
                out.push(Row::Note(t!("player.speed.notOffered").into()));
            }
            for rate in &s.speeds {
                out.push(Row::choice(Pick::Speed(*rate), text::speed(*rate), *rate == s.speed));
            }
        }
        Panel::Info => {}
    }
    out
}

/// The row focus starts on: the choice in force, else Find subtitles… when there are no tracks,
/// else the first that takes focus.
pub fn initial(rows: &[Row]) -> usize {
    let first_track = rows.iter().position(|r| matches!(r, Row::Choice { pick: Pick::Subtitle(_), .. }));
    let find = rows.iter().position(|r| matches!(r, Row::Choice { pick: Pick::Find, .. }));
    if let (None, Some(f)) = (first_track, find) {
        return f;
    }
    let checked = rows.iter().position(Row::checked);
    checked.or_else(|| rows.iter().position(Row::focusable)).unwrap_or(0)
}

/// What the rows answered this frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PanelAnswer {
    pub pick: Option<Pick>,
    /// Sync's steps, or `Some(0)` to put it back.
    pub sync: Option<i32>,
    pub sync_reset: bool,
}

fn row_height(ui: &Ui, row: &Row, width: f32) -> f32 {
    match row {
        Row::Title(t) => Heading::PanelTitle.height(ui, t, width),
        Row::Note(t) => Heading::Note.height(ui, t, width),
        Row::Sync(_) => (theme::LABEL.line_height + theme::CAPTION.line_height + 16.0).max(theme::LIST_ROW_HEIGHT),
        Row::Style(size) => style_row(size).height(ui, width),
        // Drawn above the list ([`draw`]), so it takes no room in it.
        Row::Preview(_) => 0.0,
        Row::Step(_) => (theme::LABEL.line_height + 16.0).max(theme::LIST_ROW_HEIGHT),
        Row::Choice { label, hint, icon, checked, .. } => list_row(label, hint, *icon, *checked).height(ui, width),
    }
}

fn list_row<'a>(label: &'a str, hint: &'a str, icon: Option<Icon>, checked: bool) -> ListRow<'a> {
    let mut r = ListRow::new(label).supporting(hint).trailing(Trailing::Check(checked));
    if let Some(i) = icon {
        r = r.icon(i);
    }
    r
}

fn style_row(size: &str) -> ListRow<'_> {
    ListRow::new(t!("player.subtitles.style")).trailing(Trailing::Value(size))
}

/// Between the Style panel's preview and the list under it.
const PREVIEW_GAP: f32 = 8.0;
/// Between a list's rows ([`List::new`]'s).
const LIST_GAP: f32 = 2.0;

/// Draws `rows` in the panel's content `area`, scrolled by `state`; `list` names the list. A
/// preview, over the title's backdrop (`art`), and the heading above it stay at the top, and the
/// list scrolls under them.
pub fn draw(
    ui: &mut Ui,
    list: Id,
    area: Rect,
    rows: &[Row],
    state: &mut ListState,
    art: &[ImageRequest],
) -> PanelAnswer {
    let mut answer = PanelAnswer::default();
    if let Some(i) = rows.iter().position(Row::focusable).map(|_| state.index.min(rows.len() - 1)) {
        ui.initial_focus(list.with(i as u64));
    }
    let head = rows.iter().position(|r| matches!(r, Row::Preview(_))).map_or(0, |p| p + 1);
    let mut y = area.y;
    for row in &rows[..head] {
        match row {
            Row::Title(t) => y += Heading::PanelTitle.show(ui, t, Point::new(area.x, y), area.w),
            Row::Preview(look) => {
                // As tall as the sample needs, leaving the rows under it room to show whole (the
                // rows up here are empty ones in the list); a change of font eases it to its new
                // height.
                let rows_h: f32 = rows[head..].iter().map(|r| row_height(ui, r, area.w)).sum();
                let most = area.bottom() - y - PREVIEW_GAP - rows_h - LIST_GAP * (rows.len() - 1) as f32;
                let h = subtitles::preview_height(ui, look, area.w, most);
                let h = ui.animate(list.with("preview"), h, Motion::FOCUS);
                subtitles::preview(ui, Rect::new(area.x, y, area.w, h), look, art);
                y += h + PREVIEW_GAP;
            }
            _ => {}
        }
    }
    let view = Rect::new(area.x, y, area.w, (area.bottom() - y).max(0.0));
    List::new(view).show(
        ui,
        list,
        state,
        rows.len(),
        |ui, i| if i < head { 0.0 } else { row_height(ui, &rows[i], area.w) },
        |ui, slot| {
            if slot.index < head {
                return;
            }
            let at = Point::new(slot.rect.x, slot.rect.y);
            let w = slot.rect.w;
            match &rows[slot.index] {
                Row::Title(t) => {
                    Heading::PanelTitle.show(ui, t, at, w);
                }
                Row::Note(t) => {
                    Heading::Note.show(ui, t, at, w);
                }
                Row::Sync(ms) => {
                    let value = format_offset(i64::from(*ms));
                    let r = Stepper::new(t!("player.subtitles.sync"), &value)
                        .hint(t!("player.subtitles.syncHint"))
                        .limits(*ms > -SYNC_MAX_MS, *ms < SYNC_MAX_MS)
                        .show(ui, slot.id, at, w);
                    if r.step != 0 {
                        answer.sync = Some(r.step);
                    }
                    answer.sync_reset |= r.reset;
                }
                Row::Style(size) => {
                    if style_row(size).show(ui, slot.id, at, w).activated {
                        answer.pick = Some(Pick::Style);
                    }
                }
                Row::Preview(_) => {}
                Row::Step(step) => {
                    let value = step.choices.get(step.at).map_or("", |(_, l)| l.as_str());
                    // A font's name in its own face.
                    let face = match step.choices.get(step.at) {
                        Some((Pick::Font(f), _)) => {
                            Some(TextStyle { family: subtitles::font_of(*f).family(), ..theme::LABEL })
                        }
                        _ => None,
                    };
                    let mut stepper =
                        Stepper::new(step.title, value).hint("").limits(step.at > 0, step.at + 1 < step.choices.len());
                    if let Some(face) = &face {
                        stepper = stepper.value_style(face);
                    }
                    let r = stepper.show(ui, slot.id, at, w);
                    if let Some(pick) = step.stepped(r.step, r.reset) {
                        answer.pick = Some(pick.clone());
                    }
                }
                Row::Choice { pick, label, hint, checked, icon, enabled } => {
                    let r = list_row(label, hint, *icon, *checked).enabled(*enabled).show(ui, slot.id, at, w);
                    if r.activated {
                        answer.pick = Some(pick.clone());
                    }
                }
            }
        },
    );
    answer
}

/// Info's sections (`readoutSections`): how it plays, the file, its video and audio, the
/// subtitles, and what this TV says.
pub fn info_sections(s: &PlayerState, stats: &EngineStats) -> Vec<FactBlock> {
    let Some(d) = &s.details else { return Vec::new() };
    let fact = |label: &str, value: String| Fact { label: label.into(), value };
    let mut out = Vec::new();
    let playback = match &d.pipeline {
        Some(p) => format!("{} · {p}", d.method),
        None => d.method.clone(),
    };
    let mut how = vec![fact(t!("player.info.playback"), playback)];
    if let Some(why) = &d.why {
        how.push(fact(t!("player.info.why"), why.clone()));
    }
    how.extend(d.rows.iter().map(|r| fact(&r.label, r.value.clone())));
    // How fast the TV's network receives, beside the server's Speed: a server keeping up whose
    // video stalls is a network that can't carry it (the Samsung app's row; Android's Network is
    // ExoPlayer's own estimate).
    if let Some(bps) = stats.network_bps.filter(|b| *b > 0) {
        how.push(fact(t!("player.info.network"), format_bitrate(Some(i64::try_from(bps).unwrap_or(i64::MAX)))));
    }
    how.push(fact(t!("player.info.quality"), s.quality.clone()));
    out.push(FactBlock { title: t!("player.info.howItPlays").into(), facts: how });
    if let Some(file) = &d.file
        && let Some(block) = media_facts(file).into_iter().next()
    {
        out.push(block);
    }
    if let Some(v) = &d.video {
        out.push(stream_block(v, t!("player.details.video")));
    }
    if let Some(a) = &d.audio {
        out.push(stream_block(a, t!("player.details.audio")));
    }
    // The stream's facts as Video and Audio give theirs (Format, Language by name, Title,
    // Flags), then how it is shown (`TvReadout.subtitles`).
    match &d.subtitle {
        None => out.push(FactBlock {
            title: t!("player.details.subtitles").into(),
            facts: vec![fact(t!("player.info.track"), t!("player.info.off").into())],
        }),
        Some(track) => {
            let mut block = stream_block(track, t!("player.details.subtitles"));
            let shown = d.subtitle_delivery.unwrap_or(SubtitleDelivery::ServerText).label();
            block.facts.push(fact(t!("player.info.shown"), shown.into()));
            out.push(block);
        }
    }
    out.push(FactBlock { title: t!("player.info.thisTv").into(), facts: tv_facts(stats, s.stalls, s.first_frame_ms) });
    out
}

/// A live channel's Info (`info_sections` for a video): how it plays, with what the channel is
/// and what the server makes of it, the provider's video and audio, and what this TV says, with
/// the channel's `stalls` and the time to its `first_frame`: a video's sections but the file,
/// the subtitles and the quality, which a channel hasn't. Empty until `details` are known.
pub fn live_info_sections(
    details: Option<&LiveDetails>,
    stats: &EngineStats,
    stalls: u32,
    first_frame_ms: Option<i64>,
) -> Vec<FactBlock> {
    let Some(d) = details else { return Vec::new() };
    let fact = |label: &str, value: String| Fact { label: label.into(), value };
    let mut how = vec![fact(t!("player.info.playback"), d.method.clone())];
    if let Some(why) = &d.why {
        how.push(fact(t!("player.info.why"), why.clone()));
    }
    how.extend(d.rows.iter().map(|r| fact(&r.label, r.value.clone())));
    if let Some(bps) = stats.network_bps.filter(|b| *b > 0) {
        how.push(fact(t!("player.info.network"), format_bitrate(Some(i64::try_from(bps).unwrap_or(i64::MAX)))));
    }
    let mut out = vec![FactBlock { title: t!("player.info.howItPlays").into(), facts: how }];
    out.extend(d.streams.iter().cloned());
    out.push(FactBlock { title: t!("player.info.thisTv").into(), facts: tv_facts(stats, stalls, first_frame_ms) });
    out
}

/// This TV's facts: its player, what it decodes, its sound, what arrives now, dropped frames and
/// the buffer, with the player's `stalls` and time to the `first_frame`.
fn tv_facts(stats: &EngineStats, stalls: u32, first_frame_ms: Option<i64>) -> Vec<Fact> {
    let fact = |label: &str, value: String| Fact { label: label.into(), value };
    let mut tv = vec![fact(t!("player.info.player"), stats.player.clone())];
    let mut decoded = Vec::new();
    if let (Some(w), Some(h)) = (stats.width, stats.height) {
        decoded.push(format!("{w}×{h}"));
    }
    if let Some(fps) = stats.fps.filter(|f| *f > 0.0) {
        decoded.push(t!("player.info.fps", fps = text::short_decimal(f64::from(fps), 3)));
    }
    if let Some(r) = &stats.dynamic_range {
        decoded.push(r.clone());
    }
    if let Some(c) = &stats.video_codec {
        decoded.push(codec_label(c));
    }
    if !decoded.is_empty() {
        tv.push(fact(t!("player.info.decoded"), decoded.join(" · ")));
    }
    if let Some(c) = &stats.audio_codec {
        let ch = channels_label(stats.audio_channels.map(i64::from), None);
        tv.push(fact(
            t!("player.details.audio"),
            [codec_label(c), ch].iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join(" "),
        ));
    }
    if let Some(kbps) = stats.bitrate_kbps.filter(|k| *k > 0) {
        tv.push(fact(t!("player.info.currentBitrate"), format_bitrate(Some(i64::from(kbps) * 1000))));
    }
    if let (Some(dropped), Some(total)) = (stats.dropped_frames, stats.total_frames.filter(|t| *t > 0)) {
        tv.push(fact(t!("player.info.droppedFrames"), t!("player.info.framesOf", dropped = dropped, frames = total)));
    }
    if let Some(ms) = stats.buffered_ahead_ms {
        tv.push(fact(t!("player.info.bufferedAhead"), t!("player.info.seconds", seconds = (ms + 500) / 1000)));
    }
    tv.push(fact(t!("player.info.stalls"), stalls.to_string()));
    tv.extend(stats.extra.iter().map(|(l, v)| fact(l, v.clone())));
    if let Some(ms) = first_frame_ms {
        tv.push(fact(t!("player.info.firstFrame"), t!("player.info.milliseconds", ms = ms)));
    }
    tv
}

/// The compact readout's lines (`CompactReadout`): how it plays, the details' rows, the
/// subtitles, the bitrate the file has and what arrives now, the decode, dropped frames and
/// the buffer.
pub fn readout_lines(s: &PlayerState, stats: &EngineStats) -> Vec<(String, String)> {
    let Some(d) = &s.details else { return Vec::new() };
    let mut out = vec![(
        t!("player.info.playback").to_string(),
        match &d.pipeline {
            Some(p) => format!("{} · {p}", d.method),
            None => d.method.clone(),
        },
    )];
    // The rows' own Bitrate gives way to the one line below, the file's and what arrives now
    // (`TvReadout.compact` has a single Bitrate line).
    let bitrate = t!("player.details.bitrate");
    out.extend(d.rows.iter().filter(|r| r.label != bitrate).map(|r| (r.label.clone(), r.value.clone())));
    let sub = match &d.subtitle {
        Some(t) => {
            let lang = t.language.clone().unwrap_or_default();
            [lang, codec_label(&t.codec)].iter().filter(|x| !x.is_empty()).cloned().collect::<Vec<_>>().join(" · ")
        }
        None => t!("player.info.off").into(),
    };
    out.push((t!("player.details.subtitles").into(), sub));
    let file = d.file.as_ref().and_then(|f| f.bitrate).filter(|b| *b > 0).map(|b| format_bitrate(Some(b)));
    let now = stats.bitrate_kbps.filter(|k| *k > 0).map(|k| format_bitrate(Some(i64::from(k) * 1000)));
    let mut rates: Vec<String> = file.into_iter().chain(now).collect();
    rates.dedup();
    if !rates.is_empty() {
        out.push((bitrate.into(), rates.join(" → ")));
    }
    tv_lines(&mut out, stats);
    out
}

/// A live channel's compact readout (`readout_lines` for a video): how it plays and the details'
/// rows, then what this TV says, in a video's lines and their order. Its one Bitrate line is the
/// details' own, the provider's now and a transcode's, after the other rows where a video's is;
/// a channel has no subtitles to say.
pub fn live_readout_lines(d: &LiveDetails, stats: &EngineStats) -> Vec<(String, String)> {
    let mut out = vec![(t!("player.info.playback").to_string(), d.method.clone())];
    let bitrate = t!("player.details.bitrate");
    let (rates, rows): (Vec<_>, Vec<_>) = d.rows.iter().partition(|r| r.label == bitrate);
    out.extend(rows.into_iter().chain(rates).map(|r| (r.label.clone(), r.value.clone())));
    tv_lines(&mut out, stats);
    out
}

/// The readout's last lines, from the TV's player: what it decodes, dropped frames and the
/// buffer.
fn tv_lines(out: &mut Vec<(String, String)>, stats: &EngineStats) {
    if let (Some(w), Some(h)) = (stats.width, stats.height) {
        let range = stats.dynamic_range.as_ref().map(|r| format!(" · {r}")).unwrap_or_default();
        out.push((t!("player.info.decoded").into(), format!("{w}×{h}{range}")));
    }
    if let (Some(dropped), Some(total)) = (stats.dropped_frames, stats.total_frames.filter(|t| *t > 0)) {
        out.push((t!("player.info.dropped").into(), t!("player.info.framesOf", dropped = dropped, frames = total)));
    }
    if let Some(ms) = stats.buffered_ahead_ms {
        out.push((t!("player.info.buffer").into(), t!("player.info.secondsAhead", seconds = (ms + 500) / 1000)));
    }
}

/// How far a press of Up or Down moves Info (`TvReadout.kt`).
pub const INFO_STEP: f32 = 96.0;
const FACT_LABEL_W: f32 = 112.0;

/// Info: "Playback details" and the sections, in one element that takes the keys, Up and Down
/// moving it 96 dp a press; "Asking the server…" until the details come. What the element
/// answered comes back, for a screen that acts on its menu key.
pub fn info(ui: &mut Ui, id: Id, area: Rect, sections: &[FactBlock], scroll: &mut f32) -> Response {
    let r = register(ui, id, area, FocusOpts::default().takes(Dirs::ALL));
    ui.initial_focus(id);
    let content = info_height(ui, sections, area.w);
    let max = (content - area.h).max(0.0);
    if r.focused {
        for k in ui.keys() {
            if !k.pressed {
                continue;
            }
            match k.key {
                Key::Down => *scroll = (*scroll + INFO_STEP).min(max),
                Key::Up => *scroll = (*scroll - INFO_STEP).max(0.0),
                _ => {}
            }
        }
    }
    *scroll = scroll.clamp(0.0, max);
    let shown = ui.animate(id.with("scroll"), *scroll, pley_kit::SCROLL);
    ui.clip(area, |ui| {
        let mut y = area.y - shown;
        y += Heading::PanelTitle.show(ui, t!("player.details.title"), Point::new(area.x, y), area.w);
        if sections.is_empty() {
            Heading::Note.show(ui, t!("player.details.asking"), Point::new(area.x, y), area.w);
            return;
        }
        for s in sections {
            y += Heading::Section.show(ui, &s.title, Point::new(area.x, y), area.w);
            for f in &s.facts {
                y += fact_line(ui, f, Point::new(area.x + 16.0, y), area.w - 32.0) + 4.0;
            }
        }
    });
    r
}

fn info_height(ui: &Ui, sections: &[FactBlock], width: f32) -> f32 {
    let mut h = Heading::PanelTitle.height(ui, t!("player.details.title"), width);
    for s in sections {
        h += Heading::Section.height(ui, &s.title, width);
        for f in &s.facts {
            h += fact_height(ui, f, width - 32.0) + 4.0;
        }
    }
    h + 24.0
}

/// A fact's label, wrapped in its column: French and Spanish labels can outgrow it.
fn label_opts() -> TextOpts {
    TextOpts::wrap(FACT_LABEL_W - 8.0, 0)
}

/// A fact's value, wrapped whole: the server's reasons run long, and the panel scrolls.
fn value_opts(width: f32) -> TextOpts {
    TextOpts::wrap((width - FACT_LABEL_W).max(1.0), 0)
}

fn fact_height(ui: &Ui, f: &Fact, width: f32) -> f32 {
    let label = ui.measure(&f.label, &theme::CAPTION, &label_opts()).h;
    let value = ui.measure(&f.value, &theme::CAPTION, &value_opts(width)).h;
    label.max(value).max(theme::CAPTION.line_height)
}

/// A fact: its label in Muted in a 112 dp column, its value in Fg, each on as many lines as it takes.
fn fact_line(ui: &mut Ui, f: &Fact, at: Point, width: f32) -> f32 {
    let label = ui.text(at, &f.label, &theme::CAPTION, &label_opts(), theme::muted());
    let value =
        ui.text(Point::new(at.x + FACT_LABEL_W, at.y), &f.value, &theme::CAPTION, &value_opts(width), theme::fg());
    label.h.max(value.h).max(theme::CAPTION.line_height)
}

#[cfg(test)]
mod tests {
    use pley_player::controller::{QualityChoice, TrackChoice};

    use super::*;

    fn input<'a>(state: &'a PlayerState, settings: &'a Settings, fonts: &'a [SubtitleFont]) -> PanelInput<'a> {
        PanelInput { state, settings, fonts, can_find: true, found: &[], add_failed: None }
    }

    fn track(index: Option<i64>, label: &str, selected: bool) -> TrackChoice {
        TrackChoice { index, label: label.into(), selected, burn_in: false, added: false }
    }

    #[test]
    fn subtitles_offer_sync_then_style_then_the_tracks_and_search() {
        let mut s = PlayerState {
            subtitle_sync: true,
            subtitle_styled: true,
            subtitle_offset_ms: 500,
            subtitles: vec![track(None, "Off", false), track(Some(2), "English (SRT)", true)],
            ..PlayerState::default()
        };
        let settings = Settings { subtitle_size: SubtitleSize::Large, ..Settings::default() };
        let fonts = [SubtitleFont::Sans, SubtitleFont::Serif, SubtitleFont::Monospace];
        let r = rows(Panel::Subtitles, &input(&s, &settings, &fonts));
        assert_eq!(r[0], Row::Title("Subtitles".into()));
        assert_eq!(r[1], Row::Sync(500));
        // Style comes under Sync, saying the size in force; the look's choices are in its panel.
        assert_eq!(r[2], Row::Style("Large".into()));
        assert!(matches!(&r[4], Row::Choice { pick: Pick::Subtitle(Some(2)), checked: true, .. }));
        assert!(matches!(&r[5], Row::Choice { pick: Pick::Find, icon: Some(Icon::Search), .. }));
        assert_eq!(r.len(), 6);
        // Focus starts on the track playing.
        assert_eq!(initial(&r), 4);
        // Pictures keep their own look, and subtitles off have none: no Style.
        s.subtitle_styled = false;
        let r = rows(Panel::Subtitles, &input(&s, &settings, &fonts));
        assert!(!r.iter().any(|r| matches!(r, Row::Style(_))), "{r:?}");
        // Without tracks, on Find subtitles….
        s.subtitles.clear();
        s.subtitle_sync = false;
        let r = rows(Panel::Subtitles, &input(&s, &settings, &fonts));
        assert!(matches!(&r[initial(&r)], Row::Choice { pick: Pick::Find, .. }));
    }

    fn steps(r: &[Row]) -> Vec<(&'static str, Vec<String>, usize)> {
        r.iter()
            .filter_map(|r| match r {
                Row::Step(s) => Some((s.title, s.choices.iter().map(|(_, l)| l.clone()).collect(), s.at)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn style_previews_the_look_then_steps_through_each_setting() {
        let s = PlayerState { subtitle_styled: true, ..PlayerState::default() };
        let settings = Settings {
            subtitle_background: SubtitleBackground::DarkBox,
            subtitle_brightness: SubtitleBrightness::ALL[3],
            ..Settings::default()
        };
        let fonts = [SubtitleFont::Sans, SubtitleFont::Serif, SubtitleFont::Monospace];
        let r = rows(Panel::Style, &input(&s, &settings, &fonts));
        assert_eq!(r[0], Row::Title("Style".into()));
        assert_eq!(r[1], Row::Preview(subtitles::look_of(&settings)));
        let all = steps(&r);
        let titles: Vec<&str> = all.iter().map(|s| s.0).collect();
        assert_eq!(titles, ["Size", "Background", "Font", "Position", "Brightness"]);
        assert_eq!(all[0].1, ["Small", "Normal", "Large", "Huge"]);
        assert_eq!((all[1].1.clone(), all[1].2), (vec!["None".to_string(), "Dark box".to_string()], 1));
        assert_eq!(all[2].1, ["Sans serif", "Serif", "Monospace"]);
        assert_eq!(all[3].1, ["Bottom", "Raised", "Higher", "Highest"]);
        assert_eq!((all[4].1.clone(), all[4].2), (["100%", "85%", "70%", "55%"].map(String::from).to_vec(), 3));
        // Focus starts on Size.
        assert_eq!(initial(&r), 2);
        // A TV with the default face alone has no Font row, unless another is in force.
        let r = rows(Panel::Style, &input(&s, &settings, &[SubtitleFont::Sans]));
        assert!(!steps(&r).iter().any(|s| s.0 == "Font"));
        let casual = Settings { subtitle_font: SubtitleFont::Casual, ..Settings::default() };
        let r = rows(Panel::Style, &input(&s, &casual, &[SubtitleFont::Sans]));
        let font = steps(&r).into_iter().find(|s| s.0 == "Font").unwrap();
        assert_eq!((font.1, font.2), (vec!["Sans serif".to_string(), "Casual".to_string()], 1));
        // Brightness in the language's own way.
        pley_i18n::with_language(pley_i18n::Language::Fr, || {
            let r = rows(Panel::Style, &input(&s, &settings, &fonts));
            let last = steps(&r).pop().unwrap();
            assert_eq!((last.0, last.1[1].as_str()), ("Luminosité", "85\u{A0}%"));
        });
    }

    #[test]
    fn a_step_holds_at_the_ends_and_ok_goes_round() {
        let step = Step::new("Size", SubtitleSize::ALL, SubtitleSize::Huge, Pick::Size, |v| v.label().into());
        assert_eq!(step.stepped(-1, false), Some(&Pick::Size(SubtitleSize::Large)));
        assert_eq!(step.stepped(1, false), None);
        assert_eq!(step.stepped(0, true), Some(&Pick::Size(SubtitleSize::Small)));
        assert_eq!(step.stepped(-5, false), Some(&Pick::Size(SubtitleSize::Small)));
        assert_eq!(step.stepped(0, false), None);
    }

    #[test]
    fn quality_says_its_note_and_offers_the_original_again() {
        let mut s = PlayerState {
            note: Some("Lowered for your connection".into()),
            can_play_original: true,
            ..PlayerState::default()
        };
        s.qualities = vec![
            QualityChoice {
                id: "auto",
                label: "Automatic".into(),
                hint: Some("Dynamically adjust".into()),
                selected: true,
            },
            QualityChoice { id: "original", label: "Original".into(), hint: None, selected: false },
        ];
        let settings = Settings::default();
        let r = rows(Panel::Quality, &input(&s, &settings, &[]));
        assert_eq!(r[1], Row::Note("Lowered for your connection".into()));
        assert!(
            matches!(&r[2], Row::Choice { pick: Pick::PlayOriginal, hint, .. } if hint == "Try the original again")
        );
        assert_eq!(initial(&r), 3);
    }

    #[test]
    fn speed_rows() {
        let s = PlayerState { speeds: vec![0.5, 0.75, 1.0, 1.25, 1.5, 2.0], ..PlayerState::default() };
        let settings = Settings::default();
        let r = rows(Panel::Speed, &input(&s, &settings, &[]));
        assert!(matches!(&r[3], Row::Choice { label, checked: true, .. } if label == "1×"));

        // In Spanish: speeds with a comma.
        pley_i18n::with_language(pley_i18n::Language::Es, || {
            let r = rows(Panel::Speed, &input(&s, &settings, &[]));
            assert!(matches!(&r[5], Row::Choice { label, .. } if label == "1,5×"));
        });
    }

    #[test]
    fn find_says_where_the_search_stands() {
        let mut s = PlayerState::default();
        let settings = Settings::default();
        s.search = SubtitleSearch::Searching;
        assert_eq!(rows(Panel::Find, &input(&s, &settings, &[]))[1], Row::Note("Searching…".into()));
        s.search = SubtitleSearch::Found(Vec::new());
        assert_eq!(
            rows(Panel::Find, &input(&s, &settings, &[]))[1],
            Row::Note("No subtitles found for this file".into())
        );
        let found = vec![
            SubtitleResult { id: "a".into(), name: "One".into(), downloads: 3, ..SubtitleResult::default() },
            SubtitleResult { id: "b".into(), name: "Two".into(), ..SubtitleResult::default() },
        ];
        s.search = SubtitleSearch::Adding("a".into());
        let i = PanelInput { found: &found, ..input(&s, &settings, &[]) };
        let r = rows(Panel::Find, &i);
        assert!(matches!(&r[1], Row::Choice { hint, enabled: true, .. } if hint == "Adding…"));
        assert!(matches!(&r[2], Row::Choice { enabled: false, .. }));
    }

    fn facts(block: &FactBlock) -> Vec<(&str, &str)> {
        block.facts.iter().map(|f| (f.label.as_str(), f.value.as_str())).collect()
    }

    #[test]
    fn a_live_channel_s_info_says_how_it_plays_and_what_this_tv_says() {
        use pley_player::details::{DetailRow, PlaybackDetails};

        let video = "MPEG-2 1080p → H.264 1080p";
        let sent = FactBlock {
            title: "Video".into(),
            facts: vec![Fact { label: "Frame rate".into(), value: "25 fps, interlaced".into() }],
        };
        let details = LiveDetails {
            method: "Transcoding".into(),
            why: Some("Interlaced video is made progressive.".into()),
            rows: vec![
                DetailRow { label: "Video".into(), value: video.into() },
                DetailRow { label: "Bitrate".into(), value: "12 Mbps → 8.0 Mbps".into() },
                DetailRow { label: "Encoder".into(), value: "x264".into() },
            ],
            streams: vec![sent.clone()],
        };
        let stats = EngineStats {
            player: "webOS media pipeline".into(),
            network_bps: Some(48_000_000),
            buffered_ahead_ms: Some(2_400),
            ..EngineStats::default()
        };
        let sections = live_info_sections(Some(&details), &stats, 2, Some(1_240));
        // A video's sections, in its order: what the provider sends between how it plays and the TV.
        assert_eq!(sections.iter().map(|s| s.title.as_str()).collect::<Vec<_>>(), ["How it plays", "Video", "This TV"]);
        assert_eq!(sections[1], sent);
        assert_eq!(
            facts(&sections[0]),
            [
                ("Playback", "Transcoding"),
                ("Why", "Interlaced video is made progressive."),
                ("Video", video),
                ("Bitrate", "12 Mbps → 8.0 Mbps"),
                ("Encoder", "x264"),
                ("TV network speed", "48 Mbps"),
            ]
        );
        // The channel's stalls and the time to its first picture, as a video's.
        assert_eq!(
            facts(&sections[2]),
            [
                ("Player", "webOS media pipeline"),
                ("Buffered ahead", "2 s"),
                ("Stalls", "2"),
                ("First frame", "1240 ms")
            ]
        );
        // No picture yet: its stalls alone.
        let waiting = live_info_sections(Some(&details), &stats, 0, None);
        assert_eq!(facts(&waiting[2])[2..], [("Stalls", "0")]);
        // Nothing known of how it plays: the panel says it is asking.
        assert!(live_info_sections(None, &stats, 0, None).is_empty());

        // The compact readout: a video's lines in its order, its one Bitrate after the rows.
        let decoding = EngineStats { width: Some(1920), height: Some(1080), ..stats.clone() };
        let lines = live_readout_lines(&details, &decoding);
        assert_eq!(
            lines.iter().map(|(l, v)| (l.as_str(), v.as_str())).collect::<Vec<_>>(),
            [
                ("Playback", "Transcoding"),
                ("Video", video),
                ("Encoder", "x264"),
                ("Bitrate", "12 Mbps → 8.0 Mbps"),
                ("Decoded", "1920×1080"),
                ("Buffer", "2 s ahead"),
            ]
        );

        // A video's This TV has the same facts.
        let playing = PlayerState {
            details: Some(PlaybackDetails {
                method: "Direct play".into(),
                why: None,
                pipeline: None,
                rows: Vec::new(),
                playback_method: Default::default(),
                file: None,
                video: None,
                audio: None,
                subtitle: None,
                subtitle_delivery: None,
                transcode: None,
            }),
            stalls: 3,
            first_frame_ms: Some(840),
            ..PlayerState::default()
        };
        let sections = info_sections(&playing, &stats);
        assert_eq!(
            facts(sections.last().unwrap()),
            [("Player", "webOS media pipeline"), ("Buffered ahead", "2 s"), ("Stalls", "3"), ("First frame", "840 ms"),]
        );
    }
}
