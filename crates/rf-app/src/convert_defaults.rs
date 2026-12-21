//! The conversion dialogs' own defaults. A dialog's last row, "Remember these settings", keeps what was chosen in its other rows
//! for that format: the next dialog of that format opens with them, and a plain click on the format in the Convert menu converts
//! with them too. Answering "No" in a dialog that had kept rows forgets them.
//!
//! Ported from upstream rustyfiles' `convert_defaults` (a check box there; rfiles' dialogs have option rows, so it is a row).
//! What is kept is the rows' places (`Vec<usize>`), keyed by family and format ("picture:JPEG"): the dialogs already turn those
//! into options, so a plain click turns the kept ones the same way.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::*;

/// The kept rows of `key`, when there are `n` of them (a dialog whose rows changed since does not get stale ones).
pub fn rows(cx: &App, key: &str, n: usize) -> Option<Vec<usize>> {
    kept(&cx.global::<crate::settings::Settings>().convert_defaults, key, n)
}

fn kept(map: &std::collections::BTreeMap<String, Vec<usize>>, key: &str, n: usize) -> Option<Vec<usize>> {
    map.get(key).filter(|v| v.len() == n).cloned()
}

/// A dialog's defaults in one call: the cells set from the kept rows, and the "Remember these settings" row (on when
/// something is kept) with its cell. `cells` are every row the options are made from, shown or not, so the count is the
/// same each time.
pub fn prepare(cx: &App, key: &str, cells: &[&Rc<Cell<usize>>]) -> (crate::prompt::Choice, Rc<Cell<usize>>) {
    let kept = rows(cx, key, cells.len());
    if let Some(v) = &kept {
        for (c, i) in cells.iter().zip(v) {
            c.set(*i);
        }
    }
    let remember = Rc::new(Cell::new(usize::from(kept.is_some())));
    let row = crate::prompt::Choice {
        label: crate::t!("Remember these settings (also for a plain click)").into(),
        options: vec![crate::t!("No").into(), crate::t!("Yes").into()],
        selected: remember.clone(),
        on_change: None,
    };
    (row, remember)
}

/// After the dialog's Convert: keeps the rows as the defaults of `key` when "Remember" is on, else forgets any kept ones.
pub fn finish(cx: &mut App, key: &str, remember: &Rc<Cell<usize>>, cells: &[&Rc<Cell<usize>>]) {
    let v: Vec<usize> = cells.iter().map(|c| c.get()).collect();
    let on = remember.get() == 1;
    let map = &cx.global::<crate::settings::Settings>().convert_defaults;
    if (on && map.get(key) == Some(&v)) || (!on && !map.contains_key(key)) {
        return;
    }
    let key = key.to_string();
    crate::settings::update(cx, move |s| {
        if on {
            s.convert_defaults.insert(key, v);
        } else {
            s.convert_defaults.remove(&key);
        }
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn kept_rows_of_another_shape_are_not_used() {
        let mut map = std::collections::BTreeMap::new();
        map.insert("picture:JPEG".to_string(), vec![2, 1, 0, 0]);
        assert_eq!(super::kept(&map, "picture:JPEG", 4), Some(vec![2, 1, 0, 0]));
        assert_eq!(super::kept(&map, "picture:JPEG", 3), None, "a dialog whose rows changed gets the usual ones");
        assert_eq!(super::kept(&map, "picture:PNG", 4), None);
    }
}
