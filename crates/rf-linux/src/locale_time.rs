//! The user's locale's short date and time formats (LC_ALL, LC_TIME or LANG, as `date +%x` writes them), for Settings'
//! "the system's format" date pattern.
//!
//! Adapted from upstream rustyfiles (c7113f51 by denfry). Read through a locale object of its own (`newlocale` and
//! `nl_langinfo_l`): `setlocale` would change the whole process, under threads that are already running.

use std::sync::OnceLock;

/// The locale's formats as a date pattern (`dd.mm.yyyy hh:mm`), read once; `None` for the C locale, a locale that isn't
/// installed, or a format a pattern can't say (see [`rf_core::format::pattern_from_strftime`]).
pub fn date_pattern() -> Option<&'static str> {
    static PATTERN: OnceLock<Option<String>> = OnceLock::new();
    PATTERN
        .get_or_init(|| locale_formats().and_then(|(d, t)| rf_core::format::pattern_from_strftime(&d, &t)))
        .as_deref()
}

/// D_FMT and T_FMT of the locale the environment names for LC_TIME.
fn locale_formats() -> Option<(String, String)> {
    // SAFETY: `newlocale` gets a valid C string and no base locale. `nl_langinfo_l` is given the locale it returned, which
    // is freed only after both strings it points into were copied out.
    unsafe {
        let loc = libc::newlocale(libc::LC_TIME_MASK, c"".as_ptr(), std::ptr::null_mut());
        if loc.is_null() {
            return None;
        }
        let item = |what| {
            let p = libc::nl_langinfo_l(what, loc);
            (!p.is_null()).then(|| std::ffi::CStr::from_ptr(p).to_string_lossy().into_owned())
        };
        let formats = item(libc::D_FMT).zip(item(libc::T_FMT));
        libc::freelocale(loc);
        formats
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_locale_is_read_without_touching_the_process() {
        // (whatever this machine's locale is: reading it must not fail or panic, and gives a valid pattern or none)
        if let Some(p) = super::date_pattern() {
            assert!(rf_core::format::parse_date_pattern(p).is_ok(), "{p}");
        }
        assert!(super::locale_formats().is_some(), "even the C locale has formats");
    }
}
