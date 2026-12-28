//! Large PDF underlays (plan sets of hundreds of megabytes) and why one can't be loaded. The big
//! files are made here, padded to an exact size, and removed again.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::io::Write as _;
use std::path::{Path, PathBuf};

use draftcraft_engine::Session;
use draftcraft_engine::cmd::file::{IoHooks, PdfHooks, set_io, set_pdf_hooks};
use draftcraft_engine::doc::{EntityKind, Image, MAX_PDF_BYTES};
use serde_json::json;

fn hooks() {
    set_io(IoHooks {
        read: |b, name| draftcraft_io::read(b, name).map_err(|e| e.to_string()),
        write: |d, name| draftcraft_io::write(d, name).map_err(|e| e.to_string()),
        plot: None,
    });
    set_pdf_hooks(PdfHooks {
        pages: |b| draftcraft_io::pdf_read::pages(b).map_err(|e| e.to_string()),
        rasterize: |b, page, dpi| draftcraft_io::pdf_read::rasterize(b, page, dpi).map_err(|e| e.to_string()),
        rasterize_region: |b, page, ppp, r| draftcraft_io::pdf_read::rasterize_region(b, page, ppp, r).map_err(|e| e.to_string()),
        import: draftcraft_io::pdf_read::import_flat,
    });
}

/// A folder (with a space in its name) removed when the test ends, however it ends.
struct Folder(PathBuf);

impl Folder {
    fn new(tag: &str) -> Folder {
        let dir = std::env::temp_dir().join(format!("draftcraft pdf size {} {tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Folder(dir)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A valid two-page PDF (US Letter, then A4 landscape) of exactly `size` bytes: the size is made
/// up by a stream no page uses, written a block at a time.
fn write_pdf(path: &Path, size: usize) {
    let content = "q 2 w 0 0 1 RG 72 72 m 144 72 l S Q";
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R 5 0 R] /Count 2 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R >>".to_string(),
        format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 842 595] /Contents 4 0 R >>".to_string(),
    ];
    let mut head = "%PDF-1.4\n".to_string();
    let mut offsets = Vec::new();
    for (i, o) in objects.iter().enumerate() {
        offsets.push(head.len());
        head.push_str(&format!("{} 0 obj\n{o}\nendobj\n", i + 1));
    }
    offsets.push(head.len());
    let open = |padding: usize| format!("6 0 obj\n<< /Length {padding:010} >>\nstream\n");
    let close = "\nendstream\nendobj\n";
    let tail = |xref: usize| {
        let mut t = "xref\n0 7\n0000000000 65535 f \n".to_string();
        for off in &offsets {
            t.push_str(&format!("{off:010} 00000 n \n"));
        }
        t.push_str(&format!("trailer\n<< /Size 7 /Root 1 0 R >>\nstartxref\n{xref:010}\n%%EOF\n"));
        t
    };
    let fixed = head.len() + open(0).len() + close.len() + tail(0).len();
    let padding = size.checked_sub(fixed).expect("too small a size");
    let mut file = std::fs::File::create(path).unwrap();
    file.write_all(head.as_bytes()).unwrap();
    file.write_all(open(padding).as_bytes()).unwrap();
    let block = vec![b' '; 1 << 20];
    let mut left = padding;
    while left > 0 {
        let n = left.min(block.len());
        file.write_all(&block[..n]).unwrap();
        left -= n;
    }
    file.write_all(close.as_bytes()).unwrap();
    file.write_all(tail(head.len() + open(padding).len() + padding + close.len()).as_bytes()).unwrap();
    drop(file);
    assert_eq!(std::fs::metadata(path).unwrap().len(), size as u64);
}

fn underlays(s: &Session) -> Vec<Image> {
    s.doc()
        .unwrap()
        .model
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Image(i) if i.underlay.is_some() => Some(i.clone()),
            _ => None,
        })
        .collect()
}

/// A saved drawing `plan.dwg` in `dir`, current in the returned session.
fn drawing(dir: &Path) -> (Session, PathBuf) {
    let dwg = dir.join("plan.dwg");
    let mut s = Session::new();
    s.execute("saveas", &json!({ "path": dwg.to_string_lossy() })).unwrap();
    (s, dwg)
}

fn reopen(dwg: &Path) -> Session {
    let mut s = Session::new();
    s.execute("open", &json!({ "path": dwg.to_string_lossy() })).unwrap();
    s
}

/// Attach two pages of a `size`-byte PDF by a relative path, clip and turn one, save, reopen.
fn round_trip(size: usize, tag: &str) {
    hooks();
    let dir = Folder::new(tag);
    write_pdf(&dir.0.join("Drawings.pdf"), size);
    let (mut s, dwg) = drawing(&dir.0);
    let path = r".\Drawings.pdf";
    let first = s.execute("pdfattach", &json!({ "path": path, "page": 2, "at": [5, 6], "scale": 2, "rotation": 30 })).unwrap();
    s.execute("pdfclip", &json!({ "handle": first["handle"], "rectangle": [[5, 6], [10, 12]] })).unwrap();
    s.execute("pdfattach", &json!({ "path": path, "page": 1, "at": [100, 0], "scale": 1 })).unwrap();
    let before = underlays(&s);
    s.execute("qsave", &json!({})).unwrap();
    drop(s);

    let s = reopen(&dwg);
    let after = underlays(&s);
    assert_eq!(after.len(), 2, "{:?}", s.log);
    for (a, b) in after.iter().zip(&before) {
        assert_eq!(a.path, path);
        assert_eq!(a.underlay.as_ref().unwrap().page, b.underlay.as_ref().unwrap().page);
        for (got, want) in [(a.insert, b.insert), (a.u, b.u), (a.v, b.v)] {
            assert!((got - want).len() < 1e-9, "{got:?} {want:?}");
        }
        let (got, want) = (&a.underlay.as_ref().unwrap().clip, &b.underlay.as_ref().unwrap().clip);
        assert_eq!(got.len(), want.len());
        assert!(got.iter().zip(want).all(|(g, w)| (*g - *w).len() < 1e-9), "{got:?} {want:?}");
        assert!(s.doc().unwrap().rasters.get(&a.raster_key()).is_some(), "the page is drawn: {:?}", s.log);
    }
    assert!(!after[0].underlay.as_ref().unwrap().clip.is_empty());
}

