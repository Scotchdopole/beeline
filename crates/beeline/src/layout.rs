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

pub const MIN_PANEL_HEIGHT: f32 = FIELD;
pub const MAX_PANEL_HEIGHT: f32 = FIELD + DIVIDER + 2.0 * INSET + 6.0 * ROW + 5.0 * GAP;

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
    }
}
