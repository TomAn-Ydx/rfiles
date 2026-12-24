//! The command bar (the button row above the file list) as something the user configures: one
//! ordered list of button ids with at most one spacer — everything before the spacer is
//! left-aligned, everything after it right-aligned — plus a palette of hidden buttons.
//! The bar itself (workspace.rs) renders from the list; Settings → Toolbars previews it and
//! edits it by drag and drop.

use gpui_kit::assets::IconName as L;
use gpui_kit::component::theme::ActiveTheme as _;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::{InteractiveElement as _, StatefulInteractiveElement as _};
use gpui_kit::*;

use crate::settings::Settings;
use crate::theme::{self, Palette};

/// The item that is not a button: the alignment boundary. The bar holds at most one.
pub const SPACER: &str = "#spacer";
/// The other item that is not a button: the vertical rule on the bar, placeable anywhere.
pub const SEP: &str = "#sep";

/// The places the editor moves items between: the command bar, the status bar, the address bar
/// and the palette.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Zone {
    Bar,
    Status,
    Addr,
    Basket,
}

/// One button of the command bar.
pub struct Spec {
    /// The stable id: what settings store and the editor drags around.
    pub id: &'static str,
    pub icon: L,
    /// The button's popup text; the palette labels buttons with it.
    pub tip: &'static str,
    /// Dropdown buttons show a label beside the icon ("New").
    pub label: Option<&'static str>,
    /// What the button does, in one line: the Toolbars page explains the chips with it.
    pub desc: &'static str,
}

/// Every button this build knows, in the bar's default order.
pub const BUTTONS: &[Spec] = &[
    Spec { id: "new", icon: L::CirclePlus, tip: "New item", label: Some("New"), desc: "Creates a new file or folder in the current folder." },
    Spec { id: "cut", icon: L::Scissors, tip: "Cut  (Ctrl+X)", label: None, desc: "Marks the selection to be moved; paste it somewhere else to move it." },
    Spec { id: "copy", icon: L::Copy, tip: "Copy  (Ctrl+C)", label: None, desc: "Marks the selection to be copied; paste it somewhere else to copy it." },
    Spec { id: "paste", icon: L::ClipboardPaste, tip: "Paste  (Ctrl+V)", label: None, desc: "Puts the cut or copied items into this folder." },
    Spec { id: "rename", icon: L::TextCursorInput, tip: "Rename  (F2)", label: None, desc: "Renames the selected item; type the new name and press Enter." },
    Spec { id: "delete", icon: L::Trash, tip: "Delete  (Del)", label: None, desc: "Moves the selected items to the trash." },
    Spec { id: "props", icon: L::Wrench, tip: "Properties  (Alt+Enter)", label: None, desc: "Shows properties and permissions of the selection." },
    Spec { id: "expand", icon: L::FolderTree, tip: "Expandable folders", label: None, desc: "Expands the folder tree so subfolders show their contents." },
    Spec { id: "filter", icon: L::ListFilter, tip: "Filter", label: None, desc: "Filters the list by name, size, date or type." },
    Spec { id: "sort", icon: L::ArrowUpDown, tip: "Sort and group", label: None, desc: "Chooses the sort order and grouping of the list." },
    Spec { id: "layout", icon: L::LayoutGrid, tip: "Layout", label: None, desc: "Switches the view: list, details, tiles or icons." },
    Spec { id: "preview", icon: L::PanelRight, tip: "Preview pane  (Alt+P)", label: None, desc: "Shows or hides the preview pane on the side." },
    Spec { id: "dual", icon: L::Columns2, tip: "Dual pane  (Ctrl+Shift+D)", label: None, desc: "Opens a second pane to copy or move files side by side." },
];

/// The status bar's buttons (Settings → Toolbars → Status Bar). All of them are right-aligned;
/// the terminal is the placeholder while the set grows.
pub const STATUS_BUTTONS: &[Spec] = &[Spec { id: "terminal", icon: L::SquareTerminal, tip: "Open terminal", label: None, desc: "Opens a terminal in the current folder." }];

pub fn spec(id: &str) -> Option<&'static Spec> {
    BUTTONS.iter().find(|b| b.id == id)
}

pub fn status_spec(id: &str) -> Option<&'static Spec> {
    STATUS_BUTTONS.iter().find(|b| b.id == id)
}

