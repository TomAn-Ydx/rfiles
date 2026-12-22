//! The converter's document family in the app: Markdown / HTML / TXT into PDF and DOCX, DOCX / EPUB / ODT into text, Markdown and
//! HTML, pictures into a PDF, the pages of a PDF into pictures. The work is `rf_convert` (pure) and `rf_linux::convert_documents`
//! (decoding, poppler); this file is the Status Center jobs, the options dialogs and the menu's questions of which selection gets
//! which targets. Every job runs on a worker thread, shows its progress by files and can be cancelled.
//!
//! Ported from upstream rustyfiles. What a conversion could not keep (a DOCX's headers, say) is logged here: rfiles' Status
//! Center has no way to add it to a finished job's title.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use gpui_kit::{App, SharedString, Window};
use rf_convert::{DocFormat, PictureFormat, PictureOptions};

use crate::t;

/// The document targets a selection of files gets (`rf_convert::document_targets`): told by the names alone, like the picture ones.
pub fn doc_targets(items: &[PathBuf]) -> Vec<DocFormat> {
    let exts: Vec<String> = items.iter().map(|p| rf_convert::ext_of(p)).collect();
    rf_convert::document_targets(exts.iter().map(String::as_str))
}

/// Whether every item of the selection is a PDF (they turn into pictures, one a page).
pub fn all_pdf(items: &[PathBuf]) -> bool {
    !items.is_empty() && items.iter().all(|p| rf_convert::ext_of(p) == "pdf")
}

/// The picture formats the pages of a PDF can be written as.
pub const PAGE_FORMATS: [PictureFormat; 2] = [PictureFormat::Png, PictureFormat::Jpeg];

/// The dots an inch the options dialog offers for PDF pages (150 is the usual, and what a plain click uses).
const DPIS: [u32; 6] = [72, 96, 150, 200, 300, 600];
pub(crate) const QUALITIES: [u8; 6] = [60, 75, 85, 90, 95, 100];

/// The name of a job's files as the card shows it: the first and how many more.
pub(crate) fn named(paths: &[PathBuf]) -> String {
    let Some(first) = paths.first() else { return crate::i18n::items(0) };
    let name = rf_core::history::display_name(first);
    let name: String = if name.chars().count() > 44 { name.chars().take(43).chain(std::iter::once('…')).collect() } else { name };
    match paths.len() - 1 {
        0 => name,
        more => t!("{name} + {n} more").replace("{name}", &name).replace("{n}", &more.to_string()),
    }
}

/// What a job's worker found and the card says at its end.
struct Report {
    /// (the file, why it failed)
    failed: Vec<(String, String)>,
    /// What the conversions could not keep, said once each.
    notes: Vec<String>,
    /// Whether every file was begun (false: cancelled).
    complete: bool,
}

impl Report {
    fn new() -> Self {
        Report { failed: Vec::new(), notes: Vec::new(), complete: true }
    }

    fn note(&mut self, file: &str, many: bool, notes: &[String]) {
        for n in notes {
            let line = if many { format!("{file}: {n}") } else { n.clone() };
            if !self.notes.contains(&line) {
                self.notes.push(line);
            }
        }
    }
}

/// "3 file(s) could not be converted. The first: a.docx: why", the error a job ends with when some of its files failed.
pub(crate) fn failed_message(failed: &[(String, String)]) -> Option<String> {
    let (name, why) = failed.first()?;
    Some(t!("{n} file(s) could not be converted. The first: {name}: {why}").replace("{n}", &failed.len().to_string()).replace("{name}", name).replace("{why}", why))
}

/// Runs `work` as a Status Center job titled `title`. A failed file is said as for the pictures; what could not be kept is logged.
fn job(cx: &mut App, title: String, work: impl FnOnce(&Arc<rf_linux::fileops::Tracker>) -> anyhow::Result<Report> + Send + 'static) {
    crate::status_center::start_logo(cx, title.clone(), crate::status_center::CardLogo::Convert, move |t| {
        let report = work(&t)?;
        for n in &report.notes {
            log::info!("{title}: {n}");
        }
        match failed_message(&report.failed) {
            Some(m) => anyhow::bail!("{m}"),
            None => Ok(report.complete),
        }
    });
}

