//! The playback queue, as a page or as a side panel.

use std::sync::Arc;

use egui::{Align, Frame, Layout, Margin, Rect, UiBuilder};

use crate::api::models::PlayableItem;
use crate::app::App;
use crate::i18n::{Locale, gettext};
use crate::model::{Action, DragTrack, Loadable, Page, QueueTab, RowContext};
use crate::theme::{self, Icon};

use super::widgets::{self, TrackRow};

pub fn page(app: &mut App, ui: &mut egui::Ui) {
    let palette = app.palette;
    ui.add_space(8.0);
    // The queue refreshes on track changes, additions, and while visible.
    let offer_save = !app.queue_playlist_uris().is_empty();
    ui.horizontal(|ui| {
        theme::text(
            ui,
            gettext(app.locale, "Queue"),
            theme::bold(28.0),
            palette.text,
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if save_button(ui, &palette, offer_save, app.locale) {
                app.actions.push(Action::SaveQueueAsPlaylist);
            }
        });
    });
    ui.add_space(12.0);
    contents(app, ui, false);
}

/// Draws the panel open.
pub fn side_panel(app: &mut App, ui: &mut egui::Ui) {
    draw_panel(app, ui, true);
}

/// Draws the panel sliding toward shown or hidden, as it is set to be.
pub(super) fn side_panel_sliding(app: &mut App, ui: &mut egui::Ui) {
    let wanted = app.show_queue_panel;
    draw_panel(app, ui, wanted);
}

fn draw_panel(app: &mut App, ui: &mut egui::Ui, wanted: bool) {
    let palette = app.palette;
    let fit = super::yielding_panel(
        ui,
        "queue-panel",
        theme::SIDE_PANEL_MIN_WIDTH..=560.0,
        app.settings.queue_width,
        ui.available_width() - super::topbar::least_width(ui.ctx()),
    );
    let panel = egui::Panel::right("queue-panel")
        .resizable(true)
        .default_size(app.settings.queue_width)
        .size_range(fit.range.clone())
        .show_separator_line(false)
        .frame(
            Frame::new()
                .fill(palette.panel)
                .inner_margin(Margin::symmetric(12, 12)),
        );
    // The panel slides in and out instead of appearing at once.
    let mut shown = wanted;
    let response = panel
        .drag_to_open(false)
        .show_collapsible(ui, &mut shown, |ui| {
            if !app.queue_full {
                super::lyrics::paint_panel_backdrop(app, ui);
            }
            super::arriving(ui, "right-panel", 0, |ui| {
                super::arriving(ui, "queue-view", u64::from(app.queue_full), |ui| {
                    if app.queue_full {
                        full_queue(app, ui);
                    } else {
                        now_playing_view(app, ui);
                    }
                });
            });
        });
    // Dragged narrower than it can be, the panel closes.
    if wanted && !shown {
        app.actions.push(Action::ToggleQueuePanel);
    }
    let Some(response) = response else {
        return;
    };
    // Mid-slide the panel draws narrower than it is, which is no width
    // anyone chose.
    if !super::panel_settled(ui, "queue-panel", shown) {
        return;
    }
    let width = response.response.rect.width();
    // Adopt the drawn width only from the person's own drag. The panel
    // also draws clamped copies of widths chosen elsewhere (the
    // fullscreen column shares this setting below the panel minimum),
    // and those must never overwrite the remembered width.
    if (width - app.settings.queue_width).abs() > 1.0 && super::panel_dragged(ui, "queue-panel") {
        app.settings.queue_width = width;
        app.actions.push(Action::SettingsChanged);
    }
}

/// How many songs to come the Now playing view lists before the button to
/// the whole queue.
const NEXT_IN_QUEUE: usize = 3;

/// The queue panel's first view, as Spotify's Now playing view: the song's
/// cover large, its name, its lyrics as they are sung, how often it was
/// played, and the next few songs, with the whole queue a click away.
fn now_playing_view(app: &mut App, ui: &mut egui::Ui) {
    let palette = app.palette;
    let window_controls = super::window_controls_reservation(
        ui.ctx(),
        app.show_queue_panel,
        app.show_lyrics_panel,
        ui.available_width(),
    );
    ui.add_space(window_controls.queue_top);
    let heading = app
        .playing_from()
        .map(|from| from.name.to_string())
        .unwrap_or_else(|| gettext(app.locale, "Now playing").to_string());
    let mut close = false;
    let mut full = false;
    egui::Sides::new().shrink_left().show(
        ui,
        |ui| {
            ui.add_space(4.0);
            theme::text(ui, heading, theme::bold(16.0), palette.text);
        },
        |ui| {
            close = theme::icon_button(
                ui,
                Icon::X,
                18.0,
                palette.secondary,
                palette.text,
                &gettext(app.locale, "Close"),
            )
            .clicked();
            full = theme::icon_button(
                ui,
                Icon::ListVideo,
                18.0,
                palette.secondary,
                palette.text,
                &gettext(app.locale, "Open queue"),
            )
            .clicked();
        },
    );
    if close {
        app.actions.push(Action::ToggleQueuePanel);
    }
    if full {
        app.actions.push(Action::ShowFullQueue(true));
    }
    ui.add_space(10.0);
    crate::autoscroll::show(
        ui,
        "queue-now-playing-scroll",
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
            .content_margin(egui::Margin {
                left: 0,
                right: 6,
                top: 0,
                bottom: 12,
            }),
        egui::Vec2b::new(false, true),
        |ui| now_playing_contents(app, ui),
    );
}

