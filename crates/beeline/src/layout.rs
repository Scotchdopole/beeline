//! Panel heights in logical pixels. Must agree with the layout in `ui/app.slint`
//! and the tokens in `ui/tokens.slint`.

pub const MAX_RESULTS: usize = 6;

const FIELD: f32 = 64.0;
const DIVIDER: f32 = 1.0;
const INSET: f32 = 8.0;
const ROW: f32 = 48.0;
const GAP: f32 = 2.0;
const MESSAGE: f32 = 54.0;
const NOTICE: f32 = 72.0;
/// The conversion row: rate line, source line and Swap.
const CONVERSION: f32 = 64.0;

pub const MIN_PANEL_HEIGHT: f32 = FIELD;
pub const MAX_PANEL_HEIGHT: f32 = FIELD + DIVIDER + 2.0 * INSET + 6.0 * ROW + 5.0 * GAP;

/// Height with the conversion row under the search field.
pub const fn conversion_height() -> f32 {
    FIELD + DIVIDER + CONVERSION
}

/// Height with the speed test under the search field.
pub const fn speed_height() -> f32 {
    FIELD + DIVIDER + 132.0
}

/// The running timers under the search field, with their divider.
pub const TIMER_STRIP: f32 = DIVIDER + 36.0;

/// What is playing, under the empty search field, with its divider.
pub const MEDIA_STRIP: f32 = DIVIDER + 44.0;
/// The same after a click on the song: a bigger cover and the timeline.
pub const MEDIA_OPEN: f32 = DIVIDER + 120.0;

/// The tour's caption at the bottom of the panel.
pub const TOUR_CAPTION: f32 = 84.0;
/// The tour's first step: the search field and the keys that open Beeline.
pub const TOUR_KEYS: f32 = FIELD + DIVIDER + 120.0;

/// The tour's step about the mixer: the search field and the bars.
pub const TOUR_MIXER: f32 = FIELD + DIVIDER + 284.0;

/// The songs after the opened one, from Spotify: a line with buttons, then up to three rows.
pub const fn up_next_height(songs: usize) -> f32 {
    let rows = if songs > 0 { songs as f32 * ROW + (songs - 1) as f32 * GAP + INSET } else { 0.0 };
    DIVIDER + 44.0 + rows
}

// Settings view: header, eight rows in the list inset, footer. Low enough for a
// 1366 × 768 screen at 125 %.
const SETTING_ROW: f32 = 40.0;
const SETTINGS_FOOTER: f32 = 40.0;

pub const fn settings_height() -> f32 {
    56.0 + DIVIDER + 2.0 * INSET + 8.0 * SETTING_ROW + 7.0 * GAP + DIVIDER + SETTINGS_FOOTER
}

// Mixer view.
const MIXER_BODY: f32 = 288.0;
const MIXER_FOOTER: f32 = 44.0;

pub const fn mixer_height() -> f32 {
    56.0 + DIVIDER + MIXER_BODY + DIVIDER + MIXER_FOOTER
}

/// Room for the apps' bars, right of the bar of the whole PC.
const MIXER_ROOM: f32 = 536.0;

/// Width of one app's column. More than five are a little narrower: the sixth is cut off at
/// the edge, which shows that there are more.
pub const fn mixer_column(apps: usize) -> f32 {
    if apps > 5 { 98.0 } else { MIXER_ROOM / 5.0 }
}

/// How far the apps' bars are moved to the left, so that the app at `position` is in full view.
/// `None`: the whole PC, which always is.
pub fn mixer_offset(offset: f32, position: Option<usize>, apps: usize) -> f32 {
    let column = mixer_column(apps);
    let furthest = (apps as f32 * column - MIXER_ROOM).max(0.0);
    let offset = position.map_or(offset, |position| {
        let left = position as f32 * column;
        offset.min(left).max(left + column - MIXER_ROOM)
    });
    offset.clamp(0.0, furthest)
}

// Spotify view.
pub const SHELF_COLUMNS: usize = 5;
/// A cover with its name and number of songs, and the gap below.
const CARD: f32 = 155.0;
const CARD_GAP: f32 = 12.0;

/// The three steps that connect Spotify, with a line for what goes wrong.
pub const fn spotify_setup_height() -> f32 {
    56.0 + DIVIDER + 2.0 * INSET + 3.0 * 56.0 + 2.0 * GAP + DIVIDER + MIXER_FOOTER
}

/// The playlists: one row of covers, or two at a time.
pub const fn shelf_height(playlists: usize) -> f32 {
    let body = if playlists > SHELF_COLUMNS { 2.0 * CARD + CARD_GAP } else { CARD };
    56.0 + DIVIDER + 16.0 + body + INSET + DIVIDER + MIXER_FOOTER
}

/// The first row of covers shown. `selected`: the cover that has to be in view.
pub fn shelf_row(first: usize, selected: Option<usize>, playlists: usize) -> usize {
    let rows = playlists.div_ceil(SHELF_COLUMNS);
    let first = selected.map_or(first, |selected| {
        let row = selected / SHELF_COLUMNS;
        first.min(row).max(row.saturating_sub(1))
    });
    first.min(rows.saturating_sub(2))
}

