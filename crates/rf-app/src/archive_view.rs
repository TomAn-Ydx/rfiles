//! Browsing inside archives like folders (Files' "browsable archives"): a path such as
//! `C:\x\photos.zip\2024\summer` lists the archive's `2024/summer` entries. Listings are cached
//! per archive version; opening or copying an item extracts just that item into a new temp
//! folder and uses the real file from there.
//!
//! Every function here touches the disk: call them off the UI thread.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use rf_core::{Entry, EntryKind};

use crate::t;

/// Archive types that open like folders (single-stream .gz/.xz/.zst files open normally).
pub fn is_browsable(p: &Path) -> bool {
    let n = p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    [".zip", ".7z", ".tar", ".tar.gz", ".tgz", ".tar.xz", ".txz", ".tar.zst", ".tzst", ".tar.bz2", ".tbz2", ".tbz", ".jar", ".apk", ".nupkg", ".vsix", ".rar", ".iso"]
        .iter()
        .any(|s| n.ends_with(s))
        // first part of a split archive (name.7z.001, name.zip.001…)
        || (n.ends_with(".001") && rf_archive::is_supported(p))
}

/// WinRAR's Rar.exe (looked up once; RAR creation needs it).
pub fn winrar() -> Option<PathBuf> {
    static EXE: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    EXE.get_or_init(rf_archive::rar_exe).clone()
}

// ---------- passwords (remembered for this session only, never written to disk) ----------

static PASSWORDS: Mutex<Option<HashMap<PathBuf, String>>> = Mutex::new(None);

pub fn set_password(archive: &Path, pw: Option<String>) {
    {
        let mut g = PASSWORDS.lock().unwrap();
        let m = g.get_or_insert_with(HashMap::new);
        match pw {
            Some(p) => {
                m.insert(archive.to_path_buf(), p);
            }
            None => {
                m.remove(archive);
            }
        }
    }
    // a listing made without the password may be incomplete (7z hides even names)
    if let Some(c) = LISTINGS.lock().unwrap().as_mut() {
        c.remove(archive);
    }
}

pub fn options(archive: &Path) -> rf_archive::Options {
    let direct = PASSWORDS.lock().unwrap().as_ref().and_then(|m| m.get(archive).cloned());
    // the copy of an archive inside another archive also answers to the password remembered for its place inside the
    // outer archive
    let password = direct.or_else(|| {
        let member = NESTED_COPIES.lock().unwrap().as_ref().and_then(|m| {
            m.iter().find(|(_, real)| real.as_path() == archive).map(|((outer, _, inner), _)| outer.join(inner))
        })?;
        PASSWORDS.lock().unwrap().as_ref().and_then(|m| m.get(&member).cloned())
    });
    rf_archive::Options { password, ..Default::default() }
}

/// Prefix of a listing error that asks for the archive's password.
pub const PASSWORD_MARK: &str = "\u{1}pw:";

/// `Some(true)` = a password was given but is wrong, `Some(false)` = one is needed.
pub fn password_problem(e: &anyhow::Error) -> Option<bool> {
    e.chain().find_map(|c| c.downcast_ref::<rf_archive::PasswordError>()).map(|p| matches!(p, rf_archive::PasswordError::Wrong))
}

/// Before browsing a protected archive: `Some(false)` = a password is needed, `Some(true)` =
/// the remembered one is wrong (and is forgotten), `None` = go ahead. Disk access.
pub fn password_gate(archive: &Path) -> Option<bool> {
    if !rf_archive::needs_password(archive).unwrap_or(false) {
        return None;
    }
    let opts = options(archive);
    if opts.password.is_none() {
        return Some(false);
    }
    match rf_archive::check_password(archive, &opts) {
        Err(e) if password_problem(&e).is_some() => {
            set_password(archive, None);
            Some(true)
        }
        _ => None,
    }
}

/// Needs a password that we don't have yet? (cheap probe; disk access)
pub fn needs_password_now(archive: &Path) -> bool {
    if options(archive).password.is_some() {
        return false;
    }
    // an archive inside another archive is first taken out to its copy, so that its own protection can be asked about
    let real = if archive.exists() { None } else { member_file(archive) };
    let archive = real.as_deref().unwrap_or(archive);
    options(archive).password.is_none() && rf_archive::needs_password(archive).unwrap_or(false)
}

/// Whether an edit at `place` inside `archive` must be refused: the place is inside an archive that is itself a member
/// of `archive`. Browsing such an archive reads a copy of it, and writing the copy back into the outer archive is not
/// done: the edit is refused with a notice instead of quietly landing in the outer archive at the wrong place. The
/// nested archive itself can still be renamed or deleted: its place is the outer archive.
fn nested_refusal(cx: &mut gpui_kit::App, archive: &Path, place: &Path) -> bool {
    if !nested_place(archive, place) {
        return false;
    }
    crate::status_center::start(cx, t!("An archive inside an archive cannot be changed here").to_string(), |_| {
        Err(anyhow::anyhow!(t!("An archive inside an archive cannot be changed here")))
    });
    true
}