fn now_playing_contents(app: &mut App, ui: &mut egui::Ui) {
    let palette = app.palette;
    let Some(now) = app.now_playing() else {
        widgets::empty_state(
            ui,
            &palette,
            Icon::Music,
            &gettext(app.locale, "Nothing playing"),
            &gettext(app.locale, "Play a song to see it here."),
        );
        return;
    };
    // Cards sit a shade off the wash, in either theme.
    let card = palette
        .text
        .gamma_multiply(if palette.dark { 0.07 } else { 0.05 });
    let song = app.now_playing_item();
    let mut responses = Vec::new();
    responses.push(now_playing_cover(app, ui, &now));
    ui.add_space(14.0);
    let mut like = false;
    // The name and the artists cannot push actions while the heart beside
    // them reads the app, so what they open waits here.
    let mut opened: Option<Action> = None;
    let words_key = egui::Id::unique(&now.uri).value();
    egui::Sides::new().shrink_left().show(
        ui,
        |ui| {
            super::arriving(ui, "queue-now-playing-words", words_key, |ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    let title = marquee_link(ui, &now.title, theme::bold(22.0), palette.text);
                    if title.clicked() {
                        opened = album_or_show(&now);
                    }
                    responses.push(title);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        let font = theme::regular(14.0);
                        if now.artists.is_empty() {
                            let response =
                                lifting_link(ui, &now.subtitle, font, palette.secondary, palette.text);
                            if response.clicked()
                                && let Some(id) = &now.show_id
                            {
                                opened = Some(Action::Open(Page::Show(id.clone())));
                            }
                            responses.push(response);
                            return;
                        }
                        for (index, artist) in now.artists.iter().enumerate() {
                            if index > 0 {
                                theme::text(ui, ", ", font.clone(), palette.secondary);
                            }
                            if let Some(id) = &artist.id {
                                let response = lifting_link(
                                    ui,
                                    &artist.name,
                                    font.clone(),
                                    palette.secondary,
                                    palette.text,
                                );
                                if response.clicked() {
                                    opened = Some(Action::Open(Page::Artist(id.clone())));
                                }
                                responses.push(response);
                            } else {
                                theme::text(ui, &artist.name, font.clone(), palette.secondary);
                            }
                        }
                    });
                });
            });
        },
        |ui| {
            if now.is_episode {
                return;
            }
            let saved = app.is_saved(&now.uri).unwrap_or(false);
            let (icon, color, hover, tip) = if saved {
                (
                    Icon::HeartFilled,
                    palette.accent,
                    palette.accent_hover,
                    gettext(app.locale, "Remove from Liked Songs"),
                )
            } else {
                (
                    Icon::Heart,
                    palette.secondary,
                    palette.text,
                    gettext(app.locale, "Save to Liked Songs"),
                )
            };
            let heart = theme::icon_button(ui, icon, 20.0, color, hover, &tip);
            like = heart.clicked();
            heart_burst(ui, heart.rect.center(), like && !saved, palette.accent);
        },
    );
    if let Some(action) = opened {
        app.actions.push(action);
    }
    if like {
        app.actions.push(Action::ToggleSaved(now.uri.clone()));
    }
    // The cover, the name and the artists carry the song: dragged onto a
    // playlist they add it, and right-clicked they offer the song's menu,
    // as in the player bar.
    if let Some(item) = &song {
        if responses
            .iter()
            .any(|response| response.drag_started_by(egui::PointerButton::Primary))
        {
            egui::DragAndDrop::set_payload(
                ui.ctx(),
                DragTrack {
                    title: item.name().to_string(),
                    image: app.item_image(item, 64),
                    items: vec![item.clone()],
                    from: None,
                    source_playlist: None,
                },
            );
        }
        let context = app.editable_context_playlist();
        for response in &responses {
            fastframe_ui::Menu::new().show_context(response, |ui| {
                widgets::item_menu(ui, app, item, context.as_ref(), None)
            });
        }
    }
    ui.add_space(16.0);
    if !now.is_episode {
        super::lyrics::lyrics_card(app, ui, card);
        ui.add_space(12.0);
        statsfm_card(app, ui, card, &now);
        ui.add_space(12.0);
    }
    next_in_queue_card(app, ui, card);
}

/// Where the song's name leads: its album, or an episode's show.
fn album_or_show(now: &crate::app::NowPlaying) -> Option<Action> {
    if let Some(id) = &now.album_id {
        Some(Action::Open(Page::Album(id.clone())))
    } else {
        now.show_id
            .as_ref()
            .map(|id| Action::Open(Page::Show(id.clone())))
    }
}

/// How far the cover sits in from its place until the pointer lifts it.
const COVER_REST_INSET: f32 = 4.0;

/// The playing cover, large. Under the pointer it lifts, darkens and
/// offers the previous song, play or pause, and the next; a click anywhere
/// else on it opens the album.
fn now_playing_cover(
    app: &mut App,
    ui: &mut egui::Ui,
    now: &crate::app::NowPlaying,
) -> egui::Response {
    let palette = app.palette;
    let side = ui.available_width();
    let (place, response) =
        ui.allocate_exact_size(egui::vec2(side, side), egui::Sense::click_and_drag());
    let pointer_in = ui.rect_contains_pointer(place);
    let lift = ui
        .ctx()
        .animate_bool_with_time(response.id.with("lift"), pointer_in, 0.18);
    let cover = place.shrink(COVER_REST_INSET * (1.0 - lift));
    let rest_shadow = if palette.dark { 110.0 } else { 50.0 };
    ui.painter().add(
        egui::epaint::Shadow {
            offset: [0, (10.0 + 6.0 * lift) as i8],
            blur: (30.0 + 14.0 * lift) as u8,
            spread: 0,
            color: egui::Color32::from_black_alpha((rest_shadow + 40.0 * lift) as u8),
        }
        .as_shape(cover, 10.0),
    );
    widgets::playing_cover(
        ui,
        &palette,
        app.backend.art(),
        "queue-now-playing",
        now.art_url.as_deref().or(now.art_small.as_deref()),
        cover,
        10.0,
    );
    if lift > 0.01 {
        ui.painter().rect_filled(
            cover,
            10.0,
            egui::Color32::from_black_alpha((70.0 * lift) as u8),
        );
    }
    if now.can_control && lift > 0.01 {
        let center = cover.center();
        let gap = (cover.width() * 0.24).clamp(52.0, 90.0);
        let id = response.id;
        if cover_button(
            ui,
            id.with("previous"),
            center - egui::vec2(gap, 0.0),
            20.0,
            Icon::SkipBackFilled,
            false,
            lift,
            &gettext(app.locale, "Previous"),
        ) {
            app.actions.push(Action::Previous);
        }
        let (icon, tip) = if now.playing {
            (Icon::PauseFilled, gettext(app.locale, "Pause"))
        } else {
            (Icon::PlayFilled, gettext(app.locale, "Play"))
        };
        if cover_button(ui, id.with("toggle"), center, 30.0, icon, true, lift, &tip) {
            app.actions.push(Action::TogglePlay);
        }
        if cover_button(
            ui,
            id.with("next"),
            center + egui::vec2(gap, 0.0),
            20.0,
            Icon::SkipForwardFilled,
            false,
            lift,
            &gettext(app.locale, "Next"),
        ) {
            app.actions.push(Action::Next);
        }
    }
    let opens = album_or_show(now);
    let response = if opens.is_some() {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    };
    if response.clicked()
        && let Some(action) = opens
    {
        app.actions.push(action);
    }
    response
}