/// The commands that belong to no one bar by default: the command palette toggle and the two
/// dual-pane toggles. They start hidden in the shared palette and can be dragged onto any bar.
pub const COMMON_BUTTONS: &[Spec] = &[
    Spec { id: "palette", icon: L::SquareChevronRight, tip: "Command palette  (Ctrl+Shift+P)", label: None, desc: "Opens the command palette; run any command by typing its name." },
    Spec { id: "hidden", icon: L::Eye, tip: "Show/hide hidden items  (Ctrl+H)", label: None, desc: "Shows or hides hidden files and folders." },
    Spec { id: "swap", icon: L::ArrowLeftRight, tip: "Swap panes", label: None, desc: "Swaps what the two panes show." },
];

pub fn common_spec(id: &str) -> Option<&'static Spec> {
    COMMON_BUTTONS.iter().find(|b| b.id == id)
}

/// The address bar's navigation buttons: real buttons like any other — dragged around, dropped
/// onto any bar — with the tab's history and folder actions behind them.
pub const NAV_BUTTONS: &[Spec] = &[
    Spec { id: "back", icon: L::ArrowLeft, tip: "Back  (Alt+←)", label: None, desc: "Goes to the previous folder of this tab." },
    Spec { id: "forward", icon: L::ArrowRight, tip: "Forward  (Alt+→)", label: None, desc: "Goes to the next folder of this tab." },
    Spec { id: "up", icon: L::ArrowUp, tip: "Up one level  (Alt+↑)", label: None, desc: "Goes one folder up." },
    Spec { id: "refresh", icon: L::RotateCw, tip: "Refresh  (F5)", label: None, desc: "Loads the current folder again." },
];

pub fn nav_spec(id: &str) -> Option<&'static Spec> {
    NAV_BUTTONS.iter().find(|b| b.id == id)
}

/// The address bar's default: its navigation buttons, then the field — the spacer's place.
pub fn default_addr() -> Vec<String> {
    ["back", "forward", "up", "refresh", SPACER].iter().map(|s| s.to_string()).collect()
}

/// The palette's default: the common commands start hidden, waiting to be dragged onto a bar.
pub fn common_basket() -> Vec<String> {
    COMMON_BUTTONS.iter().map(|b| b.id.to_string()).collect()
}

/// Any registry: what the drag ghosts and previews look up, and what the bars and the palette
/// accept — the command bar's, the status bar's and the common commands.
pub fn any_spec(id: &str) -> Option<&'static Spec> {
    spec(id).or_else(|| status_spec(id)).or_else(|| common_spec(id)).or_else(|| nav_spec(id))
}

pub fn is_spacer(item: &str) -> bool {
    item == SPACER
}

pub fn is_sep(item: &str) -> bool {
    item == SEP
}

/// The bar's default order: the item commands on the left, the view commands on the right,
/// the spacer between them; the rules group New off and the panes off.
pub fn default_bar() -> Vec<String> {
    ["new", SEP, "cut", "copy", "paste", "rename", "delete", "props", SPACER, "expand", "filter", "sort", "layout", SEP, "preview", "dual"]
        .iter()
        .map(|s| s.to_string())
        .collect()
}

/// A saved list cleaned and completed: ids this build does not know are dropped, each button
/// kept once, the spacer at most once, and buttons the saved list never saw (a newer build added
/// them) appended at the end — unless the palette already holds them (hidden, not missing) or
/// the other bar holds them (moved across, not missing).
pub fn merge_saved(saved: Option<&[String]>, defaults: &[String], basket: &[String], others: &[&[String]]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for item in saved.unwrap_or(defaults) {
        // any button of the shared universe, not only the bar's own: a status-bar button
        // moved across stays on the bar, a common command survives the round trip
        let known = is_spacer(item) || is_sep(item) || any_spec(item).is_some();
        // rules may stand more than once; buttons and the spacer only once
        if !known || (!is_sep(item) && out.iter().any(|x| x == item)) {
            continue;
        }
        // the spacer is used only once: a second one in a saved list is dropped
        if is_spacer(item) && out.iter().any(|x| is_spacer(x)) {
            continue;
        }
        out.push(item.clone());
    }
    for d in defaults {
        // rules and the spacer are not "missing": the user may have put them away on purpose
        if is_spacer(d) || is_sep(d) || basket.iter().any(|b| b == d) || others.iter().any(|o| o.iter().any(|x| x == d)) || out.iter().any(|x| x == d) {
            continue;
        }
        out.push(d.clone());
    }
    out
}

