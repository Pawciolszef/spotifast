//! Lyrics drawn the way Spotify's own apps draw them: big bold lines on the
//! cover's colour, the sung and the passed lines white, the ones to come
//! dark, and the view gliding so the sung line stays near the top. Words
//! light up one by one only when the source really times them word by word;
//! a line timed as a whole lights up as a whole.

use std::hash::{Hash, Hasher};
use std::sync::Arc;

use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, Galley, Rect, Sense, pos2, vec2};

use crate::lyrics::Lyrics;
use crate::theme;

/// How the view is set out.
pub(super) struct Style {
    /// The lines' font size.
    pub size: f32,
    /// The room between lines.
    pub gap: f32,
    /// Where the sung line sits, as a share of the view from the top.
    pub anchor: f32,
    /// The room left and right of the lines.
    pub margin: f32,
    /// The colour behind the lines, when the view should fade them into it
    /// at its top and bottom edges.
    pub fade_into: Option<Color32>,
    /// Whether the reader can scroll the lines and click one to play from
    /// it. A preview, such as the Now playing card, only follows the song
    /// and leaves clicks and the wheel to what it sits in.
    pub interactive: bool,
}

/// What the reader did and what the view shows.
#[derive(Default)]
pub(super) struct Shown {
    /// The line being sung, by its index in the lyrics.
    pub active_line: Option<usize>,
    /// A line was clicked: play from when it starts.
    pub seek: Option<u32>,
    /// The reader scrolled or dragged the lyrics.
    pub scrolled_by_hand: bool,
}

/// The line being sung, and every word of it already sung.
const SUNG: Color32 = Color32::WHITE;
/// Lines already sung: still white, a little quieter than the sung one.
const PASSED: Color32 = Color32::from_rgba_premultiplied(200, 200, 200, 200);
/// Lines still to come: dark over the cover's colour.
const COMING: Color32 = Color32::from_rgba_premultiplied(0, 0, 0, 150);
/// A line under the pointer, which a click plays from.
const HOVERED: Color32 = Color32::from_rgba_premultiplied(235, 235, 235, 235);
/// Background vocals, as a share of the line's font size.
const BACKGROUND_SIZE: f32 = 0.72;
/// How quickly the view catches up with the sung line, per second.
const SCROLL_RATE: f32 = 9.0;
/// How long a line takes to change colour.
const COLOR_SECONDS: f32 = 0.22;
/// How tall the top and bottom fades are.
const FADE_TOP: f32 = 28.0;
const FADE_BOTTOM: f32 = 64.0;

/// One line laid out, white; painted in its colour.
#[derive(Clone)]
struct Laid {
    main: Option<Arc<Galley>>,
    background: Option<Arc<Galley>>,
    /// Its top, from the top of the first line.
    top: f32,
    height: f32,
    /// Whether it reads right to left: such a line lights up as a whole.
    rtl: bool,
}

#[derive(Clone, Default)]
struct State {
    key: u64,
    laid: Vec<Laid>,
    total: f32,
    /// How far down the lines are scrolled, from the first line's top.
    scroll: f32,
    /// Whether `scroll` has been set for these lyrics yet.
    placed: bool,
}

fn layout_key(uri: &str, lyrics: &Lyrics, width: f32, style: &Style) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    uri.hash(&mut hasher);
    lyrics.synced.hash(&mut hasher);
    for line in &lyrics.lines {
        line.text.hash(&mut hasher);
        line.background.len().hash(&mut hasher);
    }
    width.round().to_bits().hash(&mut hasher);
    style.size.round().to_bits().hash(&mut hasher);
    style.gap.round().to_bits().hash(&mut hasher);
    hasher.finish()
}