/// A round button over the cover, shown as far as the cover is lifted:
/// white with a dark glyph for play or pause, dark glass for the skips.
#[allow(
    clippy::too_many_arguments,
    reason = "where the button sits, what it shows and how far it is shown"
)]
fn cover_button(
    ui: &egui::Ui,
    id: egui::Id,
    center: egui::Pos2,
    radius: f32,
    icon: Icon,
    main: bool,
    lift: f32,
    tip: &str,
) -> bool {
    let rect = Rect::from_center_size(center, egui::Vec2::splat(radius * 2.0));
    let response = ui
        .interact(rect, id, egui::Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tip);
    let hover = ui
        .ctx()
        .animate_bool_with_time(id.with("hover"), response.hovered(), 0.12);
    let pressed = if response.is_pointer_button_down_on() {
        0.92
    } else {
        1.0
    };
    let shown = radius * (0.8 + 0.2 * lift) * (1.0 + 0.08 * hover) * pressed;
    let (disc, glyph) = if main {
        (egui::Color32::WHITE, egui::Color32::BLACK)
    } else {
        (
            egui::Color32::from_black_alpha((120.0 + 60.0 * hover) as u8),
            egui::Color32::WHITE,
        )
    };
    ui.painter()
        .circle_filled(center, shown, disc.gamma_multiply(lift));
    theme::paint_icon(
        ui,
        icon,
        Rect::from_center_size(center, egui::Vec2::splat(shown * 2.0)),
        shown * 0.9,
        glyph.gamma_multiply(lift),
    );
    response.clicked()
}

/// How fast a name too long for the panel rolls by under the pointer, in
/// points a second, the room between its end and its next start, and how
/// long it waits before it starts to roll.
const MARQUEE_SPEED: f32 = 36.0;
const MARQUEE_GAP: f32 = 48.0;
const MARQUEE_PAUSE: f64 = 0.7;

/// A one-line link that, when too long for its room, ends in an ellipsis
/// and rolls by under the pointer, the way Spotify shows a long title.
fn marquee_link(
    ui: &mut egui::Ui,
    text: &str,
    font: egui::FontId,
    color: egui::Color32,
) -> egui::Response {
    if crate::bidi::is_rtl(text) {
        return theme::link(ui, text, font, color).interact(egui::Sense::click_and_drag());
    }
    let room = ui.available_width();
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), font.clone(), color);
    let long = galley.size().x > room;
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(galley.size().x.min(room), galley.size().y),
        egui::Sense::click_and_drag(),
    );
    let id = response.id.with("marquee");
    let now = ui.input(|input| input.time);
    let rolling = long && response.hovered() && !crate::motion::instant(ui.ctx());
    let since = ui.ctx().data_mut(|data| {
        if !rolling {
            data.remove::<f64>(id);
            return None;
        }
        let start = data.get_temp::<f64>(id).unwrap_or(now);
        data.insert_temp(id, start);
        Some(start)
    });
    let painter = ui.painter_at(rect);
    if let Some(start) = since {
        let elapsed = (now - start - MARQUEE_PAUSE).max(0.0) as f32;
        let cycle = galley.size().x + MARQUEE_GAP;
        let offset = (elapsed * MARQUEE_SPEED) % cycle;
        painter.galley(
            rect.min - egui::vec2(offset, 0.0),
            galley.clone(),
            color,
        );
        painter.galley(rect.min + egui::vec2(cycle - offset, 0.0), galley, color);
        ui.ctx().request_repaint();
    } else if long {
        let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, color);
        job.wrap = egui::text::TextWrapping::truncate_at_width(room);
        painter.galley(rect.min, ui.painter().layout_job(job), color);
    } else {
        painter.galley(rect.min, galley, color);
    }
    if response.hovered() {
        ui.painter().hline(
            rect.x_range(),
            rect.bottom() - 1.0,
            egui::Stroke::new(1.0, color),
        );
    }
    let enabled = ui.is_enabled();
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Link, enabled, text));
    theme::focus_ring(ui, &response);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A link whose colour brightens smoothly under the pointer, for the