/// The bar's two groups: everything before the first spacer is left-aligned, everything after
/// it right-aligned; without a spacer the whole bar is left-aligned.
pub fn split(items: &[String]) -> (Vec<String>, Vec<String>) {
    match items.iter().position(|x| is_spacer(x)) {
        None => (items.to_vec(), Vec::new()),
        Some(ix) => (items[..ix].to_vec(), items[ix + 1..].to_vec()),
    }
}

/// Removes `item` from `list`, returning where it stood.
pub fn take(list: &mut Vec<String>, item: &str) -> Option<usize> {
    let ix = list.iter().position(|x| x == item)?;
    list.remove(ix);
    Some(ix)
}

/// Puts `item` into `list` at `at` (clamped to the end).
pub fn insert_at(list: &mut Vec<String>, item: &str, at: usize) {
    list.insert(at.min(list.len()), item.to_string());
}

/// One drag-and-drop move of the Settings → Toolbars editor: take `item` out of `from` and put
/// it into `to` at `at`. A button lives in exactly one of the places, so all three bars are
/// materialised against each other and against the palette first. The spacer and the separator
/// chips are inexhaustible and belong to the command bar: dropping one on the palette removes it
/// from the bar without storing it, and dropping a spacer on the bar retires the old one.
pub fn apply_move(s: &mut Settings, item: &str, from: Zone, to: Zone, at: usize) {
    let ok_to = match to {
        Zone::Bar => any_spec(item).is_some() || is_sep(item) || is_spacer(item),
        Zone::Status => any_spec(item).is_some() || is_sep(item),
        // the address bar takes any command, but no rules and no spacer
        Zone::Addr => any_spec(item).is_some(),
        Zone::Basket => true,
    };
    if !ok_to {
        return;
    }
    s.commandbar_basket.retain(|x| any_spec(x).is_some());
    let db = default_bar();
    let bar0 = s.commandbar.take().unwrap_or_else(|| db.clone());
    let st0 = s.statusbar.take().unwrap_or_else(status_default);
    let ad0 = s.addrbar.take().unwrap_or_default();
    let mut bar = merge_saved(Some(&bar0), &db, &s.commandbar_basket, &[&st0, &ad0]);
    let mut status = merge_status(Some(&st0), &s.commandbar_basket, &[&bar0, &ad0]);
    let mut addr = merge_saved(Some(&ad0), &[], &s.commandbar_basket, &[&bar0, &st0]);
    let mut b: Vec<String> = s.commandbar_basket.iter().filter(|x| any_spec(x).is_some()).cloned().collect();
    let mut at = at;
    if let Some(was) = match from {
        Zone::Bar => take(&mut bar, item),
        Zone::Status => take(&mut status, item),
        Zone::Addr => take(&mut addr, item),
        Zone::Basket => take(&mut b, item),
    } {
        // within one list the removal shifts what stands after the hole
        if from == to && was < at {
            at -= 1;
        }
    }
    match to {
        Zone::Bar => {
            // the spacer is used only once: retiring the old one may shift the drop position
            if is_spacer(item) {
                if let Some(old) = bar.iter().position(|x| is_spacer(x)) {
                    if old < at {
                        at -= 1;
                    }
                    bar.remove(old);
                }
            }
            insert_at(&mut bar, item, at);
        }
        Zone::Status => insert_at(&mut status, item, at),
        Zone::Addr => insert_at(&mut addr, item, at),
        // the chips stay: a separator or spacer put away is gone from the bar, not stored
        Zone::Basket if is_sep(item) || is_spacer(item) => {}
        Zone::Basket => insert_at(&mut b, item, at),
    }
    s.commandbar = Some(bar);
    s.statusbar = Some(status);
    s.addrbar = Some(addr);
    s.commandbar_basket = b;
}

/// The status bar's default: the terminal placeholder button.
pub fn status_default() -> Vec<String> {
    ["terminal"].iter().map(|s| s.to_string()).collect()
}

/// The status bar's list cleaned and completed: it accepts any button (the command bar's too,
/// moved across), keeps each once, and does not add the terminal back when the palette or the
/// command bar holds it.
pub fn merge_status(saved: Option<&[String]>, basket: &[String], others: &[&[String]]) -> Vec<String> {
    let defaults = status_default();
    let mut out: Vec<String> = Vec::new();
    for item in saved.unwrap_or(&defaults) {
        let known = any_spec(item).is_some() || is_sep(item);
        // rules may stand more than once; buttons only once
        if !known || (!is_sep(item) && out.iter().any(|x| x == item)) {
            continue;
        }
        out.push(item.clone());
    }
    for d in &defaults {
        if !basket.iter().any(|b| b == d) && !others.iter().any(|o| o.iter().any(|x| x == d)) && !out.iter().any(|x| x == d) {
            out.push(d.clone());
        }
    }
    out
}