/// Document files into `format` (PDF, DOCX, or text from a DOCX / EPUB / ODT), each beside itself, one after another.
pub fn convert_documents(cx: &mut App, sources: Vec<PathBuf>, format: DocFormat) {
    let title = format!("{} {} → {}", t!("Converting:"), named(&sources), format.label());
    job(cx, title, move |t| {
        let mut report = Report::new();
        let n = sources.len() as u32;
        for (i, source) in sources.iter().enumerate() {
            if t.cancel.load(Ordering::Relaxed) {
                report.complete = false;
                break;
            }
            let name = rf_core::history::display_name(source);
            (t.on_progress)(n, i as u32, Some(name.clone()));
            match rf_convert::convert_document_file(source, format) {
                Ok(done) => report.note(&name, sources.len() > 1, &done.notes),
                Err(e) => {
                    log::warn!("convert to {}: {}: {e:#}", format.label(), source.display());
                    report.failed.push((name, format!("{e:#}")));
                }
            }
        }
        Ok(report)
    });
}

/// Pictures into a PDF: one file with a page a picture (`one_file`), or a PDF a picture.
pub fn convert_pictures_to_pdf(cx: &mut App, sources: Vec<PathBuf>, options: PictureOptions, one_file: bool) {
    let title = format!("{} {} → PDF", t!("Converting:"), named(&sources));
    job(cx, title, move |t| {
        let mut report = Report::new();
        let progress = |done: u32, total: u32, name: &str| (t.on_progress)(total, done, Some(name.to_string()));
        if one_file {
            match rf_linux::convert_documents::pictures_to_pdf(&sources, &options, &t.cancel, &progress) {
                Ok(Some(made)) => {
                    for (path, why) in &made.skipped {
                        log::warn!("convert to PDF: {}: {why}", path.display());
                    }
                    if let Some((path, why)) = made.skipped.first() {
                        // (the PDF was made of the others: the job succeeded, and the pictures left out are said as its error)
                        anyhow::bail!(
                            "{}",
                            t!("{n} picture(s) could not be read and are not in the PDF. The first: {name}: {why}")
                                .replace("{n}", &made.skipped.len().to_string())
                                .replace("{name}", &rf_core::history::display_name(path))
                                .replace("{why}", why)
                        );
                    }
                }
                Ok(None) => report.complete = false,
                Err(e) => report.failed.push((named(&sources), format!("{e:#}"))),
            }
        } else {
            let outcomes = rf_linux::convert_documents::pictures_to_pdfs(&sources, &options, &t.cancel, &progress);
            report.complete = outcomes.len() == sources.len();
            for o in outcomes {
                if let Err(e) = o.result {
                    log::warn!("convert to PDF: {}: {e:#}", o.source.display());
                    report.failed.push((rf_core::history::display_name(&o.source), format!("{e:#}")));
                }
            }
        }
        Ok(report)
    });
}

/// The pages of PDFs as pictures, one file a page, next to each PDF.
pub fn convert_pdf_pages(cx: &mut App, sources: Vec<PathBuf>, format: PictureFormat, options: PictureOptions, dpi: u32) {
    let title = format!("{} {} → {}", t!("Converting:"), named(&sources), format.label());
    job(cx, title, move |t| {
        let mut report = Report::new();
        let progress = |done: u32, total: u32, name: &str| (t.on_progress)(total, done, Some(name.to_string()));
        let outcomes = rf_linux::convert_documents::pdf_pages(&sources, format, &options, dpi, &t.cancel, &progress);
        report.complete = outcomes.len() == sources.len() && !t.cancel.load(Ordering::Relaxed);
        for o in outcomes {
            if let Err(e) = o.result {
                log::warn!("convert PDF to {}: {}: {e:#}", format.label(), o.source.display());
                report.failed.push((rf_core::history::display_name(&o.source), format!("{e:#}")));
            }
        }
        Ok(report)
    });
}

/// The dialog's title and the line under it: "Convert to PNG", "Selected: 3 items".
pub(crate) fn dialog_words(format: &str, n: usize) -> (String, String) {
    (t!("Convert to {format}").replace("{format}", format), format!("{}: {}", t!("Selected"), crate::i18n::items(n)))
}

fn cell(i: usize) -> std::rc::Rc<std::cell::Cell<usize>> {
    std::rc::Rc::new(std::cell::Cell::new(i))
}