/// artists under the name.
fn lifting_link(
    ui: &mut egui::Ui,
    text: &str,
    font: egui::FontId,
    color: egui::Color32,
    hover: egui::Color32,
) -> egui::Response {
    if crate::bidi::is_rtl(text) {
        return theme::link(ui, text, font, color).interact(egui::Sense::click_and_drag());
    }
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), font, egui::Color32::PLACEHOLDER);
    let (rect, response) = ui.allocate_exact_size(galley.size(), egui::Sense::click_and_drag());
    let lift = ui
        .ctx()
        .animate_bool_with_time(response.id.with("lift"), response.hovered(), 0.12);
    let shown = mix(color, hover, lift);
    ui.painter().galley(rect.min, galley, shown);
    if response.hovered() {
        ui.painter().hline(
            rect.x_range(),
            rect.bottom() - 1.0,
            egui::Stroke::new(1.0, shown),
        );
    }
    let enabled = ui.is_enabled();
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Link, enabled, text));
    theme::focus_ring(ui, &response);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// `a` turned `t` of the way toward `b`.
fn mix(a: egui::Color32, b: egui::Color32, t: f32) -> egui::Color32 {
    let (a, b) = (a.to_array(), b.to_array());
    let channel = |i: usize| egui::lerp(f32::from(a[i])..=f32::from(b[i]), t).round() as u8;
    egui::Color32::from_rgba_premultiplied(channel(0), channel(1), channel(2), channel(3))
}

/// How long the ring around a newly liked heart takes to spread and fade.
const BURST_SECONDS: f64 = 0.5;

/// A ring and a few sparks spreading from the heart when a song is liked.
fn heart_burst(ui: &egui::Ui, center: egui::Pos2, liked_now: bool, color: egui::Color32) {
    let ctx = ui.ctx();
    if crate::motion::instant(ctx) {
        return;
    }
    let id = egui::Id::unique("queue-heart-burst");
    let now = ui.input(|input| input.time);
    if liked_now {
        ctx.data_mut(|data| data.insert_temp(id, now));
    }
    let Some(start) = ctx.data(|data| data.get_temp::<f64>(id)) else {
        return;
    };
    let t = ((now - start) / BURST_SECONDS) as f32;
    if !(0.0..1.0).contains(&t) {
        return;
    }
    let spread = egui::emath::easing::cubic_out(t);
    let fade = 1.0 - t;
    let painter = ui.painter();
    painter.circle_stroke(
        center,
        10.0 + 14.0 * spread,
        egui::Stroke::new(0.5 + 2.0 * fade, color.gamma_multiply(fade)),
    );
    for spark in 0..6 {
        let angle = spark as f32 * std::f32::consts::TAU / 6.0 + 0.3;
        let reach = 12.0 + 18.0 * spread;
        painter.circle_filled(
            center + egui::vec2(angle.cos(), angle.sin()) * reach,
            2.2 * fade,
            color.gamma_multiply(fade),
        );
    }
    ctx.request_repaint();
}

/// How often the connected stats.fm profile played the song, or the way
/// to connect one.
fn statsfm_card(
    app: &mut App,
    ui: &mut egui::Ui,
    fill: egui::Color32,
    now: &crate::app::NowPlaying,
) {
    let palette = app.palette;
    let connected = app.settings.statsfm_user.is_some();
    if connected && app.statsfm.track_uri.as_deref() != Some(now.uri.as_str()) {
        app.actions.push(Action::LoadStatsFmTrack);
    }
    let response = Frame::new()
        .fill(fill)
        .corner_radius(12)
        .inner_margin(Margin::symmetric(16, 14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                theme::icon(ui, Icon::TrendingUp, 16.0, palette.accent);
                theme::text(ui, "stats.fm", theme::bold(15.0), palette.text);
            });
            ui.add_space(6.0);
            if !connected {
                theme::text(
                    ui,
                    gettext(
                        app.locale,
                        "Connect your profile to see how often you played this.",
                    ),
                    theme::regular(13.0),
                    palette.secondary,
                );
                return;
            }
            match &app.statsfm.track {
                Loadable::Loaded(Some(stats)) if stats.streams > 0 => {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 18.0;
                        for (value, label) in [
                            (
                                super::dialogs::grouped(stats.streams),
                                gettext(app.locale, "Streams"),
                            ),
                            (
                                super::dialogs::grouped(stats.duration_ms / 60_000),
                                gettext(app.locale, "Minutes"),
                            ),
                        ] {
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 0.0;
                                theme::text(ui, value, theme::bold(22.0), palette.text);
                                theme::text(ui, label, theme::regular(12.0), palette.secondary);
                            });
                        }
                    });
                }
                Loadable::Loaded(_) => {
                    theme::text(
                        ui,
                        gettext(app.locale, "Not in your stats.fm history yet."),
                        theme::regular(13.0),
                        palette.secondary,
                    );
                }
                Loadable::Failed(error) => {
                    theme::text(ui, error, theme::regular(13.0), palette.secondary);
                }
                Loadable::NotLoaded | Loadable::Loading => {
                    theme::text(
                        ui,
                        gettext(app.locale, "Loading…"),
                        theme::regular(13.0),
                        palette.secondary,
                    );
                }
            }
        })
        .response
        .interact(egui::Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    if response.clicked() {
        app.actions.push(Action::OpenStatsFm);
    }
}

