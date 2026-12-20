//! Per-folder layout memory (Settings → Layout → "Sync layout across folders" off): each
//! folder remembers its view, sort and grouping, like Files. Stored in
//! `%APPDATA%\rfiles\layouts.json`, written in the background after a change.

use std::collections::HashMap;
use std::path::Path;

use gpui_kit::*;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderLayout {
    /// 0 details, 1 grid, 2 columns
    pub view: u8,
    pub sort: rf_core::SortKey,
    pub desc: bool,
    pub dirs_first: bool,
    #[serde(default)]
    pub files_first: bool,
    /// "Size" slider: Details row height (index into ROW_SIZES).
    #[serde(default = "default_row")]
    pub row_size: u8,
    /// "Size" slider for the grid styles (Tiles/Cards/List) and Columns width.
    #[serde(default = "default_grid")]
    pub grid_size: u8,
    /// 0 none, 1 name, 2 type, 3 modified, 4 size
    pub group: u8,
    /// Schema version, stamped on every write. 0 = written before the grid lost its
    /// smallest size: those saved indices were on a 5-step scale and slide down one on
    /// load so the tile keeps its size.
    #[serde(default)]
    pub v: u8,
}

/// The current schema version (see `v` above).
pub const VERSION: u8 = 1;

fn default_row() -> u8 {
    1
}
fn default_grid() -> u8 {
    1
}

#[derive(Default)]
struct Layouts {
    map: HashMap<String, FolderLayout>,
    loaded: bool,
    dirty_gen: u64,
}
impl Global for Layouts {}

const MAX: usize = 4000;

fn file() -> Option<std::path::PathBuf> {
    crate::settings::app_dir().map(|d| d.join("layouts.json"))
}

fn key(p: &Path) -> String {
    p.to_string_lossy().trim_end_matches('\\').to_lowercase()
}

/// Pre-version entries stored the grid slider on a 5-step scale; its smallest step is
/// gone, so every saved tile index slides down one (the old smallest clamps to the new
/// smallest). Done once per entry, which is then re-stamped with the current version.
fn migrate(map: &mut HashMap<String, FolderLayout>) {
    for lay in map.values_mut() {
        if lay.v == 0 {
            lay.grid_size = lay.grid_size.saturating_sub(1);
            lay.v = VERSION;
        }
    }
}

fn store(cx: &mut App) -> &mut Layouts {
    if !cx.has_global::<Layouts>() {
        cx.set_global(Layouts::default());
    }
    let l = cx.global_mut::<Layouts>();
    if !l.loaded {
        l.loaded = true;
        if let Some(text) = file().and_then(|f| std::fs::read_to_string(f).ok()) {
            l.map = serde_json::from_str(&text).unwrap_or_default();
            migrate(&mut l.map);
        }
    }
    l
}

pub fn get(path: &Path, cx: &mut App) -> Option<FolderLayout> {
    store(cx).map.get(&key(path)).copied()
}

pub fn set(path: &Path, layout: FolderLayout, cx: &mut App) {
    let s = store(cx);
    if s.map.get(&key(path)) == Some(&layout) {
        return;
    }
    if s.map.len() >= MAX {
        // forget an arbitrary half; layouts are a convenience, not data
        let drop: Vec<String> = s.map.keys().take(MAX / 2).cloned().collect();
        for k in drop {
            s.map.remove(&k);
        }
    }
    s.map.insert(key(path), layout);
    s.dirty_gen += 1;
    let gen_ = s.dirty_gen;
    // coalesce bursts (sort clicks) into one write
    cx.spawn(async move |cx| {
        cx.background_executor().timer(std::time::Duration::from_millis(800)).await;
        let _ = cx.update(|cx| {
            let s = store(cx);
            if s.dirty_gen != gen_ {
                return;
            }
            let Ok(text) = serde_json::to_string(&s.map) else { return };
            if let Some(f) = file() {
                std::thread::spawn(move || {
                    if let Some(d) = f.parent() {
                        let _ = std::fs::create_dir_all(d);
                    }
                    let tmp = f.with_extension("json.tmp");
                    if std::fs::write(&tmp, text).is_ok() {
                        let _ = std::fs::rename(&tmp, &f);
                    }
                });
            }
        });
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::{migrate, FolderLayout, VERSION};

    fn lay(grid: u8) -> FolderLayout {
        FolderLayout {
            view: 1,
            sort: rf_core::SortKey::Name,
            desc: false,
            dirs_first: true,
            files_first: false,
            row_size: 1,
            grid_size: grid,
            group: 0,
            v: 0,
        }
    }

    /// The grid lost its smallest step: old saved indices slide down one so every
    /// folder keeps its tile size, the old smallest clamps to the new smallest, and
    /// re-stamped entries are never shifted twice.
    #[test]
    fn old_grid_indices_slide_down_one() {
        let mut map = HashMap::new();
        for (i, g) in [0u8, 1, 2, 3, 4].iter().enumerate() {
            map.insert(format!("f{i}"), lay(*g));
        }
        migrate(&mut map);
        let got: Vec<u8> = (0..5).map(|i| map[&format!("f{i}")].grid_size).collect();
        assert_eq!(got, vec![0, 0, 1, 2, 3]);
        assert!(map.values().all(|l| l.v == VERSION));
        migrate(&mut map);
        assert_eq!(map[&"f4".to_string()].grid_size, 3);
    }

    /// Current-version entries load untouched.
    #[test]
    fn current_entries_are_left_alone() {
        let mut map = HashMap::new();
        map.insert("a".to_string(), FolderLayout { v: VERSION, ..lay(3) });
        migrate(&mut map);
        assert_eq!(map[&"a".to_string()].grid_size, 3);
    }
}
