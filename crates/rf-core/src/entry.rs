use std::sync::Arc;

/// Windows file attribute bits we care about (same values as FILE_ATTRIBUTE_*).
pub mod attrs {
    pub const READONLY: u32 = 0x1;
    pub const HIDDEN: u32 = 0x2;
    pub const SYSTEM: u32 = 0x4;
    pub const DIRECTORY: u32 = 0x10;
    pub const ARCHIVE: u32 = 0x20;
    pub const REPARSE_POINT: u32 = 0x400;
    pub const COMPRESSED: u32 = 0x800;
    pub const OFFLINE: u32 = 0x1000;
    pub const ENCRYPTED: u32 = 0x4000;
    pub const RECALL_ON_OPEN: u32 = 0x40000;
    pub const RECALL_ON_DATA_ACCESS: u32 = 0x400000;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EntryKind {
    Dir,
    File,
}

/// One item inside a directory listing. The parent path is stored once on the listing,
/// so an entry only carries its own name (keeps 100k-item folders compact).
#[derive(Debug, Clone)]
pub struct Entry {
    pub name: Arc<str>,
    /// Lower-case extension without the dot ("" for none / directories).
    pub ext: Arc<str>,
    pub kind: EntryKind,
    pub size: u64,
    /// Unix time in milliseconds (0 = unknown).
    pub modified_ms: i64,
    pub created_ms: i64,
    pub attrs: u32,
    /// The name Explorer shows for a folder with a localized name (desktop.ini
    /// `LocalizedResourceName`: Downloads → "İndirilenler"). The real name stays in `name`.
    pub label: Option<Arc<str>>,
    /// Unix permission bits (`0o7777`), 0 when unknown (archives, other systems).
    pub mode: u32,
    /// Owner and group ids (meaningful when `mode` isn't 0).
    pub uid: u32,
    pub gid: u32,
}

impl Entry {
    pub fn new(name: &str, kind: EntryKind, size: u64, modified_ms: i64, created_ms: i64, attrs: u32) -> Self {
        let ext = match name.rfind('.') {
            Some(i) if kind == EntryKind::File && i > 0 && i + 1 < name.len() => shared_ext(&name[i + 1..]),
            _ => shared_ext(""),
        };
        Self { name: name.into(), ext, kind, size, modified_ms, created_ms, attrs, label: None, mode: 0, uid: 0, gid: 0 }
    }

    /// The owner, group and permission bits (a listing on Linux sets them).
    pub fn with_unix(mut self, mode: u32, uid: u32, gid: u32) -> Self {
        self.mode = mode & 0o7777;
        self.uid = uid;
        self.gid = gid;
        self
    }

    /// The name to show (and sort and type-select by): the localized one when there is one.
    pub fn shown(&self) -> &str {
        self.label.as_deref().unwrap_or(&self.name)
    }

    pub fn is_dir(&self) -> bool {
        self.kind == EntryKind::Dir
    }
    pub fn is_hidden(&self) -> bool {
        self.attrs & attrs::HIDDEN != 0
    }
    pub fn is_system(&self) -> bool {
        self.attrs & attrs::SYSTEM != 0
    }
    pub fn is_symlink(&self) -> bool {
        self.attrs & attrs::REPARSE_POINT != 0
    }
    /// Cloud placeholder not present locally (OneDrive "online-only").
    pub fn is_cloud_placeholder(&self) -> bool {
        self.attrs & (attrs::OFFLINE | attrs::RECALL_ON_OPEN | attrs::RECALL_ON_DATA_ACCESS) != 0
    }
    /// Name without the extension (for rename selection).
    pub fn stem_len(&self) -> usize {
        // From the original name: `ext` is lower-cased and may differ in byte length
        // (e.g. "İ" → "i̇"), so never derive offsets from it.
        if self.ext.is_empty() {
            return self.name.len();
        }
        match self.name.rfind('.') {
            Some(i) if i > 0 => i,
            _ => self.name.len(),
        }
    }
}

/// Visibility filter applied on top of a listing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Filter {
    pub show_hidden: bool,
    pub show_system: bool,
    /// Names starting with "." count as hidden (Settings: "show dot files" off).
    pub dot_hidden: bool,
    /// Case-insensitive substring on the name; empty = no filter.
    pub query: String,
    /// Open/Save dialog: files are shown only when they match these patterns ("*.txt;*.md");
    /// empty = all. Folders always show.
    pub patterns: String,
    /// Open/Save dialog picking a folder: files are hidden.
    pub folders_only: bool,
}

impl Filter {
    pub fn accepts(&self, e: &Entry) -> bool {
        if !self.show_hidden && (e.is_hidden() || (self.dot_hidden && e.name.starts_with('.'))) {
            return false;
        }
        if !self.show_system && e.is_system() && e.is_hidden() {
            return false;
        }
        if !e.is_dir() && (self.folders_only || (!self.patterns.is_empty() && !matches_patterns(&self.patterns, &e.name))) {
            return false;
        }
        // the shown (localized) name or the real one: "İndir" and "Down" both find Downloads
        if !self.query.is_empty() && !query_matches(&self.query, &e.name) && !e.label.as_deref().is_some_and(|l| query_matches(&self.query, l)) {
            return false;
        }
        true
    }
}