/// Paste / drop into an archive's folder view: adds `sources` under `inner`.
pub fn add_into(cx: &mut gpui_kit::App, archive: PathBuf, inner: PathBuf, sources: Vec<PathBuf>) {
    if nested_refusal(cx, &archive, &inner) {
        return;
    }
    let title = format!("{} {} → {}", t!("Adding to archive:"), crate::i18n::items(sources.len()), rf_core::history::display_name(&archive));
    let inner_dir = inner.to_string_lossy().replace('\\', "/").trim_matches('/').to_string();
    crate::status_center::start_logo(cx, title, crate::status_center::CardLogo::Archive, move |t| {
        let cancel = t.cancel.clone();
        let opts = options(&archive);
        // names already inside: asked the way a copy into a folder asks (upstream rustyfiles,
        // Discord thread 1584951157380485440: a file pasted over one of the same name always
        // came in as "name (2)"); closing the question cancels the operation
        let Some(answers) = ask_clashes(&t, &archive, &sources, &inner_dir, &opts)? else { return Ok(false) };
        let taken_as = |top: &str| answers.get(top).cloned().unwrap_or(rf_archive::Taken::KeepBoth);
        let mut prog = crate::status_center::archive_progress_pub(&t);
        match rf_archive::add_with(&archive, &sources, &inner_dir, &opts, &taken_as, &mut prog, &|| cancel.load(std::sync::atomic::Ordering::Relaxed)) {
            Ok(_) => Ok(true),
            Err(e) if e.downcast_ref::<rf_archive::Cancelled>().is_some() => Ok(false),
            Err(e) => Err(e),
        }
    });
}

/// What becomes of each added item whose name is already in the archive's folder, by that
/// name: asked through the operation's "These items already exist" dialog, like a copy into a
/// folder. `None`: the question was closed (cancel the whole operation). Nothing to clash
/// with, nothing asked.
fn ask_clashes(
    t: &rf_linux::fileops::Tracker,
    archive: &Path,
    sources: &[PathBuf],
    inner_dir: &str,
    opts: &rf_archive::Options,
) -> anyhow::Result<Option<std::collections::HashMap<String, rf_archive::Taken>>> {
    use rf_linux::fastcopy::{Conflict, Resolve};
    let mut answers = std::collections::HashMap::new();
    let clashes = rf_archive::add_clashes(archive, sources, inner_dir, opts)?;
    let Some(ask) = t.ask.as_ref().filter(|_| !clashes.is_empty()) else { return Ok(Some(answers)) };
    let list: Vec<(String, Conflict)> = clashes
        .into_iter()
        .filter_map(|(top, there)| {
            let src = sources.iter().find(|s| s.file_name().is_some_and(|n| n.to_string_lossy() == top))?.clone();
            let m = std::fs::metadata(&src).ok();
            let dst_time = (there.modified_ms > 0).then(|| std::time::UNIX_EPOCH + std::time::Duration::from_millis(there.modified_ms as u64));
            let dst = there.path.split('/').fold(archive.to_path_buf(), |p, c| p.join(c));
            let c = Conflict {
                src,
                dst,
                src_dir: m.as_ref().is_some_and(|m| m.is_dir()),
                dst_dir: there.is_dir,
                src_size: m.as_ref().map_or(0, |m| m.len()),
                dst_size: there.size,
                src_time: m.and_then(|m| m.modified().ok()),
                dst_time,
            };
            Some((top, c))
        })
        .collect();
    let conflicts: Vec<Conflict> = list.iter().map(|(_, c)| c.clone()).collect();
    let Some(resolved) = ask(&conflicts) else { return Ok(None) };
    for ((top, _), r) in list.into_iter().zip(resolved) {
        let taken = match r {
            Resolve::Replace => rf_archive::Taken::Replace,
            Resolve::Skip => rf_archive::Taken::Skip,
            Resolve::KeepBoth => rf_archive::Taken::KeepBoth,
            Resolve::As(name) => rf_archive::Taken::As(name),
        };
        answers.insert(top, taken);
    }
    Ok(Some(answers))
}