/// The next few songs, and the way to the whole queue.
fn next_in_queue_card(app: &mut App, ui: &mut egui::Ui, fill: egui::Color32) {
    let palette = app.palette;
    Frame::new()
        .fill(fill)
        .corner_radius(12)
        .inner_margin(Margin {
            left: 8,
            right: 8,
            top: 14,
            bottom: 12,
        })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let mut open = false;
            egui::Sides::new().shrink_left().show(
                ui,
                |ui| {
                    ui.add_space(8.0);
                    theme::text(
                        ui,
                        gettext(app.locale, "Next in queue"),
                        theme::bold(15.0),
                        palette.text,
                    );
                },
                |ui| {
                    ui.add_space(8.0);
                    open = theme::link(
                        ui,
                        gettext(app.locale, "Open queue"),
                        theme::semibold(13.0),
                        palette.secondary,
                    )
                    .clicked();
                },
            );
            if open {
                app.actions.push(Action::ShowFullQueue(true));
            }
            ui.add_space(6.0);
            match &app.queue {
                Loadable::Loaded(_) => {}
                Loadable::Failed(_) | Loadable::Loading | Loadable::NotLoaded => {
                    widgets::loading_row(ui, &palette, app.locale);
                    return;
                }
            }
            let len = app.queue.get().map_or(0, |queue| queue.queue.len());
            if len == 0 {
                ui.horizontal(|ui| {
                    ui.add_space(8.0);
                    theme::text(
                        ui,
                        gettext(app.locale, "Nothing queued"),
                        theme::regular(13.0),
                        palette.secondary,
                    );
                });
                return;
            }
            for index in 0..len.min(NEXT_IN_QUEUE) {
                queue_row(app, ui, index, true, 0.0);
            }
            if len > NEXT_IN_QUEUE {
                ui.add_space(8.0);
                ui.vertical_centered(|ui| {
                    if theme::pill_button(
                        ui,
                        &palette,
                        &gettext(app.locale, "Show more queue"),
                        false,
                    )
                    .clicked()
                    {
                        app.actions.push(Action::ShowFullQueue(true));
                    }
                });
            }
        });
}

/// The whole queue, as the panel showed it before: what plays next and what
/// was played, with the way back to what is playing.
fn full_queue(app: &mut App, ui: &mut egui::Ui) {
    let palette = app.palette;
    {
        {
            let window_controls = super::window_controls_reservation(
                ui.ctx(),
                app.show_queue_panel,
                app.show_lyrics_panel,
                ui.available_width(),
            );
            ui.add_space(window_controls.queue_top);
            // Measure buttons first and give the remaining width to the chips.
            // Without `shrink_left`, wrapped chips can overlap the close button.
            let tab = app.queue_tab;
            let offer_save = tab == QueueTab::Queue && !app.queue_playlist_uris().is_empty();
            let mut picked = None;
            let mut close = false;
            let mut save = false;
            let mut back = false;
            egui::Sides::new().shrink_left().show(
                ui,
                |ui| {
                    back = theme::icon_button(
                        ui,
                        Icon::ArrowLeft,
                        18.0,
                        palette.secondary,
                        palette.text,
                        &gettext(app.locale, "Back to Now playing"),
                    )
                    .clicked();
                    ui.add_space(2.0);
                    picked = widgets::chips(
                        ui,
                        &palette,
                        &[
                            (QueueTab::Queue, &gettext(app.locale, "Queue")),
                            (QueueTab::Recents, &gettext(app.locale, "Recent")),
                        ],
                        tab,
                    );
                },
                |ui| {
                    close = theme::icon_button(
                        ui,
                        Icon::X,
                        18.0,
                        palette.secondary,
                        palette.text,
                        &gettext(app.locale, "Close"),
                    )
                    .clicked();
                    save = save_button(ui, &palette, offer_save, app.locale);
                },
            );
            if back {
                app.actions.push(Action::ShowFullQueue(false));
            }
            if let Some(tab) = picked {
                app.actions.push(Action::SetQueueTab(tab));
            }
            if close {
                app.actions.push(Action::ToggleQueuePanel);
            }
            if save {
                app.actions.push(Action::SaveQueueAsPlaylist);
            }
            ui.add_space(8.0);
            // Lazy load recents when tab becomes visible.
            if app.queue_tab == QueueTab::Recents
                && !app.recents.loading
                && !app.recents.complete
                && app.recents.items.is_empty()
                && app.recents.error.is_none()
            {
                app.actions.push(Action::LoadMoreRecents);
            }
            crate::autoscroll::show(
                ui,
                "queue-panel-scroll",
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    // Keep rows and headings clear of the scroll bar.
                    .content_margin(egui::Margin {
                        left: 0,
                        right: 12,
                        top: 0,
                        bottom: 0,
                    }),
                egui::Vec2b::new(false, true),
                |ui| match app.queue_tab {
                    QueueTab::Queue => contents(app, ui, true),
                    QueueTab::Recents => recents_contents(app, ui),
                },
            );
        }
    }
}

/// Fullscreen queue column width bounds, shared with the lyrics layout
/// so both agree without duplicating numbers.
pub(crate) const FULLSCREEN_COLUMN_MIN: f32 = 240.0;
pub(crate) const FULLSCREEN_COLUMN_MAX: f32 = 380.0;

/// The column width a drag gesture works from: the drawn width, not the
/// saved one. The saved side-panel width can sit outside this column's
/// range, and starting there would swallow the first movement back
/// inside it.
pub(crate) fn fullscreen_column_drag_width(saved: f32, delta_x: f32) -> f32 {
    let drawn = saved.clamp(FULLSCREEN_COLUMN_MIN, FULLSCREEN_COLUMN_MAX);
    (drawn - delta_x).clamp(FULLSCREEN_COLUMN_MIN, FULLSCREEN_COLUMN_MAX)
}