/// The vertical rule as the bar draws it.
pub fn sep(p: &Palette) -> Div {
    div().w(px(1.)).h(px(20.)).mx_1().bg(p.divider)
}

/// The explanation the Toolbars tooltips show for an item: its name over what it does, for
/// buttons, the rule and the spacer alike.
pub fn help(item: &str) -> (&'static str, &'static str) {
    if is_spacer(item) {
        ("Spacer", "Pushes the buttons that follow it to the far side of the bar.")
    } else if is_sep(item) {
        ("Rule", "A thin vertical line that groups the buttons around it.")
    } else {
        match any_spec(item) {
            Some(b) => (b.tip, b.desc),
            None => ("", ""),
        }
    }
}

/// The tooltip over a chip or a palette row: the name in bold over the explanation. The
/// element it hangs on needs an id — gpui keeps the hover state, and with it the tooltip, in
/// the element's state, which only ided elements have.
pub fn tip_tooltip(name: &'static str, desc: &'static str) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    move |w, cx| {
        gpui_kit::component::tooltip::Tooltip::element(move |_w, cx| {
            v_flex()
                .max_w(px(300.))
                .gap_0p5()
                .child(div().font_weight(FontWeight::SEMIBOLD).child(crate::i18n::t(name)))
                .child(div().text_xs().text_color(cx.theme().muted_foreground).child(crate::i18n::t(desc)))
        })
        .build(w, cx)
    }
}

