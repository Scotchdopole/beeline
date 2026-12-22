//! The calculator: the answer at the end of the search field and the calculator view.

use std::rc::Rc;
use std::time::Duration;

use beeline_calc::{MAX_INPUT, Value};
use slint::{ModelRc, SharedString, VecModel};

use crate::ui::{CalcEntry, SearchPanel};
use crate::{App, BACK_MS, EXPAND_MS, HEIGHT_MS, layout, text, with_app};

/// Saved calculations kept while Beeline runs (not written to disk).
const HISTORY_LIMIT: usize = 50;

pub struct Calculator {
    /// The calculator view is showing.
    pub open: bool,
    /// The keypad is shown in the calculator view (remembered until Beeline quits).
    pub keypad: bool,
    history: Vec<CalcEntry>,
    /// Result of the calculation typed in the search field.
    pub answer: Option<Value>,
    /// Result of the expression in the calculator view.
    value: Option<Value>,
}

impl Default for Calculator {
    fn default() -> Self {
        Calculator { open: false, keypad: true, history: Vec::new(), answer: None, value: None }
    }
}

impl App {
    /// Shows the answer (or a hint) for a calculation typed in the search field.
    /// Returns `false` when the query is not a calculation, so apps are searched.
    pub(crate) fn answer_query(&self, ui: &SearchPanel, query: &str) -> bool {
        let (answer, hint, value, is_calculation) = match beeline_calc::evaluate(query) {
            Some(Ok(value)) => (format!("= {}", value.display(&self.number_format)), "", Some(value), true),
            Some(Err(error)) => (String::new(), text::calc_error(error).unwrap_or_default(), None, true),
            None => (String::new(), "", None, false),
        };
        self.calc.borrow_mut().answer = value;
        ui.set_answer(answer.into());
        ui.set_hint(hint.into());
        is_calculation
    }

    /// Enter on a calculation: copies its result. Returns `false` if there is none.
    pub(crate) fn copy_answer(&self) -> bool {
        let Some(value) = self.calc.borrow().answer else { return false };
        let copied = self.copy(&value.copy_text(&self.number_format));
        if copied && let Some(ui) = self.ui.upgrade() {
            ui.set_answer(text::COPIED.into());
        }
        true
    }

    pub(crate) fn copy(&self, text: &str) -> bool {
        let copied = self.host.borrow().as_ref().is_some_and(|host| host.copy_text(text));
        self.log(if copied { "copied" } else { "clipboard busy" });
        copied
    }

    /// Tab or the calculator button: expands the panel into the calculator view.
    pub(crate) fn open_calculator(self: &Rc<Self>) {
        let Some(ui) = self.ui.upgrade() else { return };
        if self.calc.borrow().answer.is_none() || self.tour_running() {
            return;
        }
        let expression = ui.get_query();
        let keypad = {
            let mut calc = self.calc.borrow_mut();
            calc.open = true;
            calc.keypad
        };
        ui.set_calc_expression(expression.clone());
        self.calc_evaluate(&expression);
        ui.set_keypad(keypad);
        ui.set_calc_open(true);
        self.log(&format!("calculator opened (keypad: {keypad})"));
        self.set_height(layout::calculator_height(keypad), EXPAND_MS, false);
        focus_later(Field::Calculator, byte_offset(&expression));
    }

    /// Esc or "Back to search": back to the compact panel, keeping the expression.
    pub(crate) fn calc_back(self: &Rc<Self>) {
        let Some(ui) = self.ui.upgrade() else { return };
        let expression = ui.get_calc_expression();
        self.calc.borrow_mut().open = false;
        ui.set_calc_open(false);
        ui.set_query(expression.clone());
        self.update_with(&expression, BACK_MS, true);
        focus_later(Field::Search, byte_offset(&expression));
    }

    pub(crate) fn toggle_keypad(&self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let keypad = {
            let mut calc = self.calc.borrow_mut();
            calc.keypad = !calc.keypad;
            calc.keypad
        };
        self.log(if keypad { "keypad shown" } else { "keypad hidden" });
        ui.set_keypad(keypad);
        self.set_height(layout::calculator_height(keypad), HEIGHT_MS, false);
    }