/// The queue as the right column of lyrics fullscreen: the same rows as
/// the side panel, without the resizable panel chrome. The caller provides
/// the rect; everything here draws inside it.
pub fn fullscreen_column(app: &mut App, ui: &mut egui::Ui) {
    let palette = app.palette;
    // Drag strip on the column's left edge: same persisted width the side
    // panel uses, so both follow each resize. Explicit id, stable across
    // frames for the whole drag gesture.
    let strip = egui::Rect::from_min_size(
        egui::pos2(ui.max_rect().left() - 4.0, ui.max_rect().top()),
        egui::vec2(8.0, ui.max_rect().height()),
    );
    let grip = ui.interact(
        strip,
        egui::Id::unique("queue-column-resize"),
        egui::Sense::drag(),
    );
    if grip.hovered() || grip.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeColumn);
    }
    // Gutter between the divider and the content, mirroring the side
    // panel's frame margin, so headings never touch the edge.
    let mut inner = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_max(
        egui::pos2(ui.max_rect().left() + 12.0, ui.max_rect().top()),
        ui.max_rect().max,
    )));
    let ui = &mut inner;
    // The handle stays invisible until hovered, then fades a slim edge in:
    // the theme text color, so it reads white on dark and black on bright.
    let show = ui.ctx().animate_value_with_time(
        egui::Id::unique("queue-column-edge"),
        if grip.hovered() || grip.dragged() {
            1.0
        } else {
            0.0
        },
        0.15,
    );
    if show > 0.0 {
        ui.painter().vline(
            strip.center().x,
            strip.y_range(),
            egui::Stroke::new(1.0, palette.text.linear_multiply(show)),
        );
    }
    if grip.dragged() {
        let width = fullscreen_column_drag_width(app.settings.queue_width, grip.drag_delta().x);
        if (width - app.settings.queue_width).abs() > 0.5 {
            app.settings.queue_width = width;
            app.actions.push(Action::SettingsChanged);
        }
    }
    let tab = app.queue_tab;
    let offer_save = tab == QueueTab::Queue && !app.queue_playlist_uris().is_empty();
    let mut picked = None;
    let mut close = false;
    let mut save = false;
    egui::Sides::new().shrink_left().show(
        ui,
        |ui| {
            ui.add_space(4.0);
            picked = widgets::chips(
                ui,
                &palette,
                &[
                    (QueueTab::Queue, &gettext(app.locale, "Queue")),
                    (QueueTab::Recents, &gettext(app.locale, "Recent")),
                ],
                tab,
            );
        },
        |ui| {
            close = theme::icon_button(
                ui,
                Icon::X,
                18.0,
                palette.secondary,
                palette.text,
                &gettext(app.locale, "Close"),
            )
            .clicked();
            save = save_button(ui, &palette, offer_save, app.locale);
        },
    );
    if let Some(tab) = picked {
        app.actions.push(Action::SetQueueTab(tab));
    }
    if close {
        app.actions.push(Action::ToggleQueuePanel);
    }
    if save {
        app.actions.push(Action::SaveQueueAsPlaylist);
    }
    ui.add_space(8.0);
    // Lazy load recents when tab becomes visible.
    if app.queue_tab == QueueTab::Recents
        && !app.recents.loading
        && !app.recents.complete
        && app.recents.items.is_empty()
        && app.recents.error.is_none()
    {
        app.actions.push(Action::LoadMoreRecents);
    }
    crate::autoscroll::show(
        ui,
        "queue-fullscreen-scroll",
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            // Keep rows and headings clear of the scroll bar.
            .content_margin(egui::Margin {
                left: 0,
                right: 12,
                top: 0,
                bottom: 0,
            }),
        egui::Vec2b::new(false, true),
        |ui| match app.queue_tab {
            QueueTab::Queue => contents(app, ui, true),
            QueueTab::Recents => recents_contents(app, ui),
        },
    );
}

/// Saves the current and upcoming queue as a playlist.
fn save_button(
    ui: &mut egui::Ui,
    palette: &crate::theme::Palette,
    offer: bool,
    locale: Locale,
) -> bool {
    offer
        && theme::icon_button(
            ui,
            Icon::ListPlus,
            18.0,
            palette.secondary,
            palette.text,
            &gettext(locale, "Save as a playlist"),
        )
        .clicked()
}

/// Clears manual rows from the active local queue.
fn clear_button(app: &mut App, ui: &mut egui::Ui) {
    if !app.can_clear_queue() {
        return;
    }
    let palette = app.palette;
    if theme::icon_button(
        ui,
        Icon::Trash,
        18.0,
        palette.secondary,
        palette.text,
        &gettext(app.locale, "Clear queue"),
    )
    .clicked()
    {
        app.actions.push(Action::ClearQueue);
    }
}

/// A song was dropped on the queue this frame: the primary button was
/// released while a drag was over the given rect.
fn queue_drop(ui: &egui::Ui, rect: egui::Rect) -> Option<Arc<DragTrack>> {
    if ui.rect_contains_pointer(rect)
        && ui.input(|input| input.pointer.button_released(egui::PointerButton::Primary))
    {
        egui::DragAndDrop::take_payload::<DragTrack>(ui.ctx())
    } else {
        None
    }
}

/// Space below the now-playing row and below Playing next, before the next
/// section's heading.
const SECTION_GAP: f32 = 14.0;