/// F2 inside an archive: renames the entry (a folder renames everything below it).
pub fn rename_inside(cx: &mut gpui_kit::App, archive: PathBuf, inner: String, new_name: String) {
    if nested_refusal(cx, &archive, Path::new(&inner).parent().unwrap_or(Path::new(""))) {
        return;
    }
    let title = format!("{} {} → {new_name}", t!("Renaming in archive:"), inner.rsplit('/').next().unwrap_or_default());
    crate::status_center::start(cx, title, move |t| {
        let cancel = t.cancel.clone();
        let opts = options(&archive);
        let mut prog = crate::status_center::archive_progress_pub(&t);
        match rf_archive::rename(&archive, &inner, &new_name, &opts, &mut prog, &|| cancel.load(std::sync::atomic::Ordering::Relaxed)) {
            Ok(_) => Ok(true),
            Err(e) if e.downcast_ref::<rf_archive::Cancelled>().is_some() => Ok(false),
            Err(e) => Err(e),
        }
    });
}

/// "New folder" inside an archive.
pub fn mkdir_inside(cx: &mut gpui_kit::App, archive: PathBuf, inner_dir: String, name: String) {
    if nested_refusal(cx, &archive, Path::new(&inner_dir)) {
        return;
    }
    let title = format!("{} {name}", t!("Creating folder in archive:"));
    crate::status_center::start(cx, title, move |t| {
        let cancel = t.cancel.clone();
        let opts = options(&archive);
        let mut prog = crate::status_center::archive_progress_pub(&t);
        match rf_archive::create_dir(&archive, &inner_dir, &name, &opts, &mut prog, &|| cancel.load(std::sync::atomic::Ordering::Relaxed)) {
            Ok(_) => Ok(true),
            Err(e) if e.downcast_ref::<rf_archive::Cancelled>().is_some() => Ok(false),
            Err(e) => Err(e),
        }
    });
}

/// `name`, `name (2)`, … — the first one not among `taken` (case-insensitive).
pub fn unique_name(base: &str, ext: &str, taken: &[String]) -> String {
    let lower: Vec<String> = taken.iter().map(|t| t.to_lowercase()).collect();
    let mut n = 1;
    loop {
        let cand = if n == 1 { format!("{base}{ext}") } else { format!("{base} ({n}){ext}") };
        if !lower.contains(&cand.to_lowercase()) {
            return cand;
        }
        n += 1;
    }
}

/// Delete inside an archive (selection of an archive's folder view).
pub fn delete_inside(cx: &mut gpui_kit::App, archive: PathBuf, inners: Vec<String>) {
    if inners.iter().any(|i| nested_refusal(cx, &archive, Path::new(i).parent().unwrap_or(Path::new("")))) {
        return;
    }
    let title = format!("{} {} ← {}", t!("Deleting from archive:"), crate::i18n::items(inners.len()), rf_core::history::display_name(&archive));
    crate::status_center::start_logo(cx, title, crate::status_center::CardLogo::Delete, move |t| {
        let cancel = t.cancel.clone();
        let opts = options(&archive);
        let mut prog = crate::status_center::archive_progress_pub(&t);
        match rf_archive::delete(&archive, &inners, &opts, &mut prog, &|| cancel.load(std::sync::atomic::Ordering::Relaxed)) {
            Ok(_) => Ok(true),
            Err(e) if e.downcast_ref::<rf_archive::Cancelled>().is_some() => Ok(false),
            Err(e) => Err(e),
        }
    });
}

/// Asks for an archive's password; `then` runs once one was entered.
pub fn ask_password(archive: PathBuf, wrong: bool, window: &mut gpui_kit::Window, cx: &mut gpui_kit::App, then: impl Fn(&mut gpui_kit::App) + 'static) {
    use crate::prompt::{Button, Kind};
    let msg = if wrong { t!("Wrong password. Try again.") } else { t!("This archive is password protected.") };
    let name = rf_core::history::display_name(&archive);
    crate::prompt::show_secret(
        format!("{} — {name}", t!("Password")),
        Some(msg.to_string()),
        t!("Password").to_string(),
        vec![
            Button::new(t!("OK"), Kind::Primary, move |text, _, cx| {
                let pw = text.unwrap_or_default();
                if pw.is_empty() {
                    return Err(t!("The password can't be empty").to_string());
                }
                set_password(&archive, Some(pw));
                then(cx);
                Ok(())
            }),
            Button::cancel(),
        ],
        window,
        cx,
    );
}

/// Whether some component of `p` is named like an archive (no disk access).
pub fn is_browsable_path(p: &Path) -> bool {
    p.ancestors().any(is_browsable)
}

/// The archive file a place inside an archive is in, from the names alone (the command bar asks it on every frame): the
/// Extract button extracts that archive while it is open like a folder. `None` for a plain folder, and for an archive
/// inside another one, which has no file of its own on the disk to extract.
pub fn open_archive_by_name(place: &Path) -> Option<PathBuf> {
    let mut archives = place.ancestors().filter(|a| is_browsable(a));
    let archive = archives.next()?;
    archives.next().is_none().then(|| archive.to_path_buf())
}