/// Does `name` match one of the patterns of `spec` ("*.txt;*.md", "*.*", "rapor-??.pdf")?
/// Case-insensitive, like Windows.
pub fn matches_patterns(spec: &str, name: &str) -> bool {
    let name: Vec<char> = fold_case(name).chars().collect();
    spec.split(';').map(|p| fold_case(p.trim())).filter(|p| !p.is_empty()).any(|p| p == "*" || p == "*.*" || glob(&p.chars().collect::<Vec<_>>(), &name))
}

/// '*' any run, '?' one character.
fn glob(p: &[char], s: &[char]) -> bool {
    let (mut pi, mut si, mut star, mut mark) = (0, 0, None, 0);
    while si < s.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == s[si]) {
            pi += 1;
            si += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = si;
            pi += 1;
        } else if let Some(st) = star {
            pi = st + 1;
            mark += 1;
            si = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

pub fn contains_ignore_case(haystack: &str, needle: &str) -> bool {
    if needle.is_ascii() && haystack.is_ascii() {
        let n = needle.as_bytes();
        haystack.as_bytes().windows(n.len()).any(|w| w.eq_ignore_ascii_case(n))
    } else {
        fold_case(haystack).contains(&fold_case(needle))
    }
}

/// Lenient case folding for matching typed text against names: lowercase, drop the combining
/// dot `"İ".to_lowercase()` produces (so "işlem" finds "İşlem"), and treat dotless `ı` as `i`
/// (so "ilik" finds "ılık" and "ımg" finds "IMG", whichever key the user's layout has).
pub fn fold_case(s: &str) -> String {
    s.chars()
        .flat_map(char::to_lowercase)
        .filter(|&c| c != '\u{307}')
        .map(|c| if c == 'ı' { 'i' } else { c })
        .collect()
}

/// The regular expression of a filter text written as `re:<pattern>` (the prefix in any case).
/// `None` for any other text, for an empty pattern and for one that does not compile: the text
/// is then read as it always was, so a half-typed expression still filters something instead of
/// hiding every name. Matched against the shown name without case, like the rest of the filter.
/// (Ported from upstream rustyfiles, issue 1788.)
fn regex_query(text: &str) -> Option<regex::Regex> {
    let pattern = text.get(..3).filter(|p| p.eq_ignore_ascii_case("re:")).map(|_| text[3..].trim_start())?;
    if pattern.is_empty() {
        return None;
    }
    use std::cell::RefCell;
    use std::collections::HashMap;
    thread_local! {
        // one entry per expression used on this thread; the cap keeps a long session that tries
        // many expressions from growing without bound
        static COMPILED: RefCell<HashMap<String, Option<regex::Regex>>> = RefCell::new(HashMap::new());
    }
    COMPILED.with(|c| {
        let mut c = c.borrow_mut();
        if let Some(re) = c.get(pattern) {
            return re.clone();
        }
        let re = regex::RegexBuilder::new(pattern).case_insensitive(true).build().ok();
        if c.len() < 64 {
            c.insert(pattern.to_string(), re.clone());
        }
        re
    })
}

/// Whether the filter text matches `name`. Once a regular expression (`re:`) is among them, `;`
/// separates conditions, so a regex can be combined with `*` / `?` patterns and plain words.
/// Without a regex the text is one condition, found in the name as before (a `;` or `*` in a
/// name is still found as it is).
fn query_matches(text: &str, name: &str) -> bool {
    let has_regex = text.split(';').any(|p| p.trim_start().get(..3).is_some_and(|q| q.eq_ignore_ascii_case("re:")));
    if !has_regex {
        return contains_ignore_case(name, text);
    }
    let one = |p: &str| {
        if let Some(re) = regex_query(p) {
            re.is_match(name)
        } else if p.contains(['*', '?']) {
            matches_patterns(p, name)
        } else {
            contains_ignore_case(name, p)
        }
    };
    text.split(';').map(str::trim).filter(|p| !p.is_empty()).any(one)
}

#[cfg(test)]
mod fold_tests {
    use super::*;

    #[test]
    fn turkish_matching() {
        assert!(contains_ignore_case("İşlem raporu.txt", "işlem"));
        assert!(contains_ignore_case("ılık.txt", "ilik"));
        assert!(contains_ignore_case("IMG_001.jpg", "ımg"));
        assert!(contains_ignore_case("Şeker.txt", "şek"));
        assert!(!contains_ignore_case("Şeker.txt", "sek"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ext_parsing() {
        assert_eq!(&*Entry::new("a.TXT", EntryKind::File, 0, 0, 0, 0).ext, "txt");
        assert_eq!(&*Entry::new(".gitignore", EntryKind::File, 0, 0, 0, 0).ext, "");
        assert_eq!(&*Entry::new("noext", EntryKind::File, 0, 0, 0, 0).ext, "");
        assert_eq!(&*Entry::new("trailing.", EntryKind::File, 0, 0, 0, 0).ext, "");
        assert_eq!(&*Entry::new("dir.d", EntryKind::Dir, 0, 0, 0, 0).ext, "");
        assert_eq!(Entry::new("photo.jpeg", EntryKind::File, 0, 0, 0, 0).stem_len(), 5);
        // lower-casing changes byte length: must not underflow or split a char
        let e = Entry::new("x.İİİ", EntryKind::File, 0, 0, 0, 0);
        assert_eq!(&e.name[..e.stem_len()], "x");
        let k = Entry::new("a.\u{212A}", EntryKind::File, 0, 0, 0, 0);
        assert_eq!(&k.name[..k.stem_len()], "a");
    }

    #[test]
    fn filter_hidden_and_query() {
        let hidden = Entry::new("h", EntryKind::File, 0, 0, 0, attrs::HIDDEN);
        let normal = Entry::new("Rapor.pdf", EntryKind::File, 0, 0, 0, 0);
        let f = Filter::default();
        assert!(!f.accepts(&hidden));
        assert!(f.accepts(&normal));
        assert!(matches_patterns("*.txt;*.MD", "Notlar.md") && !matches_patterns("*.txt", "a.rs") && matches_patterns("*.*", "README"));
        assert!(matches_patterns("rapor-??.pdf", "RAPOR-01.pdf") && !matches_patterns("rapor-??.pdf", "rapor-1.pdf"));
        let f = Filter { query: "rap".into(), show_hidden: true, ..Default::default() };
        assert!(f.accepts(&normal));
        assert!(!f.accepts(&hidden));
        assert!(contains_ignore_case("Çalışma", "çalış"));
    }
}

#[cfg(test)]
mod regex_filter_tests {
    use super::*;

    fn file(name: &str) -> Entry {
        Entry::new(name, EntryKind::File, 0, 0, 0, 0)
    }

    /// Issue 1788: `re:` in the filter is a regular expression, not text to find in the name.
    #[test]
    fn a_regex_after_re_is_matched_as_one() {
        let f = Filter { query: r"re:^rapor-\d+\.pdf$".into(), ..Default::default() };
        assert!(f.accepts(&file("rapor-12.pdf")));
        assert!(!f.accepts(&file("xrapor-12.pdf")), "the ^ is an anchor, not a character to find");
        assert!(!f.accepts(&file("rapor-x.pdf")));
        // the prefix is read in any case, and the expression ignores case like the rest of the filter
        assert!(Filter { query: "RE:^readme".into(), ..Default::default() }.accepts(&file("README.md")));
    }

    #[test]
    fn a_regex_and_a_pattern_can_be_asked_for_together() {
        let f = Filter { query: r"re:^rapor-\d+\.pdf$;*.md".into(), ..Default::default() };
        assert!(f.accepts(&file("rapor-12.pdf")), "the regex condition");
        assert!(f.accepts(&file("notes.md")), "the pattern beside it");
        assert!(!f.accepts(&file("notes.txt")));
    }

    #[test]
    fn without_a_regex_a_star_is_found_as_it_is() {
        assert!(Filter { query: "*draft".into(), ..Default::default() }.accepts(&file("a *draft.txt")));
        assert!(!Filter { query: "*draft".into(), ..Default::default() }.accepts(&file("a draft.txt")));
    }

    #[test]
    fn an_empty_or_broken_expression_stays_plain_text() {
        // it does not compile: the text is looked for as it is, so what was typed is still seen
        assert!(Filter { query: "re:[".into(), ..Default::default() }.accepts(&file("re:[ notes.txt")));
        // an empty pattern is no regex either: "re:" is text like any other
        assert!(Filter { query: "re:".into(), ..Default::default() }.accepts(&file("re: notes.txt")));
        // a query without the prefix is filtered as it always was
        assert!(Filter { query: "notes".into(), ..Default::default() }.accepts(&file("my notes.txt")));
    }
}

/// One `Arc` per extension and listing thread instead of one per entry: a folder of 100,000
/// photos holds a handful of different extensions, each then counted, not copied.
fn shared_ext(raw: &str) -> Arc<str> {
    use std::cell::RefCell;
    use std::collections::HashMap;
    thread_local! {
        static EXTS: RefCell<HashMap<Box<str>, Arc<str>>> = RefCell::new(HashMap::new());
    }
    // most extensions are lower-case already: no allocation to look them up
    let lower;
    let key: &str = if raw.bytes().any(|b| b.is_ascii_uppercase()) || !raw.is_ascii() {
        lower = raw.to_lowercase();
        &lower
    } else {
        raw
    };
    EXTS.with(|m| {
        let mut m = m.borrow_mut();
        if let Some(a) = m.get(key) {
            return a.clone();
        }
        let a: Arc<str> = key.into();
        // long-tail extensions (hashes, numbered parts) must not grow it without bound
        if m.len() < 4096 {
            m.insert(key.into(), a.clone());
        }
        a
    })
}