fn contents(app: &mut App, ui: &mut egui::Ui, compact: bool) {
    let palette = app.palette;
    // Neither the Web API nor librespot can reorder or insert into a live
    // remote queue, so without local playback active every drop just
    // appends, same as the "Add to queue" menu item.
    let reorderable = app.queue_locally_reorderable();
    if !reorderable && let Some(track) = queue_drop(ui, ui.clip_rect()) {
        app.actions.push(Action::QueueMany {
            songs: track
                .items
                .iter()
                .map(|item| (item.uri().to_string(), item.name().to_string()))
                .collect(),
        });
    }
    match &app.queue {
        Loadable::Loaded(_) => {}
        Loadable::Loading | Loadable::NotLoaded => {
            widgets::loading_row(ui, &palette, app.locale);
            return;
        }
        Loadable::Failed(error) => {
            let error = error.clone();
            widgets::error_row(ui, app, &error, Some(crate::model::Page::Queue));
            return;
        }
    };
    let now = app.now_playing();
    // Prefer the player's current track because the Web API can lag after a
    // skip.
    let current: Option<PlayableItem> = match &now {
        Some(now) => app
            .queue
            .get()
            .and_then(|queue| queue.currently_playing.clone())
            .filter(|item| item.uri() == now.uri)
            .or_else(|| app.now_playing_item()),
        None => app
            .queue
            .get()
            .and_then(|queue| queue.currently_playing.clone()),
    };
    // Where the songs come from, above the song itself. A radio has no
    // page, so its name is plain text.
    if let Some(from) = app.playing_from().filter(|_| current.is_some()) {
        ui.horizontal(|ui| {
            theme::text(
                ui,
                gettext(app.locale, "Playing from"),
                theme::regular(13.0),
                palette.secondary,
            );
            match from.page {
                Some(page) => {
                    if theme::link(ui, from.name, theme::semibold(13.0), palette.text).clicked() {
                        app.actions.push(Action::Open(page));
                    }
                }
                None => {
                    theme::text(ui, from.name, theme::semibold(13.0), palette.text);
                }
            }
        });
        ui.add_space(10.0);
    }
    if let Some(current) = current.as_ref() {
        theme::text(
            ui,
            gettext(app.locale, "Now playing"),
            theme::semibold(14.0),
            palette.text,
        );
        ui.add_space(4.0);
        let context = RowContext::Uris(Arc::from([current.uri().to_string()]));
        widgets::track_row(
            ui,
            app,
            TrackRow {
                index: 0,
                number: Some(1),
                item: current,
                context: &context,
                show_cover: true,
                show_album: !compact,
                added_at: None,
                added_by: None,
                show_added_by: false,
                show_plays: false,
                compact,
                thin: false,
                shift: 0.0,
                picked: false,
                picked_songs: &[],
                picked_positions: &[],
                position: None,
            },
        );
        ui.add_space(SECTION_GAP);
    }
    if queue_is_empty(app) {
        // Nothing queued at all yet: the only slot a drop could land on is
        // the first one.
        if reorderable && let Some(track) = queue_drop(ui, ui.clip_rect()) {
            app.actions.push(Action::InsertInQueue {
                items: track.items.clone(),
                position: 0,
            });
        }
        widgets::empty_state(
            ui,
            &palette,
            Icon::ListVideo,
            &gettext(app.locale, "Nothing queued"),
            &gettext(app.locale, "Queued songs appear here."),
        );
        return;
    }
    let row_height = if compact {
        theme::COMPACT_ROW_HEIGHT
    } else {
        theme::ROW_HEIGHT
    };
    let queue_len = app.queue.get().map(|queue| queue.queue.len()).unwrap_or(0);
    // The user's own songs get their own section on top; the playing
    // context's rows follow under the usual heading. One numbering runs
    // through both, because that is the order things play.
    let queued_len = app.queued_rows_len().min(queue_len);
    if queued_len > 0 {
        // The trash sits with the songs it removes: only this section is
        // the user's to clear, the context below plays itself.
        ui.horizontal(|ui| {
            theme::text(
                ui,
                gettext(
                    app.locale,
                    // Translators: Songs added manually, before the current playlist or album continues.
                    "Playing next",
                ),
                theme::semibold(14.0),
                palette.text,
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                clear_button(app, ui);
            });
        });
        ui.add_space(4.0);
        if reorderable && egui::DragAndDrop::has_payload_of_type::<DragTrack>(ui.ctx()) {
            widgets::scroll_during_drag(ui);
        }
        let gap = ui.spacing().item_spacing.y;
        // Calculate the nearest drop slot from fixed row height because
        // virtualized rows are not all available during drawing.
        let list_top = ui.cursor().top();
        // Bound the hit test to Playing next's own rows and the space below
        // them, where the append-at-the-end slot sits. The scroll area's
        // clip rect also covers Next up below, which is never a drop target.
        let section_rect = egui::Rect::from_min_max(
            egui::pos2(ui.clip_rect().left(), list_top),
            egui::pos2(
                ui.clip_rect().right(),
                list_top + queued_len as f32 * (row_height + gap) + SECTION_GAP,
            ),
        );
        let move_slot = reorderable
            .then(|| {
                egui::DragAndDrop::payload::<DragTrack>(ui.ctx())?;
                if !ui.rect_contains_pointer(section_rect) {
                    return None;
                }
                let pos = ui
                    .ctx()
                    .pointer_latest_pos()
                    .filter(|pos| section_rect.contains(*pos))?;
                let row = (pos.y - list_top) / (row_height + gap);
                (row >= 0.0).then(|| (row.round() as usize).min(queued_len))
            })
            .flatten();
        widgets::virtual_rows(ui, queued_len, row_height + gap, |ui, index| {
            let width = ui.available_width();
            let shift = ui.ctx().animate_value_with_time(
                ui.scope_id().with(("queue-move-shift", index)),
                match move_slot {
                    Some(slot) if index < slot => -4.0,
                    Some(_) => 4.0,
                    None => 0.0,
                },
                crate::motion::seconds(ui.ctx(), 0.12),
            );
            queue_row(app, ui, index, compact, shift);
            ui.allocate_space(egui::vec2(width, gap));
        });
        if let Some(slot) = move_slot {
            let y = list_top + slot as f32 * (row_height + gap);
            ui.painter().hline(
                ui.max_rect().x_range().shrink(8.0),
                y,
                egui::Stroke::new(2.0, palette.accent),
            );
            if ui.input(|input| input.pointer.button_released(egui::PointerButton::Primary))
                && let Some(track) = egui::DragAndDrop::take_payload::<DragTrack>(ui.ctx())
            {
                match track.from.as_ref() {
                    Some((origin, from)) if origin == "queue" => {
                        let from = *from as usize;
                        let uri = track.items[0].uri();
                        // Playback can advance mid-drag and shift queue
                        // indices; trust the recorded one only if it still
                        // names the dragged song, otherwise find where that
                        // song actually sits now. Not there at all means it
                        // left the queue, so there is nothing left to move.
                        let from = if app.manual_queue.get(from).map(String::as_str) == Some(uri) {
                            Some(from)
                        } else {
                            app.manual_queue.iter().position(|queued| queued == uri)
                        };
                        // A row dropped back on its own edges moves nothing.
                        if let Some(from) = from
                            && slot != from
                            && slot != from + 1
                        {
                            app.actions.push(Action::MoveInQueue { from, to: slot });
                        }
                    }
                    _ => {
                        app.actions.push(Action::InsertInQueue {
                            items: track.items.clone(),
                            position: slot,
                        });
                    }
                }
            }
        }
        ui.add_space(SECTION_GAP);
    }
    // With Playing next empty, the panel holds no drop target at all: every
    // row on it belongs to Next up, which plays from the context and is never
    // rewritten. The player bar's Queue button still takes the drop.
    if queue_len > queued_len {
        theme::text(
            ui,
            gettext(
                app.locale,
                // Translators: Upcoming songs from the current playlist or album, after manually queued songs.
                "Next up",
            ),
            theme::semibold(14.0),
            palette.text,
        );
        ui.add_space(4.0);
        widgets::virtual_rows(ui, queue_len - queued_len, row_height, |ui, index| {
            queue_row(app, ui, queued_len + index, compact, 0.0);
        });
    }
}