#[cfg(test)]
mod open_archive_tests {
    use super::open_archive_by_name;
    use std::path::{Path, PathBuf};

    #[test]
    fn the_extract_button_inside_an_archive_finds_the_archive_file() {
        let zip = PathBuf::from("/x/Animatronic Eyes.zip");
        assert_eq!(open_archive_by_name(&zip), Some(zip.clone()));
        assert_eq!(open_archive_by_name(&zip.join("parts").join("eye")), Some(zip.clone()));
        assert_eq!(open_archive_by_name(Path::new("/x/y.tar.gz/a")), Some(PathBuf::from("/x/y.tar.gz")));
        assert_eq!(open_archive_by_name(Path::new("/x/parts")), None);
        // (B.zip exists only inside A.zip)
        assert_eq!(open_archive_by_name(&zip.join("B.zip").join("a")), None);
    }
}

/// Splits a path into (archive file, path inside it) when some ancestor is an archive file.
/// A plain folder (or a non-existent path outside any archive) gives `None`.
///
/// Only touches the disk when some component is named like an archive: callers run this on
/// the UI thread, and even a `stat` of an offline share's automount point waits for its mount
/// to time out.
/// [`split`] for an item somewhere inside an archive: None for the archive file itself (which
/// splits as its own root, with an empty inner path).
pub fn split_inside(path: &Path) -> Option<(PathBuf, PathBuf)> {
    split(path).filter(|(_, inner)| !inner.as_os_str().is_empty())
}

pub fn split(path: &Path) -> Option<(PathBuf, PathBuf)> {
    if !is_browsable_path(path) || path.is_dir() {
        return None;
    }
    for a in path.ancestors() {
        if a.as_os_str().len() <= 3 {
            break;
        }
        if is_browsable(a) && a.is_file() {
            let inner = path.strip_prefix(a).ok()?.to_path_buf();
            return Some((a.to_path_buf(), inner));
        }
    }
    None
}

type Listing = Arc<Vec<rf_archive::ArchiveEntry>>;

static LISTINGS: Mutex<Option<HashMap<PathBuf, (i64, Listing)>>> = Mutex::new(None);