fn lay_out(painter: &egui::Painter, lyrics: &Lyrics, wrap: f32, style: &Style) -> (Vec<Laid>, f32) {
    let lead = theme::bold(style.size);
    let small = theme::bold((style.size * BACKGROUND_SIZE).round());
    let mut top = 0.0;
    let mut laid = Vec::with_capacity(lyrics.lines.len());
    for line in &lyrics.lines {
        let text = line.text.trim_end();
        let main = (!text.trim().is_empty()).then(|| {
            crate::bidi::layout(painter, text, lead.clone(), Color32::WHITE, wrap, usize::MAX, None)
        });
        let background_text: String = line.background.iter().map(|word| word.text.as_str()).collect();
        let background_text = background_text.trim();
        let background = (!background_text.is_empty()).then(|| {
            crate::bidi::layout(
                painter,
                background_text,
                small.clone(),
                Color32::WHITE,
                wrap,
                usize::MAX,
                None,
            )
        });
        let mut height = main.as_ref().map_or(style.size * 0.5, |galley| galley.size().y);
        if let Some(galley) = &background {
            height += style.size * 0.15 + galley.size().y;
        }
        laid.push(Laid {
            main,
            background,
            top,
            height,
            rtl: crate::bidi::is_rtl(&line.text),
        });
        top += height + style.gap;
    }
    (laid, (top - style.gap).max(0.0))
}

fn lerp(from: Color32, to: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let channel = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * t).round() as u8;
    Color32::from_rgba_premultiplied(
        channel(from.r(), to.r()),
        channel(from.g(), to.g()),
        channel(from.b(), to.b()),
        channel(from.a(), to.a()),
    )
}

