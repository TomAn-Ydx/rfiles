//! File tags (Files' "Tags"): colored labels assigned to paths, persisted as JSON.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TagDef {
    pub id: u32,
    pub name: String,
    /// 0xRRGGBB
    pub color: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Tagged {
    /// Original-case path (keys are lower-cased for case-insensitive lookup).
    pub path: PathBuf,
    pub tags: Vec<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct TagStore {
    pub defs: Vec<TagDef>,
    /// Key: lower-cased absolute path.
    pub items: BTreeMap<String, Tagged>,
    pub next_id: u32,
    /// Set when `load` could neither read an existing file nor put it aside, so a later `save`
    /// does not overwrite the user's tags with an empty store.
    #[serde(skip)]
    unreadable: bool,
}

impl Default for TagStore {
    fn default() -> Self {
        let defaults = [
            ("Red", 0xFF453A),
            ("Orange", 0xFF9F0A),
            ("Yellow", 0xFFD60A),
            ("Green", 0x30D158),
            ("Blue", 0x0A84FF),
            ("Purple", 0xBF5AF2),
            ("Gray", 0x8E8E93),
        ];
        Self {
            defs: defaults
                .iter()
                .enumerate()
                .map(|(i, (n, c))| TagDef { id: i as u32 + 1, name: n.to_string(), color: *c })
                .collect(),
            items: BTreeMap::new(),
            next_id: defaults.len() as u32 + 1,
            unreadable: false,
        }
    }
}

fn key(p: &Path) -> String {
    p.to_string_lossy().to_lowercase()
}

impl TagStore {
    pub fn def(&self, id: u32) -> Option<&TagDef> {
        self.defs.iter().find(|d| d.id == id)
    }

    /// Creates a tag; returns its id.
    pub fn add(&mut self, name: &str, color: u32) -> u32 {
        let id = self.next_id.max(self.defs.iter().map(|d| d.id + 1).max().unwrap_or(1));
        self.next_id = id + 1;
        self.defs.push(TagDef { id, name: name.trim().to_string(), color });
        id
    }

    pub fn rename(&mut self, id: u32, name: &str) {
        if let Some(d) = self.defs.iter_mut().find(|d| d.id == id) {
            d.name = name.trim().to_string();
        }
    }

    pub fn recolor(&mut self, id: u32, color: u32) {
        if let Some(d) = self.defs.iter_mut().find(|d| d.id == id) {
            d.color = color;
        }
    }

    /// Deletes a tag and takes it off every item.
    pub fn remove(&mut self, id: u32) {
        self.defs.retain(|d| d.id != id);
        for v in self.items.values_mut() {
            v.tags.retain(|t| *t != id);
        }
        self.items.retain(|_, v| !v.tags.is_empty());
    }

    pub fn tags_of(&self, p: &Path) -> &[u32] {
        self.items.get(&key(p)).map(|v| v.tags.as_slice()).unwrap_or(&[])
    }

    pub fn has(&self, p: &Path, id: u32) -> bool {
        self.tags_of(p).contains(&id)
    }

    /// Adds `id` to all paths, or removes it from all when every path already has it.
    pub fn toggle(&mut self, paths: &[PathBuf], id: u32) {
        let all = !paths.is_empty() && paths.iter().all(|p| self.has(p, id));
        for p in paths {
            let k = key(p);
            let v = self.items.entry(k.clone()).or_insert_with(|| Tagged { path: p.clone(), tags: Vec::new() });
            if all {
                v.tags.retain(|t| *t != id);
            } else if !v.tags.contains(&id) {
                v.tags.push(id);
            }
            if v.tags.is_empty() {
                self.items.remove(&k);
            }
        }
    }

    pub fn paths_with(&self, id: u32) -> Vec<PathBuf> {
        self.items.values().filter(|v| v.tags.contains(&id)).map(|v| v.path.clone()).collect()
    }

    /// Keep tags when a file is renamed/moved inside the app.
    /// The tagged paths at or under one of `roots` (what a move of `roots` would carry along).
    pub fn under(&self, roots: &[PathBuf]) -> Vec<PathBuf> {
        let roots: Vec<String> = roots.iter().map(|r| key(r)).collect();
        self.items.iter().filter(|(k, _)| roots.iter().any(|r| is_at_or_under(k, r))).map(|(_, v)| v.path.clone()).collect()
    }

    ///
    /// A folder takes what is tagged inside it along: renaming the folder alone left those items under the
    /// old path, where no lookup reached them.
    pub fn moved(&mut self, from: &Path, to: &Path) {
        let from_key = key(from);
        let depth = from.components().count();
        let keys: Vec<String> = self.items.keys().filter(|k| is_at_or_under(k, &from_key)).cloned().collect();
        for k in keys {
            let Some(mut v) = self.items.remove(&k) else { continue };
            // (the place inside the folder is read off the item's own spelling, so it keeps its letter case)
            let inside: PathBuf = v.path.components().skip(depth).collect();
            v.path = if inside.as_os_str().is_empty() { to.to_path_buf() } else { to.join(inside) };
            // an item already at the new place keeps its tags too
            let e = self.items.entry(key(&v.path)).or_insert_with(|| Tagged { path: v.path.clone(), tags: Vec::new() });
            e.path = v.path;
            for t in v.tags {
                if !e.tags.contains(&t) {
                    e.tags.push(t);
                }
            }
        }
    }

    pub fn load(path: &Path) -> Self {
        let text = match crate::read_config(path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Self::default(),
            Err(e) => {
                log::warn!("tags load {}: {e}", path.display());
                crate::backup_corrupt(path);
                // (still there: it could not be put aside either, so it must not be saved over)
                return Self { unreadable: path.exists(), ..Self::default() };
            }
        };
        match serde_json::from_str(text.trim_start_matches('\u{feff}')) {
            Ok(store) => store,
            Err(_) => {
                // Unreadable: keep it aside instead of letting the next save overwrite the
                // user's tags with an empty store.
                crate::backup_corrupt(path);
                Self::default()
            }
        }
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if self.unreadable {
            return Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "the tags file could not be read; not overwriting it"));
        }
        static LOCK: parking_lot::Mutex<u64> = parking_lot::Mutex::new(0);
        let mut n = LOCK.lock();
        *n += 1;
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d)?;
        }
        let tmp = path.with_extension(format!("json.{}.{}.tmp", std::process::id(), *n));
        // never replace the real file with an empty one if serialization fails
        let bytes = serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?;
        std::fs::write(&tmp, bytes)?;
        std::fs::rename(tmp, path)
    }
}