fn mtime_ms(p: &Path) -> i64 {
    std::fs::metadata(p)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn listing(archive: &Path) -> anyhow::Result<Listing> {
    let m = mtime_ms(archive);
    {
        let g = LISTINGS.lock().unwrap();
        if let Some((t, l)) = g.as_ref().and_then(|c| c.get(archive)) {
            if *t == m {
                return Ok(l.clone());
            }
        }
    }
    let l: Listing = Arc::new(rf_archive::list_with(archive, &options(archive))?);
    let mut g = LISTINGS.lock().unwrap();
    let c = g.get_or_insert_with(HashMap::new);
    if c.len() > 32 {
        c.clear();
    }
    c.insert(archive.to_path_buf(), (m, l.clone()));
    Ok(l)
}

/// The entries directly inside `inner` (folders implied by deeper paths included).
/// The copies of archives that live inside other archives. The key is the outer archive, its date and the member; the
/// value is the real file the member was taken out to. Browsing `A.zip/B.zip` reads the copy of B.zip, so B.zip opens
/// like an archive on disk (before, the place split as B.zip inside A.zip and its listing was empty).
static NESTED_COPIES: Mutex<Option<HashMap<(PathBuf, i64, PathBuf), PathBuf>>> = Mutex::new(None);

/// Whether `inner` is a file member of `archive` told by its listing. A folder inside the archive that is merely named
/// like an archive is not one: it has no file entry of its own.
fn is_file_member(archive: &Path, inner: &Path) -> bool {
    let want = inner.to_string_lossy().replace('\\', "/");
    let want = want.trim_matches('/');
    listing(archive).is_ok_and(|es| es.iter().any(|e| !e.is_dir && e.path.replace('\\', "/").trim_matches('/') == want))
}

/// The first part of `inner` that is an archive file member of `archive`, with what is left after it: `B.zip/sub` in
/// A.zip gives B.zip and sub. None when no part of `inner` is one.
fn nested_at(archive: &Path, inner: &Path) -> Option<(PathBuf, PathBuf)> {
    let mut prefix = PathBuf::new();
    let mut rest = inner.components();
    for comp in inner.components() {
        rest.next();
        prefix.push(comp.as_os_str());
        if is_browsable(&prefix) && is_file_member(archive, &prefix) {
            return Some((prefix, rest.collect()));
        }
    }
    None
}

/// Whether `place` inside `archive` lies inside an archive that is a member of `archive`.
fn nested_place(archive: &Path, place: &Path) -> bool {
    nested_at(archive, place).is_some()
}

/// The real file a nested archive member was taken out to, kept while the outer archive is unchanged. None when it
/// cannot be taken out, for example without its password.
fn nested_copy(archive: &Path, inner: &Path) -> Option<PathBuf> {
    let key = (archive.to_path_buf(), mtime_ms(archive), inner.to_path_buf());
    if let Some(p) = NESTED_COPIES.lock().unwrap().as_ref().and_then(|m| m.get(&key).cloned()).filter(|p| p.exists()) {
        return Some(p);
    }
    static SERIAL: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let stem = archive.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    let n = SERIAL.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = temp_root().ok()?.join(format!("{stem}-nested-{stamp:x}{n}"));
    let mut opts = options(archive);
    opts.only = vec![inner.to_string_lossy().replace('\\', "/")];
    if rf_archive::extract_with(archive, &dir, &opts, &mut |_| {}, &|| false).is_err() {
        let _ = std::fs::remove_dir_all(&dir);
        return None;
    }
    let real = dir.join(inner);
    if !real.exists() {
        let _ = std::fs::remove_dir_all(&dir);
        return None;
    }
    let mut g = NESTED_COPIES.lock().unwrap();
    let m = g.get_or_insert_with(HashMap::new);
    if m.len() > 64 {
        m.clear();
    }
    m.insert(key, real.clone());
    Some(real)
}

/// Where a place inside `archive` is really read from: the archive itself, or the copy of a nested archive member with
/// the rest of the place inside it. Archives nested deeper resolve the same way, one level at a time. Disk access: call
/// it off the UI thread.
pub(crate) fn resolved(archive: PathBuf, inner: PathBuf) -> (PathBuf, PathBuf) {
    match nested_at(&archive, &inner) {
        Some((member, rest)) => match nested_copy(&archive, &member) {
            Some(real) => resolved(real, rest),
            None => (archive, inner),
        },
        None => (archive, inner),
    }
}

/// The real file for a path that is itself an archive inside another archive (`A.zip/B.zip`), so that a command on it
/// works on a file. None for anything else. Disk access.
pub fn member_file(path: &Path) -> Option<PathBuf> {
    let (archive, inner) = split_inside(path)?;
    let (real, rest) = resolved(archive.clone(), inner);
    (real != archive && rest.as_os_str().is_empty()).then_some(real)
}

pub fn list_inside(archive: &Path, inner: &Path) -> anyhow::Result<Vec<Entry>> {
    let l = listing(archive)?;
    let prefix: String = inner.to_string_lossy().replace('\\', "/").trim_matches('/').to_string();
    let mut out: BTreeMap<String, Entry> = BTreeMap::new();
    for e in l.iter() {
        let p = e.path.replace('\\', "/");
        let p = p.trim_matches('/');
        let rest = if prefix.is_empty() {
            p
        } else if let Some(r) = p.strip_prefix(&prefix).and_then(|r| r.strip_prefix('/')) {
            r
        } else {
            continue;
        };
        if rest.is_empty() {
            continue;
        }
        match rest.split_once('/') {
            // a deeper entry: its first component is a folder here
            Some((dir, _)) => {
                out.entry(dir.to_lowercase()).or_insert_with(|| Entry::new(dir, EntryKind::Dir, 0, e.modified_ms, 0, 0x10));
            }
            None => {
                let kind = if e.is_dir { EntryKind::Dir } else { EntryKind::File };
                // read-only; encrypted members carry the Windows "encrypted" bit (a lock in the list)
                let attrs = if e.is_dir { 0x10 } else { 0x01 | if e.encrypted { rf_core::attrs::ENCRYPTED } else { 0 } };
                out.insert(rest.to_lowercase(), Entry::new(rest, kind, e.size, e.modified_ms, 0, attrs));
            }
        }
    }
    Ok(out.into_values().collect())
}

/// Where items opened or copied out of archives are extracted: a folder only you can read
/// (they may come from password-protected archives).
pub(crate) fn temp_root() -> std::io::Result<PathBuf> {
    rf_linux::private_tmp::dir("archives")
}

/// Extracts the given items (paths inside archives) into a new temp folder per archive and
/// returns where each one landed, in order. Only the selected members are decoded; paths that
/// exist on disk pass through unchanged.
pub fn extract_items(paths: &[PathBuf], cancelled: &dyn Fn() -> bool, progress: &mut dyn FnMut(rf_archive::Progress)) -> anyhow::Result<Vec<PathBuf>> {
    let mut out: Vec<PathBuf> = paths.to_vec();
    // archive → (indexes into `paths`, inner paths)
    let mut groups: Vec<(PathBuf, Vec<usize>, Vec<PathBuf>)> = Vec::new();
    for (i, p) in paths.iter().enumerate() {
        if p.exists() {
            continue;
        }
        let Some((a, inner)) = split(p) else { continue };
        // an item inside a nested archive comes out of the nested archive's copy; the nested archive itself still
        // comes out of the outer one as the file it is
        let (ra, rinner) = resolved(a.clone(), inner.clone());
        let (a, inner) = if rinner.as_os_str().is_empty() { (a, inner) } else { (ra, rinner) };
        match groups.iter_mut().find(|g| g.0 == a) {
            Some(g) => {
                g.1.push(i);
                g.2.push(inner);
            }
            None => groups.push((a, vec![i], vec![inner])),
        }
    }
    static SERIAL: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    for (archive, idx, inners) in groups {
        let stem = archive.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
        let n = SERIAL.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = temp_root()?.join(format!("{stem}-{stamp:x}{n}"));
        let mut opts = options(&archive);
        opts.only = inners.iter().map(|p| p.to_string_lossy().replace('\\', "/")).collect();
        if let Err(e) = rf_archive::extract_with(&archive, &dir, &opts, progress, cancelled) {
            let _ = std::fs::remove_dir_all(&dir);
            return Err(e);
        }
        for (i, inner) in idx.into_iter().zip(inners) {
            let p = dir.join(&inner);
            if !p.exists() {
                let _ = std::fs::remove_dir_all(&dir);
                anyhow::bail!("{}: {}", t!("Not found in the archive"), inner.display());
            }
            out[i] = p;
        }
    }
    Ok(out)
}

/// Deletes extraction folders older than two days (an app may still have a newer one open).
pub fn clean_temp() {
    // rfiles up to 0.9.0 extracted into the shared /tmp/rfiles-arsiv: remove ours
    let old_root = std::env::temp_dir().join("rfiles-arsiv");
    if rf_linux::private_tmp::is_own_dir(&old_root) {
        let _ = std::fs::remove_dir_all(&old_root);
    }
    let Ok(root) = temp_root() else { return };
    let Ok(rd) = std::fs::read_dir(root) else { return };
    let old = std::time::Duration::from_secs(2 * 24 * 3600);
    for e in rd.flatten() {
        let Ok(m) = e.metadata() else { continue };
        let age = m.created().or_else(|_| m.modified()).ok().and_then(|t| t.elapsed().ok());
        if m.is_dir() && age.is_some_and(|a| a > old) {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
}

/// Opens items inside archives: extracts just them (Status Center shows progress and errors),
/// then opens each with its default app.
pub fn open_items(cx: &mut gpui_kit::App, paths: Vec<PathBuf>) {
    if paths.is_empty() {
        return;
    }
    let title = format!("{} {}", t!("Opening from archive:"), names(&paths));
    crate::status_center::start(cx, title, move |t| {
        let cancel = t.cancel.clone();
        let mut prog = crate::status_center::archive_progress_pub(&t);
        let real = match extract_items(&paths, &|| cancel.load(std::sync::atomic::Ordering::Relaxed), &mut prog) {
            Ok(r) => r,
            Err(e) if e.downcast_ref::<rf_archive::Cancelled>().is_some() => return Ok(false),
            Err(e) => return Err(e),
        };
        for p in real {
            rf_linux::shell::open(&p)?;
        }
        Ok(true)
    });
}

/// Ctrl+C on items inside an archive: the clipboard is emptied at once (a quick paste must not
/// paste what was there before), the items are extracted, then the copies go on the clipboard
/// unless something else was copied meanwhile. Cut copies: the archive is left as it is.
pub fn copy_items(cx: &mut gpui_kit::App, paths: Vec<PathBuf>) {
    if paths.is_empty() {
        return;
    }
    let (tx, rx) = std::sync::mpsc::channel();
    rf_linux::sta::run(move |owner| {
        if let Err(e) = rf_linux::clipboard::clear(owner) {
            log::warn!("clipboard: {e:#}");
        }
        let _ = tx.send(rf_linux::clipboard::sequence());
    });
    let title = format!("{} {}", t!("Copying from archive:"), names(&paths));
    crate::status_center::start(cx, title, move |t| {
        let seq = rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap_or(0);
        let cancel = t.cancel.clone();
        let mut prog = crate::status_center::archive_progress_pub(&t);
        let real = match extract_items(&paths, &|| cancel.load(std::sync::atomic::Ordering::Relaxed), &mut prog) {
            Ok(r) => r,
            Err(e) if e.downcast_ref::<rf_archive::Cancelled>().is_some() => return Ok(false),
            Err(e) => return Err(e),
        };
        if rf_linux::clipboard::sequence() != seq {
            // the user copied something else in the meantime: keep that
            return Ok(true);
        }
        let (tx, rx) = std::sync::mpsc::channel();
        rf_linux::sta::run(move |owner| {
            let _ = tx.send(rf_linux::clipboard::set_files(owner, &real, rf_linux::fileops::Transfer::Copy));
        });
        rx.recv().map_err(|_| anyhow::anyhow!("pano"))??;
        Ok(true)
    });
}

/// Copies extracted for DirectLook: (archive, mtime, inner) → file. Moving through an archive
/// with the arrow keys must not extract the same member again and again.
static LOOK_COPIES: Mutex<Option<HashMap<(PathBuf, i64, PathBuf), PathBuf>>> = Mutex::new(None);

/// Members bigger than this are not extracted just because the selection passed over them.
const LOOK_FOLLOW_MAX: u64 = 64 << 20;

/// Sends a DirectLook message for `path`. An item inside an archive is extracted first (in the
/// background) and DirectLook gets the real file; `follow` (selection moved) skips big members.
pub fn look_send(path: PathBuf, size: u64, follow: bool) {
    use crate::look::ipc::{Msg, send};
    let msg = move |p: PathBuf| if follow { Msg::Follow(p) } else { Msg::Toggle(p) };
    if path.exists() || split(&path).is_none() {
        send(msg(path), !follow);
        return;
    }
    if follow && size > LOOK_FOLLOW_MAX {
        return;
    }
    std::thread::spawn(move || {
        if let Some(real) = real_copy(&path) {
            send(msg(real), !follow);
        }
    });
}

/// A real file for an item inside an archive: extracted once (blocking), then reused while the
/// archive is unchanged. `None` when it isn't in an archive or can't be extracted.
pub fn real_copy(path: &Path) -> Option<PathBuf> {
    let (archive, inner) = split(path)?;
    let key = (archive.clone(), mtime_ms(&archive), inner);
    if let Some(p) = LOOK_COPIES.lock().unwrap().as_ref().and_then(|m| m.get(&key).cloned()).filter(|p| p.exists()) {
        return Some(p);
    }
    match extract_items(&[path.to_path_buf()], &|| false, &mut |_| {}) {
        Ok(mut v) => {
            let p = v.pop()?;
            let mut g = LOOK_COPIES.lock().unwrap();
            let m = g.get_or_insert_with(HashMap::new);
            if m.len() > 256 {
                m.clear();
            }
            m.insert(key, p.clone());
            Some(p)
        }
        Err(e) => {
            log::warn!("archive item {path:?}: {e:#}");
            None
        }
    }
}

/// Members up to this size are extracted for the preview pane as the selection moves.
pub const PREVIEW_EXTRACT_MAX: u64 = LOOK_FOLLOW_MAX;

/// "a.txt" or "3 öğe" for a title.
fn names(paths: &[PathBuf]) -> String {
    match paths {
        [one] => one.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        _ => crate::i18n::items(paths.len()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A .zip file itself is not an item inside an archive (deleting it asked to delete ""
    /// from inside it); its entries are.
    #[test]
    fn an_archive_is_not_inside_itself() {
        let dir = std::env::temp_dir().join(format!("rf-av-inside-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let zip = dir.join("pack.zip");
        // an empty ZIP (its end record): the path rules look at the name and that it is a file
        let mut eocd = b"PK\x05\x06".to_vec();
        eocd.resize(22, 0);
        std::fs::write(&zip, eocd).unwrap();
        assert!(split(&zip).is_some_and(|(_, inner)| inner.as_os_str().is_empty()), "the root still splits");
        assert_eq!(split_inside(&zip), None);
        assert_eq!(split_inside(&zip.join("a.txt")), Some((zip.clone(), PathBuf::from("a.txt"))));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A.zip holds B.zip: B.zip opens like an archive on disk and an item inside it copies out; B.zip itself still
    /// copies out as the file it is. A folder inside an archive that is only named like an archive stays a folder.
    #[test]
    fn an_archive_inside_an_archive_opens_like_one_on_disk() {
        let base = std::env::temp_dir().join(format!("rf-av-nested-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let hello = base.join("hello.txt");
        std::fs::write(&hello, b"hello").unwrap();
        let inner = base.join("B.zip");
        rf_archive::compress(&[hello], &inner, rf_archive::Format::Zip, 5, &mut |_| {}, &|| false).unwrap();
        let top = base.join("top.txt");
        std::fs::write(&top, b"top").unwrap();
        let outer = base.join("A.zip");
        rf_archive::compress(&[inner, top], &outer, rf_archive::Format::Zip, 5, &mut |_| {}, &|| false).unwrap();

        let names = |es: Vec<Entry>| {
            let mut n = es.into_iter().map(|e| e.name.to_string()).collect::<Vec<_>>();
            n.sort();
            n
        };
        assert_eq!(names(list_inside(&outer, Path::new("")).unwrap()), ["B.zip", "top.txt"]);
        // the place A.zip/B.zip is read from the copy of B.zip and lists what B.zip holds
        let (real, rest) = resolved(outer.clone(), PathBuf::from("B.zip"));
        assert_ne!(real, outer);
        assert_eq!(rest, PathBuf::new());
        assert_eq!(names(list_inside(&real, &rest).unwrap()), ["hello.txt"]);
        // the copy is kept while the outer archive is unchanged
        assert_eq!(resolved(outer.clone(), PathBuf::from("B.zip")).0, real);
        assert_eq!(member_file(&outer.join("B.zip")), Some(real.clone()));
        // an item inside the nested archive copies out of it
        let got = extract_items(&[outer.join("B.zip").join("hello.txt")], &|| false, &mut |_| {}).unwrap();
        assert_eq!(std::fs::read(&got[0]).unwrap(), b"hello");
        // the nested archive itself copies out as a file
        let got = extract_items(&[outer.join("B.zip")], &|| false, &mut |_| {}).unwrap();
        assert_eq!(got[0].file_name().unwrap(), "B.zip");
        assert_eq!(names(list_inside(&got[0], Path::new("")).unwrap()), ["hello.txt"]);
        // edits land in the outer archive only at its own places
        assert!(nested_place(&outer, Path::new("B.zip")));
        assert!(nested_place(&outer, Path::new("B.zip").join("sub").as_path()));
        assert!(!nested_place(&outer, Path::new("")));
        assert!(!nested_place(&outer, Path::new("sub")));

        // a folder named like an archive is a folder of the outer archive
        let named = base.join("x.zip");
        std::fs::create_dir_all(&named).unwrap();
        std::fs::write(named.join("a.txt"), b"a").unwrap();
        let outer2 = base.join("C.zip");
        rf_archive::compress(&[named], &outer2, rf_archive::Format::Zip, 5, &mut |_| {}, &|| false).unwrap();
        let (real2, rest2) = resolved(outer2.clone(), PathBuf::from("x.zip"));
        assert_eq!((real2, rest2), (outer2.clone(), PathBuf::from("x.zip")));
        assert_eq!(names(list_inside(&outer2, Path::new("x.zip")).unwrap()), ["a.txt"]);
        assert!(!nested_place(&outer2, Path::new("x.zip")));
        assert_eq!(member_file(&outer2.join("x.zip")), None);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn extracts_just_the_items_asked_for() {
        let base = std::env::temp_dir().join(format!("rf-av-items-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let src = base.join("proje");
        std::fs::create_dir_all(src.join("alt")).unwrap();
        std::fs::write(src.join("a.txt"), b"a").unwrap();
        std::fs::write(src.join("alt").join("b.txt"), b"bbb").unwrap();
        std::fs::write(src.join("buyuk.bin"), vec![7u8; 300_000]).unwrap();
        let zip = base.join("arsiv.zip");
        rf_archive::compress(&[src.clone()], &zip, rf_archive::Format::Zip, 5, &mut |_| {}, &|| false).unwrap();

        let outside = base.join("dis.txt");
        std::fs::write(&outside, b"x").unwrap();
        let asked = vec![zip.join("proje").join("alt").join("b.txt"), outside.clone(), zip.join("proje").join("a.txt")];
        let got = extract_items(&asked, &|| false, &mut |_| {}).unwrap();
        assert_eq!(std::fs::read(&got[0]).unwrap(), b"bbb");
        assert_eq!(got[1], outside); // real files pass through
        assert_eq!(std::fs::read(&got[2]).unwrap(), b"a");
        // one folder for the archive, without the member nobody asked for
        let root = got[0].parent().unwrap().parent().unwrap().parent().unwrap();
        assert_eq!(got[2].parent().unwrap().parent().unwrap(), root);
        assert!(!root.join("proje").join("buyuk.bin").exists());

        // asking again gives a fresh copy (the first may be open in an app)
        let again = extract_items(&asked[..1], &|| false, &mut |_| {}).unwrap();
        assert_ne!(again[0], got[0]);
        assert!(extract_items(&[zip.join("yok.txt")], &|| false, &mut |_| {}).is_err());

        for p in [root.to_path_buf(), again[0].parent().unwrap().parent().unwrap().parent().unwrap().to_path_buf()] {
            let _ = std::fs::remove_dir_all(p);
        }
        let _ = std::fs::remove_dir_all(&base);
    }
}
