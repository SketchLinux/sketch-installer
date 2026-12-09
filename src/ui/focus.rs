//! Tab and Shift+Tab move between the text fields of a sheet, in reading
//! order (the order of the widget tree), wrapping at the ends.
//!
//! Only widgets that carry the [`FIELD`] id take part. Every text field of the
//! sheets is made with it (`style::input`, the WireGuard editor); a field that
//! is not shown is not in the widget tree, and a field that cannot be typed in
//! must be made without the id, so Tab passes over both.

use iced::Rectangle;
use iced::Task;
use iced::advanced::widget::operation::{Focusable, Outcome};
use iced::advanced::widget::{self, Id, Operation};

/// The id of every text field Tab moves between.
pub const FIELD: &str = "sketch-installer-field";

pub fn field_id() -> Id {
    Id::new(FIELD)
}

/// Moves the focus to the next field (`forward`) or the previous one.
pub fn tab<M: Send + 'static>(forward: bool) -> Task<M> {
    widget::operate(Scan {
        forward,
        fields: Vec::new(),
        focused: None,
    })
    .discard()
}

/// Which focusable widget gets the focus: `fields[i]` says whether widget `i`
/// (in tree order) is a field, `focused` is the widget that has the focus now.
/// `None` when the screen has no field.
pub fn target(fields: &[bool], focused: Option<usize>, forward: bool) -> Option<usize> {
    let mut order = fields
        .iter()
        .enumerate()
        .filter(|(_, f)| **f)
        .map(|(i, _)| i);
    let first = order.clone().next()?;
    let last = order.clone().next_back()?;
    Some(match (focused, forward) {
        (None, true) => first,
        (None, false) => last,
        (Some(f), true) => order.find(|&i| i > f).unwrap_or(first),
        (Some(f), false) => order.rev().find(|&i| i < f).unwrap_or(last),
    })
}

/// First pass: which widgets are fields, and which one has the focus.
struct Scan {
    forward: bool,
    fields: Vec<bool>,
    focused: Option<usize>,
}

impl Operation for Scan {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }

    fn focusable(&mut self, id: Option<&Id>, _: Rectangle, state: &mut dyn Focusable) {
        if state.is_focused() && self.focused.is_none() {
            self.focused = Some(self.fields.len());
        }
        self.fields.push(id.is_some_and(|i| *i == field_id()));
    }

    fn finish(&self) -> Outcome<()> {
        match target(&self.fields, self.focused, self.forward) {
            Some(target) => Outcome::Chain(Box::new(Apply { target, at: 0 })),
            None => Outcome::None,
        }
    }
}

/// Second pass: focus the target, unfocus everything else.
struct Apply {
    target: usize,
    at: usize,
}

impl Operation for Apply {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }

    fn focusable(&mut self, _: Option<&Id>, _: Rectangle, state: &mut dyn Focusable) {
        if self.at == self.target {
            state.focus();
        } else if state.is_focused() {
            state.unfocus();
        }
        self.at += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Field {
        focused: bool,
    }

    impl Focusable for Field {
        fn is_focused(&self) -> bool {
            self.focused
        }
        fn focus(&mut self) {
            self.focused = true;
        }
        fn unfocus(&mut self) {
            self.focused = false;
        }
    }

    /// Runs one Tab over widgets given as (is a field, has the focus).
    fn press(widgets: &mut [(Option<Id>, Field)], forward: bool) {
        let mut scan = Scan {
            forward,
            fields: Vec::new(),
            focused: None,
        };
        for (id, w) in widgets.iter_mut() {
            scan.focusable(id.as_ref(), Rectangle::default(), w);
        }
        if let Outcome::Chain(mut next) = scan.finish() {
            for (id, w) in widgets.iter_mut() {
                next.focusable(id.as_ref(), Rectangle::default(), w);
            }
        }
    }

    fn focused(widgets: &[(Option<Id>, Field)]) -> Vec<usize> {
        widgets
            .iter()
            .enumerate()
            .filter(|(_, (_, w))| w.focused)
            .map(|(i, _)| i)
            .collect()
    }

    #[test]
    fn target_moves_in_order_and_wraps() {
        let f = [true, false, true, true];
        assert_eq!(target(&f, None, true), Some(0));
        assert_eq!(target(&f, None, false), Some(3));
        assert_eq!(target(&f, Some(0), true), Some(2));
        assert_eq!(target(&f, Some(2), true), Some(3));
        assert_eq!(target(&f, Some(3), true), Some(0));
        assert_eq!(target(&f, Some(3), false), Some(2));
        assert_eq!(target(&f, Some(2), false), Some(0));
        assert_eq!(target(&f, Some(0), false), Some(3));
        // From a widget that is not a field: the next field after it.
        assert_eq!(target(&f, Some(1), true), Some(2));
        assert_eq!(target(&f, Some(1), false), Some(0));
        assert_eq!(target(&[false, false], None, true), None);
        assert_eq!(target(&[], Some(0), false), None);
    }

    #[test]
    fn tab_skips_widgets_without_the_field_id() {
        let field = || (Some(field_id()), Field { focused: false });
        let other = || (None, Field { focused: false });
        let mut w = vec![
            field(),
            other(),
            field(),
            (Some(Id::new("x")), Field { focused: false }),
        ];
        press(&mut w, true);
        assert_eq!(focused(&w), vec![0]);
        press(&mut w, true);
        assert_eq!(focused(&w), vec![2]);
        press(&mut w, true);
        assert_eq!(focused(&w), vec![0]);
        press(&mut w, false);
        assert_eq!(focused(&w), vec![2]);
        let mut none = vec![other(), other()];
        press(&mut none, true);
        assert!(focused(&none).is_empty());
    }
}