/// Shift+click on a PDF's page format: the resolution (and the quality of JPEG pages) before it starts.
pub fn pdf_pages_options_dialog(items: Vec<PathBuf>, format: PictureFormat, window: &mut Window, cx: &mut App) {
    use crate::prompt::{Button, Choice, Kind};
    let (dpi, quality) = (cell(2), cell(3));
    let mut choices = vec![Choice { label: t!("Resolution").into(), options: DPIS.iter().map(|d| SharedString::from(format!("{d} dpi"))).collect(), selected: dpi.clone(), on_change: None }];
    if format.lossy() {
        choices.push(Choice { label: t!("Quality").into(), options: QUALITIES.iter().map(|q| SharedString::from(q.to_string())).collect(), selected: quality.clone(), on_change: None });
    }
    let (title, message) = dialog_words(format.label(), items.len());
    let go = Button::new(t!("Convert"), Kind::Primary, move |_, _, cx| {
        let (options, dpi) = pdf_pages_rows(dpi.get(), quality.get());
        convert_pdf_pages(cx, items.clone(), format, options, dpi);
        Ok(())
    });
    crate::prompt::show_with(title, Some(message), None, choices, vec![go, Button::cancel()], window, cx);
}

/// The PDF pages dialog's rows as options and a resolution.
fn pdf_pages_rows(dpi: usize, quality: usize) -> (PictureOptions, u32) {
    (PictureOptions { quality: QUALITIES.get(quality).copied().unwrap_or(90), ..Default::default() }, DPIS.get(dpi).copied().unwrap_or(150))
}

/// What a plain click on a PDF's page format uses: 150 dpi and the usual quality.
pub fn pdf_pages_defaults() -> (PictureOptions, u32) {
    (PictureOptions::default(), 150)
}

/// Shift+click on a picture selection's PDF row: the quality the photographs are kept at.
pub fn pictures_pdf_options_dialog(items: Vec<PathBuf>, one_file: bool, window: &mut Window, cx: &mut App) {
    use crate::prompt::{Button, Choice, Kind};
    let quality = cell(3);
    let choices = vec![Choice { label: t!("Quality").into(), options: QUALITIES.iter().map(|q| SharedString::from(q.to_string())).collect(), selected: quality.clone(), on_change: None }];
    let (title, message) = dialog_words("PDF", items.len());
    let go = Button::new(t!("Convert"), Kind::Primary, move |_, _, cx| {
        let options = PictureOptions { quality: QUALITIES.get(quality.get()).copied().unwrap_or(90), ..Default::default() };
        convert_pictures_to_pdf(cx, items.clone(), options, one_file);
        Ok(())
    });
    crate::prompt::show_with(title, Some(message), None, choices, vec![go, Button::cancel()], window, cx);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> PathBuf {
        PathBuf::from(s)
    }

    #[test]
    fn the_menu_gets_the_targets_that_make_sense() {
        assert_eq!(doc_targets(&[p("a.md"), p("b.txt")]), [DocFormat::Pdf, DocFormat::Docx]);
        assert_eq!(doc_targets(&[p("a.DOCX")]), [DocFormat::Pdf, DocFormat::Txt, DocFormat::Md, DocFormat::Html]);
        assert_eq!(doc_targets(&[p("a.epub"), p("b.odt")]), [DocFormat::Pdf, DocFormat::Txt, DocFormat::Md, DocFormat::Html]);
        assert_eq!(doc_targets(&[p("a.md"), p("b.docx")]), [DocFormat::Pdf], "the one thing both can become");
        assert!(doc_targets(&[p("a.png")]).is_empty());
        assert!(doc_targets(&[]).is_empty());
        assert!(all_pdf(&[p("a.pdf"), p("B.PDF")]));
        assert!(!all_pdf(&[p("a.pdf"), p("b.txt")]));
        assert!(!all_pdf(&[]));
    }

    #[test]
    fn what_could_not_be_kept_is_said_once_with_the_file_when_there_are_many() {
        let mut r = Report::new();
        r.note("a.docx", true, &["headers are not carried".to_string()]);
        r.note("b.docx", true, &["headers are not carried".to_string()]);
        r.note("a.docx", true, &["headers are not carried".to_string()]);
        assert_eq!(r.notes, ["a.docx: headers are not carried", "b.docx: headers are not carried"]);
        let mut one = Report::new();
        one.note("a.docx", false, &["x".to_string()]);
        assert_eq!(one.notes, ["x"]);
    }

    #[test]
    fn the_pdf_pages_rows_are_options() {
        assert_eq!(pdf_pages_rows(2, 3).1, 150, "the rows as the dialog opens: what a plain click does");
        assert_eq!(pdf_pages_rows(5, 0), (PictureOptions { quality: 60, ..Default::default() }, 600));
        assert_eq!(pdf_pages_rows(99, 99).1, 150);
    }
}