/// The reported defect: a plan set over 256 MB was "file not found".
#[test]
fn a_pdf_over_256_mb_attaches_saves_and_reopens() {
    round_trip(257 << 20, "over 256");
}

/// Writes and reads about 2 GB a file and needs over 2 GB of free memory:
/// `cargo test -p draftcraft-engine --test pdf_underlay_size -- --ignored --test-threads=1`.
#[test]
#[ignore = "needs gigabytes of disk and memory"]
fn a_pdf_just_under_the_limit_round_trips() {
    round_trip(MAX_PDF_BYTES - 1, "under");
}

#[test]
#[ignore = "needs gigabytes of disk and memory"]
fn a_pdf_at_the_limit_round_trips() {
    round_trip(MAX_PDF_BYTES, "at");
}

/// Refused by its length alone, so the file is never read.
#[test]
fn a_pdf_over_the_limit_says_it_is_too_large() {
    hooks();
    let dir = Folder::new("too large");
    let file = std::fs::File::create(dir.0.join("Drawings.pdf")).unwrap();
    file.set_len(MAX_PDF_BYTES as u64 + 1).unwrap();
    drop(file);
    let (mut s, _) = drawing(&dir.0);
    for command in ["pdfattach", "pdfunderlay.pages", "pdfimport"] {
        let said = s.execute(command, &json!({ "path": "Drawings.pdf" })).unwrap_err().to_string();
        assert!(said.contains("larger than 2000 MB"), "{command}: {said}");
    }
}

#[test]
fn a_missing_and_a_damaged_pdf_are_told_apart() {
    hooks();
    let dir = Folder::new("errors");
    std::fs::write(dir.0.join("damaged.pdf"), b"%PDF-1.4\nnothing else").unwrap();
    std::fs::write(dir.0.join("notes.pdf"), b"not a PDF at all").unwrap();
    std::fs::create_dir(dir.0.join("folder.pdf")).unwrap();
    let (mut s, _) = drawing(&dir.0);
    let cases = [
        ("gone.pdf", "file not found"),
        ("damaged.pdf", "damaged or not a valid PDF"),
        ("notes.pdf", "not a PDF file"),
        ("folder.pdf", "not a file"),
        (r"\\192.0.2.1\share\plan.pdf", "the path is on another computer"),
    ];
    for (path, why) in cases {
        let said = s.execute("pdfattach", &json!({ "path": path })).unwrap_err().to_string();
        assert!(said.contains(why), "{path}: {said}");
    }
}

/// Opening a drawing whose PDF can't be loaded says why, and keeps the underlay.
#[test]
fn opening_says_why_an_underlay_is_not_shown() {
    hooks();
    let dir = Folder::new("open");
    let pdf = dir.0.join("Drawings.pdf");
    write_pdf(&pdf, 4096);
    let (mut s, dwg) = drawing(&dir.0);
    s.execute("pdfattach", &json!({ "path": "Drawings.pdf" })).unwrap();
    s.execute("qsave", &json!({})).unwrap();

    std::fs::File::options().write(true).open(&pdf).unwrap().set_len(MAX_PDF_BYTES as u64 + 1).unwrap();
    let s = reopen(&dwg);
    assert_eq!(underlays(&s).len(), 1);
    assert!(s.log.iter().any(|l| l.contains("Drawings.pdf: the file is larger than 2000 MB")), "{:?}", s.log);

    std::fs::remove_file(&pdf).unwrap();
    let s = reopen(&dwg);
    assert_eq!(underlays(&s).len(), 1);
    assert!(s.log.iter().any(|l| l.contains("Drawings.pdf: file not found")), "{:?}", s.log);
}

/// A file that is there but can't be read is not "not found". Another program holding it without
/// sharing is what Windows users meet; elsewhere, a file without read permission.
#[cfg(any(windows, unix))]
#[test]
fn a_pdf_that_cannot_be_read_is_not_reported_missing() {
    hooks();
    let dir = Folder::new("locked");
    let pdf = dir.0.join("Drawings.pdf");
    write_pdf(&pdf, 4096);
    #[cfg(windows)]
    let _held = {
        use std::os::windows::fs::OpenOptionsExt as _;
        std::fs::OpenOptions::new().read(true).share_mode(0).open(&pdf).unwrap()
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&pdf, std::fs::Permissions::from_mode(0o000)).unwrap();
        // Root reads it all the same.
        if std::fs::File::open(&pdf).is_ok() {
            return;
        }
    }
    let (mut s, _) = drawing(&dir.0);
    let said = s.execute("pdfattach", &json!({ "path": "Drawings.pdf" })).unwrap_err().to_string();
    assert!(said.contains("can't be read") || said.contains("permission denied"), "{said}");
}