/// Shows `lyrics` at `position_ms` in the rest of `ui`, following the song
/// while `following`.
pub(super) fn show(
    ui: &mut egui::Ui,
    id: egui::Id,
    uri: &str,
    lyrics: &Lyrics,
    position_ms: u32,
    following: bool,
    style: &Style,
) -> Shown {
    let ctx = ui.ctx().clone();
    let view = ui.available_rect_before_wrap();
    let area = ui.allocate_rect(
        view,
        if style.interactive {
            Sense::drag()
        } else {
            Sense::hover()
        },
    );
    let painter = ui.painter().with_clip_rect(view);
    let wrap = (view.width() - style.margin * 2.0).max(40.0);
    let mut state = ctx
        .data_mut(|data| data.get_temp::<State>(id))
        .unwrap_or_default();
    let key = layout_key(uri, lyrics, wrap, style);
    if state.key != key {
        let same_song = state.placed && state.laid.len() == lyrics.lines.len();
        let (laid, total) = lay_out(&painter, lyrics, wrap, style);
        state.key = key;
        state.laid = laid;
        state.total = total;
        state.placed = same_song;
    }

    let mut shown = Shown::default();
    let active = if lyrics.synced {
        lyrics.active_line(position_ms)
    } else {
        None
    };
    shown.active_line = active;

    // Where the view wants to be: the sung line at the anchor, or the top.
    let lead_room = view.height() * style.anchor;
    let target = match active {
        Some(index) => state.laid[index].top - lead_room,
        None if lyrics.synced => -lead_room,
        None => 0.0,
    };
    let lowest = -lead_room;
    let highest = (state.total - lead_room).max(lowest);

    // The reader's own scrolling wins over following.
    let hovered = style.interactive && ui.rect_contains_pointer(view);
    let wheel = if hovered {
        ui.input(|input| input.smooth_scroll_delta.y)
    } else {
        0.0
    };
    let dragged = area.drag_delta().y;
    let by_hand = wheel + dragged;
    if by_hand.abs() > 0.0 {
        state.scroll -= by_hand;
        shown.scrolled_by_hand = true;
    } else if !state.placed {
        state.scroll = target;
    } else if following && lyrics.synced {
        let dt = ctx.input(|input| input.stable_dt).clamp(0.0, 0.05);
        let reduced = crate::motion::reduced(&ctx);
        if reduced {
            state.scroll = target;
        } else {
            state.scroll += (target - state.scroll) * (1.0 - (-SCROLL_RATE * dt).exp());
            if (target - state.scroll).abs() < 0.5 {
                state.scroll = target;
            } else {
                ctx.request_repaint();
            }
        }
    }
    state.placed = true;
    state.scroll = state.scroll.clamp(lowest, highest);

    let origin = view.top() - state.scroll;
    let left = view.left() + style.margin;
    for (index, line) in lyrics.lines.iter().enumerate() {
        let laid = &state.laid[index];
        let top = origin + laid.top;
        if top > view.bottom() || top + laid.height < view.top() {
            continue;
        }
        let rect = Rect::from_min_size(pos2(left, top), vec2(wrap, laid.height));
        let timed = lyrics.synced && line.at_ms.is_some();
        // A preview senses nothing, so a click reaches what it sits in.
        let pointed = style.interactive && {
            let response = ui.interact(rect, id.with(("line", index)), Sense::click());
            if timed && response.clicked() {
                shown.seek = line.at_ms;
            }
            response.hovered()
        };
        if timed && pointed {
            ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        // How lit the line is: 2 while sung, 1 once passed, 0 while to come.
        let level = match active {
            _ if !lyrics.synced => 2.0,
            Some(at) if index == at => 2.0,
            Some(at) if index < at => 1.0,
            _ => 0.0,
        };
        let lit = ctx.animate_value_with_time(
            id.with(("lit", index)),
            level,
            crate::motion::seconds(&ctx, COLOR_SECONDS),
        );
        let mut color = if lit >= 1.0 {
            lerp(PASSED, SUNG, lit - 1.0)
        } else {
            lerp(COMING, PASSED, lit)
        };
        if timed && pointed && Some(index) != active {
            color = HOVERED;
        }
        let words_timed = Some(index) == active && !line.words.is_empty() && !laid.rtl;
        if let Some(galley) = &laid.main {
            if words_timed {
                // Each word lights up as it is sung.
                let mut job = LayoutJob::default();
                job.wrap.max_width = wrap;
                for word in &line.words {
                    let word_color = lerp(COMING, SUNG, word.progress(position_ms));
                    job.append(
                        &word.text,
                        0.0,
                        TextFormat::simple(theme::bold(style.size), word_color),
                    );
                }
                let words = painter.layout_job(job);
                painter.galley(rect.min, words, SUNG);
                ctx.request_repaint();
            } else {
                let at = crate::bidi::galley_pos(rect, galley);
                painter.galley_with_override_text_color(at, galley.clone(), color);
            }
        }
        if let Some(galley) = &laid.background {
            let below = laid.main.as_ref().map_or(0.0, |main| main.size().y + style.size * 0.15);
            let back_rect = Rect::from_min_size(pos2(left, top + below), vec2(wrap, galley.size().y));
            let at = crate::bidi::galley_pos(back_rect, galley);
            painter.galley_with_override_text_color(at, galley.clone(), color.gamma_multiply(0.8));
        }
    }

    if let Some(fade) = style.fade_into {
        let top = Rect::from_min_size(view.min, vec2(view.width(), FADE_TOP));
        painter.add(super::widgets::vertical_gradient(top, fade, Color32::TRANSPARENT));
        let bottom = Rect::from_min_max(pos2(view.left(), view.bottom() - FADE_BOTTOM), view.max);
        painter.add(super::widgets::vertical_gradient(bottom, Color32::TRANSPARENT, fade));
    }

    ctx.data_mut(|data| data.insert_temp(id, state));
    shown
}

/// The colour Spotify sets its lyrics on, from the cover's colour: deep and
/// saturated enough that white lines read on it, grey for a grey cover.
pub(super) fn backdrop_color(cover: Option<Color32>) -> Color32 {
    const NEUTRAL: Color32 = Color32::from_rgb(0x53, 0x53, 0x53);
    let Some(cover) = cover else {
        return NEUTRAL;
    };
    let hsva = egui::ecolor::HsvaGamma::from(cover);
    if hsva.s < 0.12 {
        return NEUTRAL;
    }
    let deep = egui::ecolor::HsvaGamma {
        h: hsva.h,
        s: hsva.s.clamp(0.45, 0.8),
        v: 0.5,
        a: 1.0,
    };
    Color32::from(deep)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_grey_cover_gives_spotifys_grey() {
        assert_eq!(
            backdrop_color(Some(Color32::from_rgb(120, 120, 120))),
            Color32::from_rgb(0x53, 0x53, 0x53)
        );
        assert_eq!(backdrop_color(None), Color32::from_rgb(0x53, 0x53, 0x53));
    }

    #[test]
    fn a_coloured_cover_gives_a_deep_colour_white_reads_on() {
        let color = backdrop_color(Some(Color32::from_rgb(250, 60, 40)));
        assert!(color.r() > color.g() && color.r() > color.b(), "keeps the hue: {color:?}");
        assert!(color.r() <= 140, "deep enough for white text: {color:?}");
    }
}
