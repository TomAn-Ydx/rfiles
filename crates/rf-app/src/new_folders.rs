//! "New › Folders from a list…": a box for names, one per line, that makes a folder of each (one name per line, so that
//! a name can have spaces).

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use gpui_kit::*;
use rf_core::rename::RenameError;

use crate::prompt::{Button, Kind};
use crate::t;

/// Why a list of lines makes no folders.
#[derive(Debug, PartialEq)]
pub(crate) enum ListError {
    /// No line has a name in it.
    Empty,
    /// This line (as typed, without its edges) is no folder name.
    Bad(String, RenameError),
}

/// The folder names a text stands for: one per line, a line's edges trimmed, empty lines left out, and a name given twice
/// made once. The first line that is no name stops it, so that nothing is made from a list with a mistake in it. Pure.
pub(crate) fn names_from_text(text: &str) -> Result<Vec<String>, ListError> {
    let mut names: Vec<String> = Vec::new();
    for line in text.lines() {
        let name = line.trim();
        if name.is_empty() {
            continue;
        }
        rf_core::rename::validate(name).map_err(|e| ListError::Bad(name.to_string(), e))?;
        if !names.iter().any(|n| n == name) {
            names.push(name.to_string());
        }
    }
    if names.is_empty() { Err(ListError::Empty) } else { Ok(names) }
}

fn say(e: &ListError) -> String {
    match e {
        ListError::Empty => t!("Type one folder name on each line.").to_string(),
        ListError::Bad(name, why) => format!("{name}: {why}"),
    }
}

/// Opens the dialog for the folder `dir`; `done` is told when the folders are made (the list is read again).
pub(crate) fn show(dir: PathBuf, done: Rc<dyn Fn(&mut App)>, window: &mut Window, cx: &mut App) {
    let shown = rf_core::history::display_name(&dir);
    let create = Button::new(t!("Create"), Kind::Primary, move |text, _, cx| {
        let list = names_from_text(&text.unwrap_or_default()).map_err(|e| say(&e))?;
        make(dir.clone(), list, done.clone(), cx);
        Ok(())
    });
    crate::prompt::show_lines(
        t!("Folders from a list"),
        Some(t!("The folders are made in: {dir}", dir = shown)),
        t!("One name on each line").to_string(),
        vec![create, Button::cancel()],
        window,
        cx,
    );
}

/// Makes the folders in `dir` on a worker (a name already taken gets " (2)", as New folder does), then one Ctrl+Z takes
/// them all away.
fn make(dir: PathBuf, list: Vec<String>, done: Rc<dyn Fn(&mut App)>, cx: &mut App) {
    let made: Arc<Mutex<Vec<PathBuf>>> = Arc::default();
    let (work_made, end_made) = (made.clone(), made);
    crate::status_center::start_with(
        cx,
        t!("New folders").to_string(),
        move |_| {
            for name in &list {
                let path = rf_linux::fileops::new_folder_named(&dir, name)?;
                work_made.lock().unwrap().push(path);
            }
            Ok(true)
        },
        Some(Box::new(move |_, cx| {
            let paths = std::mem::take(&mut *end_made.lock().unwrap());
            if !paths.is_empty() {
                crate::undo::push(crate::undo::UndoOp::CreatedAll { paths });
            }
            done(cx);
        })),
    );
}

#[cfg(test)]
mod tests {
    use super::{ListError, names_from_text};
    use rf_core::rename::RenameError;

    /// One name per line, so a name may have spaces; the edges of a line and empty lines are no part of a name.
    #[test]
    fn each_line_is_a_name_with_its_spaces_and_without_its_edges() {
        assert_eq!(names_from_text("Photos 2026\n  Tax papers  \r\n\n\nReceipts\n"), Ok(vec!["Photos 2026".into(), "Tax papers".into(), "Receipts".into()]));
        assert_eq!(names_from_text("one"), Ok(vec!["one".into()]));
    }

    /// A name given twice is made once; another case is another folder on Linux.
    #[test]
    fn a_name_given_twice_is_made_once() {
        assert_eq!(names_from_text("Music\nMusic\nmusic\nVideos"), Ok(vec!["Music".into(), "music".into(), "Videos".into()]));
    }

    /// Nothing is made from a list with a name that is refused; the answer names the line.
    #[test]
    fn a_list_with_a_bad_name_makes_nothing() {
        assert_eq!(names_from_text("fine\na/b\nalso fine"), Err(ListError::Bad("a/b".into(), RenameError::InvalidChars)));
    }

    #[test]
    fn a_list_without_a_name_is_empty() {
        assert_eq!(names_from_text(""), Err(ListError::Empty));
        assert_eq!(names_from_text("  \n\t\n"), Err(ListError::Empty));
    }
}