// Calculator view.
const CALC_HEADER: f32 = 56.0;
const CALC_PADDING: f32 = 20.0;
const CALC_GAP: f32 = 14.0;
const EXPRESSION: f32 = 32.0;
const RESULT: f32 = 64.0;
const KEY: f32 = 46.0;
const KEY_GAP: f32 = 6.0;

/// Height of the calculator view, with or without the keypad.
pub const fn calculator_height(keypad: bool) -> f32 {
    let body = 2.0 * CALC_PADDING + EXPRESSION + CALC_GAP + RESULT;
    let keys = if keypad { CALC_GAP + 4.0 * KEY + 3.0 * KEY_GAP } else { 0.0 };
    CALC_HEADER + DIVIDER + body + keys
}

/// The windows are sized for the tallest panel: the settings.
pub const WINDOW_MAX_HEIGHT: f32 = settings_height();

/// Height for `rows` results, plus the one-line no-match `message` (only when
/// there are no rows) or the two-line launch-failure `notice` under the rows.
pub fn panel_height(rows: usize, message: bool, notice: bool) -> f32 {
    let mut height = FIELD;
    if rows > 0 {
        let n = rows.min(MAX_RESULTS) as f32;
        height += DIVIDER + 2.0 * INSET + n * ROW + (n - 1.0) * GAP;
    } else if message {
        height += DIVIDER + MESSAGE;
    }
    if notice {
        height += NOTICE;
    }
    height.min(MAX_PANEL_HEIGHT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heights_match_the_layout() {
        assert_eq!(panel_height(0, false, false), 64.0);
        assert_eq!(panel_height(0, true, false), 119.0);
        assert_eq!(panel_height(1, false, false), 129.0);
        assert_eq!(panel_height(1, false, true), 201.0);
        assert_eq!(panel_height(6, false, false), MAX_PANEL_HEIGHT);
        assert_eq!(panel_height(9, false, false), MAX_PANEL_HEIGHT);
        assert_eq!(MAX_PANEL_HEIGHT, 379.0);
        const { assert!(MAX_PANEL_HEIGHT + TIMER_STRIP <= WINDOW_MAX_HEIGHT) };
        assert_eq!(calculator_height(false), 207.0);
        assert_eq!(calculator_height(true), 423.0);
        const { assert!(calculator_height(true) <= WINDOW_MAX_HEIGHT) };
        assert_eq!(WINDOW_MAX_HEIGHT, 448.0);
        assert_eq!(conversion_height(), 129.0);
        assert_eq!(speed_height(), 197.0);
        assert_eq!(settings_height(), 448.0);
        assert_eq!(up_next_height(0), 45.0);
        assert_eq!(up_next_height(3), 201.0);
        const { assert!(FIELD + TIMER_STRIP + MEDIA_OPEN + up_next_height(3) <= WINDOW_MAX_HEIGHT) };
        assert_eq!(spotify_setup_height(), 290.0);
        assert_eq!(shelf_height(5), 281.0);
        assert_eq!(shelf_height(6), 448.0);
        const { assert!(shelf_height(20) <= WINDOW_MAX_HEIGHT) };
        const { assert!(TOUR_MIXER + TOUR_CAPTION <= WINDOW_MAX_HEIGHT) };
        assert_eq!(mixer_height(), 390.0);
        const { assert!(mixer_height() <= WINDOW_MAX_HEIGHT) };
    }

    #[test]
    fn the_chosen_cover_is_always_in_view() {
        assert_eq!(shelf_row(0, Some(7), 20), 0, "two rows are in view");
        assert_eq!(shelf_row(0, Some(12), 20), 1);
        assert_eq!(shelf_row(0, Some(19), 20), 2, "the last two rows");
        assert_eq!(shelf_row(2, Some(3), 20), 0);
        assert_eq!(shelf_row(9, None, 20), 2, "scrolled past the end");
        assert_eq!(shelf_row(3, None, 4), 0);
        assert_eq!(shelf_row(0, Some(0), 0), 0);
    }

    #[test]
    fn the_chosen_bar_is_always_in_full_view() {
        assert_eq!(mixer_offset(0.0, Some(4), 5), 0.0, "five fit");
        assert_eq!(mixer_offset(0.0, Some(4), 8), 0.0);
        assert_eq!(mixer_offset(0.0, Some(5), 8), 52.0);
        assert_eq!(mixer_offset(0.0, Some(7), 8), 248.0, "the last one ends at the edge");
        assert_eq!(mixer_offset(248.0, Some(6), 8), 248.0, "no movement without need");
        assert_eq!(mixer_offset(248.0, Some(0), 8), 0.0);
        assert_eq!(mixer_offset(248.0, Some(2), 3), 0.0, "others were closed");
        assert_eq!(mixer_offset(248.0, None, 8), 248.0);
        assert_eq!(mixer_offset(-30.0, None, 8), 0.0, "dragged past the first");
        assert_eq!(mixer_offset(400.0, None, 8), 248.0, "dragged past the last");
        assert_eq!(mixer_offset(248.0, None, 2), 0.0, "the chosen one and others were closed");
    }
}