/// Whether the key `k` is the key `root` or lies under it (both as [`key`] makes them).
fn is_at_or_under(k: &str, root: &str) -> bool {
    k == root || k.strip_prefix(root).is_some_and(|rest| root.ends_with('/') || rest.starts_with('/'))
}

/// Where tagged items went in a move: for each of `tagged`, its new path as the engine's (source, result) `pairs` tell
/// it; an item no pair speaks of is left out.
///
/// WHY: a tag followed a rename but not a move. The pairs come in three shapes, depending on the engine and on whether
/// the move stayed on one file system: one for the item itself, one for a folder above it (the folder went as a whole),
/// or, for a tagged folder moved file by file, only ones for what was inside it. The first is taken as it is, the second
/// keeps the item's place inside the folder, the third reads the folder's new place off one of its files.
pub fn moved_to(tagged: &[PathBuf], pairs: &[(PathBuf, PathBuf)]) -> Vec<(PathBuf, PathBuf)> {
    if tagged.is_empty() {
        return Vec::new();
    }
    let keyed: Vec<(String, &PathBuf, &PathBuf)> = pairs.iter().map(|(src, dst)| (key(src), src, dst)).collect();
    let depth = |p: &Path| p.components().count();
    let mut out = Vec::new();
    for item in tagged {
        let k = key(item);
        let mut above: Option<(&PathBuf, &PathBuf)> = None;
        let mut inside: Option<(&PathBuf, &PathBuf)> = None;
        let mut exact: Option<&PathBuf> = None;
        for (sk, src, dst) in keyed.iter().map(|(sk, src, dst)| (sk, *src, *dst)) {
            if *sk == k {
                exact = Some(dst);
                break;
            }
            if is_at_or_under(&k, sk) {
                // (the nearest folder above the item wins)
                if above.is_none_or(|(s, _)| depth(src) > depth(s)) {
                    above = Some((src, dst));
                }
            } else if inside.is_none() && is_at_or_under(sk, &k) {
                inside = Some((src, dst));
            }
        }
        let to = if let Some(dst) = exact {
            Some(dst.clone())
        } else if let Some((src, dst)) = above {
            Some(item.components().skip(depth(src)).fold(dst.clone(), |p, c| p.join(c)))
        } else if let Some((src, dst)) = inside {
            let down = depth(src).saturating_sub(depth(item));
            dst.ancestors().nth(down).filter(|p| depth(p) > 1).map(Path::to_path_buf)
        } else {
            None
        };
        if let Some(to) = to
            && key(&to) != k
        {
            out.push((item.clone(), to));
        }
    }
    out
}

#[cfg(test)]
mod moved_to_tests {
    use super::*;

