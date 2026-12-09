//! `Qr` element: renders as vector paths (`re` + `f`), no image XObject.

use lightweight_pdf::*;
use lightweight_pdf_test_support as support;

fn render(doc: &Document) -> (Vec<u8>, String) {
    let (bytes, warnings) = doc.render_with_diagnostics().expect("render should succeed");
    assert!(warnings.is_empty(), "unexpected layout warnings: {warnings:?}");
    let decompressed = support::decompressed(&bytes).unwrap();
    let content = String::from_utf8_lossy(&decompressed).into_owned();
    (bytes, content)
}

#[test]
fn qr_renders_as_vector_rectangles_not_an_image() {
    let mut doc = Document::new(PageFormat::A4).margin(Margin::all(40.0));
    doc.add(Text::new("Zahlen per QR"));
    doc.add(Qr::new("https://example.com/pay/12345").size(100.0).color(Color::rgb(0, 0, 128)));

    let (bytes, content) = render(&doc);
    let (ok, log) = support::qpdf_check(&bytes).unwrap();
    assert!(ok, "qpdf --check failed:\n{log}");

    assert!(
        !String::from_utf8_lossy(&bytes).contains("/Subtype /Image"),
        "QR must not be a raster image"
    );
    assert!(content.contains("0 0 0.502 rg"), "dark modules use the configured colour");
    let re_ops = content.matches(" re").count();
    assert!(re_ops > 30, "expected many module rectangles, got {re_ops}");
    assert!(content.contains("\nf\n"), "modules are filled as one path");
}

#[test]
fn background_covers_the_quiet_zone_and_ecc_changes_the_code() {
    let render_with = |ecc| {
        let mut doc = Document::new(PageFormat::A4);
        doc.add(Qr::new("HELLO WORLD").ecc(ecc).background(Color::rgb(255, 255, 0)));
        render(&doc).1
    };
    let low = render_with(QrEcc::Low);
    let high = render_with(QrEcc::High);
    assert!(low.contains("1 1 0 rg"), "background fill present");
    assert_ne!(low, high);
}