/// One item as the settings preview draws it: the bar's own geometry and neutral colours —
/// a picture of the bar, not a live one. (The palette under it names the buttons.) Hovering a
/// chip explains it: its name over what it does.
pub fn preview_item(item: &str, p: &Palette) -> AnyElement {
    let (name, desc) = help(item);
    if name.is_empty() {
        return div().into_any_element();
    }
    let body: Div = if is_spacer(item) {
        h_flex()
            .h(px(32.))
            .px_1()
            .items_center()
            .justify_center()
            .rounded(theme::RADIUS_SM)
            .child(Icon::new(L::GripHorizontal).size(px(14.)).text_color(p.text_tertiary))
    } else if is_sep(item) {
        sep(p)
    } else {
        let b = any_spec(item).unwrap();
        let icon = Icon::new(b.icon).size(px(16.)).flex_shrink_0();
        if b.label.is_some() || matches!(b.id, "sort" | "layout") {
            h_flex()
                .h(px(32.))
                .px_2()
                .gap_1()
                .items_center()
                .rounded(theme::RADIUS_SM)
                .child(icon)
                .children(b.label.map(|l| div().text_sm().child(crate::i18n::t(l))))
                .child(Icon::new(L::ChevronDown).size(px(12.)).text_color(p.text_secondary))
        } else {
            h_flex().h(px(32.)).w(px(36.)).items_center().justify_center().rounded(theme::RADIUS_SM).child(icon)
        }
    };
    // the tooltip needs the chip to carry an element id: gpui keeps the hover state (and with
    // it the tooltip) in the element's state, which only exists for ided elements. The id is
    // the item's own, so it stands once per page — every button lives on one bar only.
    body.id(format!("cb-tip-{item}"))
        .tooltip(tip_tooltip(name, desc))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{SEP, SPACER, Zone, apply_move, default_addr, default_bar, merge_saved, split};
    use crate::settings::Settings;

    fn s() -> Settings {
        Settings::default()
    }

    /// The expected list as strings.
    fn v(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn the_default_has_one_spacer_between_the_two_groups() {
        let d = default_bar();
        assert_eq!(d.iter().filter(|x| *x == SPACER).count(), 1);
        let (l, r) = split(&d);
        assert_eq!(l, v(&["new", SEP, "cut", "copy", "paste", "rename", "delete", "props"]));
        assert_eq!(r, v(&["expand", "filter", "sort", "layout", SEP, "preview", "dual"]));
    }

    #[test]
    fn separators_may_stand_more_than_once() {
        let saved = v(&["new", SEP, "cut", SEP, "copy"]);
        let m = merge_saved(Some(&saved), &default_bar(), &[], &[]);
        assert_eq!(&m[..5], &v(&["new", SEP, "cut", SEP, "copy"]));
    }

    #[test]
    fn a_separator_goes_away_and_comes_back_from_the_chip() {
        let mut s = s();
        apply_move(&mut s, SEP, Zone::Bar, Zone::Basket, 0);
        // the default bar has two rules: the dropped one is gone, the other stays
        assert_eq!(s.bar_items().iter().filter(|x| *x == SEP).count(), 1);
        assert!(!s.bar_basket().iter().any(|x| x == SEP), "the separator is not stored, the chip stays");
        apply_move(&mut s, SEP, Zone::Basket, Zone::Bar, 0);
        assert_eq!(s.bar_items()[0], SEP);
    }

    #[test]
    fn a_saved_list_keeps_its_order_and_drops_what_this_build_does_not_know() {
        let saved = v(&["copy", "nope", "new", "copy"]);
        let m = merge_saved(Some(&saved), &default_bar(), &[], &[]);
        assert_eq!(
            m,
            v(&["copy", "new", "cut", "paste", "rename", "delete", "props", "expand", "filter", "sort", "layout", "preview", "dual"])
        );
    }

    #[test]
    fn the_spacer_is_used_only_once() {
        let saved = v(&["copy", SPACER, "new", SPACER, "cut"]);
        let m = merge_saved(Some(&saved), &default_bar(), &[], &[]);
        assert_eq!(m.iter().filter(|x| *x == SPACER).count(), 1);
    }

    #[test]
    fn a_button_in_the_palette_is_not_added_back_to_the_bar() {
        let saved = v(&["new", "cut"]);
        let m = merge_saved(Some(&saved), &default_bar(), &v(&["copy"]), &[]);
        assert!(!m.contains(&"copy".to_string()));
        assert!(m.contains(&"paste".to_string()), "the missing ones come back");
    }

    #[test]
    fn a_move_within_the_bar_shifts_after_the_hole() {
        let mut s = s();
        // drag "cut" (index 2) onto "new" (index 0): it stands before it now
        apply_move(&mut s, "cut", Zone::Bar, Zone::Bar, 0);
        assert_eq!(&s.bar_items()[..3], &v(&["cut", "new", SEP]));
    }

    #[test]
    fn a_button_goes_to_the_palette_and_back() {
        let mut s = s();
        apply_move(&mut s, "cut", Zone::Bar, Zone::Basket, 0);
        assert_eq!(s.bar_basket(), v(&["cut", "palette", "hidden", "swap"]));
        assert!(!s.bar_items().contains(&"cut".to_string()));
        apply_move(&mut s, "cut", Zone::Basket, Zone::Bar, 2);
        assert_eq!(s.bar_basket(), v(&["palette", "hidden", "swap"]));
        assert_eq!(s.bar_items()[2], "cut");
    }

    #[test]
    fn a_spacer_goes_away_and_comes_back_from_the_chip() {
        let mut s = s();
        apply_move(&mut s, SPACER, Zone::Bar, Zone::Basket, 0);
        assert!(!s.bar_items().contains(&SPACER.to_string()));
        assert!(!s.bar_basket().iter().any(|x| x == SPACER), "the spacer is not stored, the chip stays");
        apply_move(&mut s, SPACER, Zone::Basket, Zone::Bar, 0);
        assert_eq!(s.bar_items()[0], SPACER);
    }

    #[test]
    fn dropping_a_second_spacer_moves_the_first() {
        let mut s = s();
        // default: the spacer stands at index 8; drop a chip spacer "before sort" (index 11)
        apply_move(&mut s, SPACER, Zone::Basket, Zone::Bar, 11);
        let items = s.bar_items();
        assert_eq!(items.iter().filter(|x| *x == SPACER).count(), 1);
        assert_eq!(items[10], SPACER, "the spacer now stands before sort, where it was dropped");
        assert_eq!(items[11], "sort");
    }

    #[test]
    fn a_move_on_a_never_customised_bar_starts_from_the_default() {
        let mut s = s();
        assert!(s.commandbar.is_none());
        apply_move(&mut s, "dual", Zone::Bar, Zone::Bar, 0);
        assert_eq!(s.bar_items()[0], "dual");
    }

    #[test]
    fn reset_puts_the_bar_back() {
        let mut s = s();
        apply_move(&mut s, "cut", Zone::Bar, Zone::Basket, 0);
        s.reset_commandbar();
        assert_eq!(s.bar_items(), default_bar());
        assert_eq!(s.bar_basket(), v(&["palette", "hidden", "swap"]));
    }

    #[test]
    fn resetting_the_command_bar_pulls_status_buttons_home() {
        let mut s = s();
        apply_move(&mut s, "copy", Zone::Bar, Zone::Status, 0);
        assert!(!s.bar_items().contains(&"copy".to_string()), "copy lives on the status bar now");
        s.reset_commandbar();
        assert!(s.bar_items().contains(&"copy".to_string()), "copy is back where it belongs");
        assert_eq!(s.statusbar_items(), v(&["terminal"]), "the status bar is back to its default");
        assert!(s.bar_items().iter().filter(|x| *x == "copy").count() == 1, "never on both bars");
    }

    #[test]
    fn the_status_bar_defaults_to_the_terminal_button() {
        let s = s();
        assert_eq!(s.statusbar_items(), v(&["terminal"]));
        assert_eq!(s.bar_basket(), v(&["palette", "hidden", "swap"]));
    }

    #[test]
    fn a_status_button_goes_to_the_palette_and_back() {
        let mut s = s();
        apply_move(&mut s, "terminal", Zone::Status, Zone::Basket, 0);
        assert!(s.statusbar_items().is_empty(), "the hidden button stays hidden");
        assert_eq!(s.bar_basket(), v(&["terminal", "palette", "hidden", "swap"]));
        apply_move(&mut s, "terminal", Zone::Basket, Zone::Status, 0);
        assert_eq!(s.statusbar_items(), v(&["terminal"]));
        assert_eq!(s.bar_basket(), v(&["palette", "hidden", "swap"]));
    }

    #[test]
    fn a_command_button_can_live_on_the_status_bar() {
        let mut s = s();
        apply_move(&mut s, "copy", Zone::Bar, Zone::Status, 0);
        assert!(!s.bar_items().contains(&"copy".to_string()), "gone from the command bar");
        assert_eq!(s.statusbar_items(), v(&["copy", "terminal"]));
        apply_move(&mut s, "copy", Zone::Status, Zone::Bar, 0);
        assert_eq!(s.bar_items()[0], "copy");
        assert_eq!(s.statusbar_items(), v(&["terminal"]));
    }

    #[test]
    fn the_terminal_button_lives_on_the_command_bar_too() {
        let mut s = s();
        apply_move(&mut s, "terminal", Zone::Status, Zone::Bar, 0);
        assert_eq!(s.bar_items()[0], "terminal", "the bar takes it now");
        assert!(!s.statusbar_items().contains(&"terminal".to_string()), "gone from the status bar");
        apply_move(&mut s, "terminal", Zone::Bar, Zone::Status, 0);
        assert_eq!(s.statusbar_items(), v(&["terminal"]), "and back home");
    }

    #[test]
    fn a_separator_can_go_onto_the_status_bar() {
        let mut s = s();
        apply_move(&mut s, SEP, Zone::Basket, Zone::Status, 0);
        assert_eq!(s.statusbar_items()[0], SEP);
        apply_move(&mut s, SEP, Zone::Basket, Zone::Status, 0);
        assert_eq!(s.statusbar_items().iter().filter(|x| *x == SEP).count(), 2, "rules may stand more than once");
        apply_move(&mut s, SEP, Zone::Status, Zone::Basket, 0);
        assert_eq!(s.statusbar_items().iter().filter(|x| *x == SEP).count(), 1);
    }

    #[test]
    fn the_address_bar_starts_with_its_nav_buttons_and_the_field() {
        let s = s();
        assert_eq!(s.addr_items(), default_addr(), "the nav buttons and the field stand on it from the start");
        assert_eq!(s.bar_basket(), v(&["palette", "hidden", "swap"]), "the common commands start hidden");
    }

    #[test]
    fn the_address_bar_takes_any_button_and_gives_it_back() {
        let mut s = s();
        let mut def = default_addr();
        def.insert(0, "copy".to_string());
        apply_move(&mut s, "copy", Zone::Bar, Zone::Addr, 0);
        assert_eq!(s.addr_items(), def, "the command bar's Copy moves onto the address bar, before the nav");
        assert!(!s.bar_items().contains(&"copy".to_string()), "gone from the command bar");
        apply_move(&mut s, "split", Zone::Basket, Zone::Addr, 0);
        assert_eq!(s.addr_items(), def, "the split view button is gone for good");
        apply_move(&mut s, SEP, Zone::Basket, Zone::Addr, 0);
        assert_eq!(s.addr_items(), def, "and the address bar has no rules");
        apply_move(&mut s, "copy", Zone::Addr, Zone::Basket, 0);
        assert_eq!(s.addr_items(), default_addr());
        assert!(s.bar_basket().contains(&"copy".to_string()));
    }
}