fn queue_is_empty(app: &App) -> bool {
    app.queue.get().is_none_or(|queue| queue.queue.is_empty())
}

fn recents_contents(app: &mut App, ui: &mut egui::Ui) {
    let palette = app.palette;
    // Share the rows to avoid borrow issues while drawing. The rows are both
    // histories as one: what was played here, which Spotify is never told
    // about, and what Spotify knows of every other device.
    let items = Arc::clone(&app.recents_view);
    let loading = app.recents.loading;
    let error = app.recents.error.clone();
    let complete = app.recents.complete;
    let loaded_once = app.recents.loaded_once;

    if items.is_empty() {
        if loading {
            widgets::loading_row(ui, &palette, app.locale);
            return;
        }
        if let Some(err) = error {
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                theme::icon(ui, Icon::CircleAlert, 16.0, palette.danger);
                theme::text(ui, &err, theme::regular(13.0), palette.secondary);
                if theme::soft_button(
                    ui,
                    &palette,
                    Some(Icon::Refresh),
                    &gettext(app.locale, "Retry"),
                    false,
                )
                .clicked()
                {
                    app.actions.push(Action::ReloadRecents);
                }
            });
            return;
        }
        if loaded_once {
            widgets::empty_state(
                ui,
                &palette,
                Icon::Clock,
                &gettext(app.locale, "No recent plays"),
                &gettext(app.locale, "Played songs appear here."),
            );
        } else {
            widgets::loading_row(ui, &palette, app.locale);
        }
        return;
    }

    // Show error inline if we have items but also an error on next page.
    if let Some(err) = error {
        ui.horizontal(|ui| {
            theme::icon(ui, Icon::CircleAlert, 14.0, palette.danger);
            theme::text(ui, &err, theme::regular(12.0), palette.secondary);
            if theme::soft_button(
                ui,
                &palette,
                Some(Icon::Refresh),
                &gettext(app.locale, "Retry"),
                false,
            )
            .clicked()
            {
                app.actions.push(Action::LoadMoreRecents);
            }
        });
        ui.add_space(6.0);
    }

    let row_height = theme::COMPACT_ROW_HEIGHT;
    // Build PlayableItems on the fly; virtual_rows needs stable index.
    widgets::virtual_rows(ui, items.len(), row_height, |ui, index| {
        let entry = &items[index];
        // Need owned PlayableItem for track_row; clone track.
        let item = PlayableItem::Track(entry.track.clone());
        let context = RowContext::Uris(Arc::from([entry.track.uri.clone()]));
        widgets::track_row(
            ui,
            app,
            TrackRow {
                index,
                number: None,
                item: &item,
                context: &context,
                show_cover: true,
                show_album: false,
                added_at: entry.played_at.as_deref(),
                added_by: None,
                show_added_by: false,
                show_plays: false,
                compact: true,
                thin: false,
                shift: 0.0,
                picked: false,
                picked_songs: &[],
                picked_positions: &[],
                position: None,
            },
        );
    });

    // Footer: loading more or load more trigger
    if loading {
        ui.add_space(8.0);
        widgets::loading_row(ui, &palette, app.locale);
    } else if !complete {
        ui.add_space(8.0);
        // Auto-load when near end, plus manual button as fallback.
        let can_load = app.recents.can_load_more();
        // Check if scroll is near end (same heuristic as widgets::load_more_when_near_end)
        let clip = ui.clip_rect();
        let cursor = ui.cursor().top();
        if can_load && cursor - clip.bottom() < 900.0 {
            app.actions.push(Action::LoadMoreRecents);
        }
        if theme::soft_button(
            ui,
            &palette,
            Some(Icon::Refresh),
            &gettext(app.locale, "Load more"),
            false,
        )
        .clicked()
        {
            app.actions.push(Action::LoadMoreRecents);
        }
    }
}

/// One row of the queue, numbered and indexed by its place in the whole
/// queue, whichever section it sits in. `shift` parts rows around the slot
/// a dragged row would land in, in the "Playing next" section only.
fn queue_row(app: &mut App, ui: &mut egui::Ui, index: usize, compact: bool, shift: f32) {
    let Some(item) = app
        .queue
        .get()
        .and_then(|queue| queue.queue.get(index))
        .cloned()
    else {
        return;
    };
    widgets::track_row(
        ui,
        app,
        TrackRow {
            index,
            number: Some(index + 1),
            item: &item,
            context: &RowContext::Queue,
            show_cover: true,
            show_album: !compact,
            added_at: None,
            added_by: None,
            show_added_by: false,
            show_plays: false,
            compact,
            thin: false,
            shift,
            picked: false,
            picked_songs: &[],
            picked_positions: &[],
            position: None,
        },
    );
}