    #[test]
    fn tags_follow_a_move_in_each_shape_the_engine_reports_it() {
        let p = |s: &str| PathBuf::from(s);
        let mut t = TagStore::default();
        t.toggle(&[p("/a/one.txt"), p("/a/Folder"), p("/a/Folder/sub/deep.txt"), p("/a/Split"), p("/ab/other.txt")], 5);
        // what a move of these three would carry (not the neighbour whose name only begins the same way)
        let tagged = t.under(&[p("/a/one.txt"), p("/a/Folder"), p("/a/Split")]);
        assert_eq!(tagged.len(), 4);
        let pairs = [
            // the file itself, under a new name (a "keep both")
            (p("/a/one.txt"), p("/mnt/dest/one (2).txt")),
            // a folder moved as a whole: one pair for it, none for what it holds
            (p("/a/Folder"), p("/mnt/dest/Folder")),
            // a folder moved file by file: pairs for its files only
            (p("/a/Split/x/y.bin"), p("/mnt/dest/Split/x/y.bin")),
        ];
        let mut went = moved_to(&tagged, &pairs);
        went.sort();
        assert_eq!(
            went,
            vec![
                (p("/a/Folder"), p("/mnt/dest/Folder")),
                (p("/a/Folder/sub/deep.txt"), p("/mnt/dest/Folder/sub/deep.txt")),
                (p("/a/Split"), p("/mnt/dest/Split")),
                (p("/a/one.txt"), p("/mnt/dest/one (2).txt")),
            ]
        );
        for (from, to) in &went {
            t.moved(from, to);
        }
        let mut now: Vec<String> = t.paths_with(5).iter().map(|p| p.to_string_lossy().into_owned()).collect();
        now.sort();
        assert_eq!(now, ["/ab/other.txt", "/mnt/dest/Folder", "/mnt/dest/Folder/sub/deep.txt", "/mnt/dest/Split", "/mnt/dest/one (2).txt"]);
        // nothing tagged, or nothing moved: nothing to do
        assert!(moved_to(&[], &pairs).is_empty());
        assert!(moved_to(&[p("/elsewhere/z.txt")], &pairs).is_empty());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toggle_and_query() {
        let mut s = TagStore::default();
        let a = PathBuf::from(r"C:\A.txt");
        let b = PathBuf::from(r"C:\b.txt");
        s.toggle(&[a.clone()], 1);
        assert!(s.has(Path::new(r"c:\a.TXT"), 1));
        s.toggle(&[a.clone(), b.clone()], 1); // b lacks it → add to both
        assert!(s.has(&b, 1));
        s.toggle(&[a.clone(), b.clone()], 1); // all have → remove
        assert!(!s.has(&a, 1) && !s.has(&b, 1));
        assert!(s.items.is_empty());
        s.toggle(&[a.clone()], 2);
        s.moved(&a, Path::new(r"C:\x.txt"));
        assert_eq!(s.paths_with(2), vec![PathBuf::from(r"C:\x.txt")]);
        let json = serde_json::to_string(&s).unwrap();
        let back: TagStore = serde_json::from_str(&json).unwrap();
        assert_eq!(back.defs.len(), 7);
    }

    #[test]
    fn renaming_a_folder_keeps_the_tags_of_what_is_inside_it() {
        let p = |x: &str| PathBuf::from(x);
        let mut s = TagStore::default();
        s.toggle(&[p("/home/u/Work"), p("/home/u/Work/a.txt"), p("/home/u/Work/Sub/Deep.txt"), p("/home/u/Workshop/b.txt")], 5);
        s.moved(Path::new("/home/u/Work"), Path::new("/home/u/Jobs"));
        let mut now: Vec<String> = s.paths_with(5).iter().map(|p| p.to_string_lossy().into_owned()).collect();
        now.sort();
        assert_eq!(now, ["/home/u/Jobs", "/home/u/Jobs/Sub/Deep.txt", "/home/u/Jobs/a.txt", "/home/u/Workshop/b.txt"]);
        assert!(s.has(Path::new("/home/u/Jobs/a.txt"), 5) && !s.has(Path::new("/home/u/Work/a.txt"), 5));
        // a plain file still moves on its own
        s.moved(Path::new("/home/u/Workshop/b.txt"), Path::new("/tmp/b.txt"));
        assert!(s.has(Path::new("/tmp/b.txt"), 5));
    }

    #[test]
    fn a_tags_file_that_cannot_be_read_or_put_aside_is_not_overwritten() {
        let dir = std::env::temp_dir().join(format!("rf-tags-unreadable-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        // a folder in the file's place: reading it fails, and so does renaming it aside once its parent is read-only
        let file = dir.join("tags.json");
        std::fs::create_dir_all(&file).unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).unwrap();
        let loaded = TagStore::load(&file);
        // (root can put it aside all the same: then there is nothing to protect)
        let blocked = file.exists();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        if blocked {
            assert!(loaded.items.is_empty());
            assert_eq!(loaded.save(&file).unwrap_err().kind(), std::io::ErrorKind::PermissionDenied);
            assert!(file.is_dir(), "left as it was");
        }
        // a store loaded from nothing saves as usual
        let fresh = TagStore::load(&dir.join("none.json"));
        fresh.save(&dir.join("none.json")).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