    /// Re-evaluates the calculator view's expression.
    pub(crate) fn calc_evaluate(&self, expression: &str) {
        let Some(ui) = self.ui.upgrade() else { return };
        let (result, value) = match beeline_calc::evaluate_any(expression) {
            Some(Ok(value)) => (format!("= {}", value.display(&self.number_format)), Some(value)),
            Some(Err(error)) => (text::calc_error(error).unwrap_or("=").to_owned(), None),
            None => ("=".to_owned(), None),
        };
        self.calc.borrow_mut().value = value;
        ui.set_calc_result(result.into());
        ui.set_calc_valid(value.is_some());
        ui.set_calc_copied(false);
    }

    /// Keypad key or History item: replaces the selection (`anchor`..`cursor`,
    /// byte offsets) with `piece`. Returns the new cursor.
    pub(crate) fn calc_insert(&self, piece: &str, anchor: i32, cursor: i32) -> i32 {
        let Some(ui) = self.ui.upgrade() else { return cursor };
        let mut expression = ui.get_calc_expression().to_string();
        let at = |offset: i32| {
            let mut offset = usize::try_from(offset).unwrap_or(0).min(expression.len());
            while !expression.is_char_boundary(offset) {
                offset -= 1;
            }
            offset
        };
        let (a, b) = (at(anchor), at(cursor));
        let (start, end) = (a.min(b), a.max(b));
        let mut edited = expression.clone();
        edited.replace_range(start..end, piece);
        if edited.chars().count() > MAX_INPUT {
            return cursor;
        }
        expression = edited;
        ui.set_calc_expression(expression.as_str().into());
        self.calc_evaluate(&expression);
        byte_offset(&expression[..start + piece.len()])
    }

    /// Enter or "=": saves `expression = result` to History and continues from the
    /// result. Returns the new cursor (end of the expression).
    pub(crate) fn calc_commit(&self) -> i32 {
        let Some(ui) = self.ui.upgrade() else { return 0 };
        let expression = ui.get_calc_expression();
        let Some(value) = self.calc.borrow().value else { return byte_offset(&expression) };
        // A lone number is already its own result: nothing to save.
        if !matches!(beeline_calc::evaluate(&expression), Some(Ok(_))) {
            return byte_offset(&expression);
        }
        let next = value.expression_text(&self.number_format);
        let history = {
            let mut calc = self.calc.borrow_mut();
            calc.history.insert(
                0,
                CalcEntry {
                    expression: expression.trim().into(),
                    result: value.display(&self.number_format).into(),
                    insert: next.as_str().into(),
                },
            );
            calc.history.truncate(HISTORY_LIMIT);
            calc.history.clone()
        };
        ui.set_calc_history(ModelRc::new(VecModel::from(history)));
        ui.set_calc_expression(next.as_str().into());
        self.calc_evaluate(&next);
        byte_offset(&next)
    }

    pub(crate) fn calc_clear(&self) {
        if let Some(ui) = self.ui.upgrade() {
            ui.set_calc_expression(SharedString::new());
        }
        self.calc_evaluate("");
    }

    /// "Copy result".
    pub(crate) fn calc_copy(&self) {
        let Some(value) = self.calc.borrow().value else { return };
        if self.copy(&value.copy_text(&self.number_format))
            && let Some(ui) = self.ui.upgrade()
        {
            ui.set_calc_copied(true);
        }
    }

    /// Back to the compact state when the panel is shown again.
    pub(crate) fn reset_calculator(&self, ui: &SearchPanel) {
        let mut calc = self.calc.borrow_mut();
        calc.open = false;
        calc.answer = None;
        ui.set_calc_open(false);
        ui.set_answer(SharedString::new());
        ui.set_hint(SharedString::new());
    }
}

#[derive(Clone, Copy)]
enum Field {
    Search,
    Calculator,
}

/// Gives a field keyboard focus on the next event-loop turn: Slint ignores focus
/// requests for an item that only just became visible.
fn focus_later(field: Field, cursor: i32) {
    slint::Timer::single_shot(Duration::ZERO, move || {
        with_app(|app| {
            if let Some(ui) = app.ui.upgrade() {
                match field {
                    Field::Search => ui.invoke_focus_search(cursor),
                    Field::Calculator => ui.invoke_focus_calc(cursor),
                }
            }
        });
    });
}

/// Byte length of `text` as Slint's text offsets expect.
fn byte_offset(text: &str) -> i32 {
    i32::try_from(text.len()).unwrap_or(i32::MAX)
}
