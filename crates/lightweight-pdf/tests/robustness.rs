//! Documents that once crashed the renderer, lost content or produced a
//! broken PDF — end to end, with the bundled fonts.

use lightweight_pdf::*;
use lightweight_pdf_test_support as support;

const REGULAR: &[u8] = include_bytes!("../assets/fonts/SourceSans3-Regular.ttf");

fn document() -> Document {
    Document::new(PageFormat::A4).margin(Margin::all(40.0))
}

#[test]
fn clipped_text_with_umlauts_reports_a_warning() {
    let mut doc = document();
    doc.add(
        Text::new("Lieferung an Frau Grüüüüüüüüüüüün in der Straße nach Köln")
            .width(60.0)
            .height(14.0),
    );
    let (_, warnings) = doc.render_with_diagnostics().expect("should render");
    assert!(warnings.iter().any(|w| w.kind == LayoutWarningKind::TextClipped));
}

#[test]
fn an_address_taller_than_a_label_keeps_all_its_lines() {
    let mut doc = Document::new(PageFormat::Custom(200.0, 100.0)).margin(Margin::all(10.0));
    doc.add(Text::new("Max Mustermann\nMusterweg 1\n12345 Ort").size(24.0));
    let bytes = doc.render().expect("should render");
    assert_eq!(support::page_count(&bytes).unwrap(), 2);
    let text = support::pdftotext(&bytes).unwrap();
    for line in ["Max Mustermann", "Musterweg 1", "12345 Ort"] {
        assert!(text.contains(line), "missing {line:?} in {text}");
    }
}

#[test]
fn a_list_of_sixty_items_is_complete() {
    let mut doc = document();
    doc.add((1..=60).fold(List::new(), |list, i| list.numbered(Text::new(format!("Punkt {i}")))));
    let (bytes, warnings) = doc.render_with_diagnostics().expect("should render");
    assert!(warnings.is_empty(), "unexpected warnings: {warnings:?}");
    let text = support::pdftotext(&bytes).unwrap();
    assert!((1..=60).all(|i| text.contains(&format!("Punkt {i}"))), "got: {text}");
}

#[test]
fn metadata_and_bookmarks_keep_their_umlauts() {
    let mut doc = document().title("Rechnung für Müller").author("Jörg Größe");
    doc.add(Text::new("Übersicht der Beträge").heading1());
    let bytes = doc.render().expect("should render");
    let info = support::pdfinfo(&bytes).unwrap();
    assert!(info.contains("Rechnung für Müller") && info.contains("Jörg Größe"), "got: {info}");
    let bookmark: String = "Übersicht der Beträge".encode_utf16().map(|unit| format!("{unit:04X}")).collect();
    let raw = String::from_utf8_lossy(&bytes);
    assert!(raw.contains(&format!("/Title <FEFF{bookmark}>")), "bookmark title is not UTF-16");
}

#[test]
fn bookmark_titles_do_not_depend_on_how_the_heading_wraps() {
    let mut doc = document();
    doc.add(
        Text::new("Donau\u{AD}dampfschifffahrts\u{AD}gesellschaft\r\nim Jahr 1829")
            .heading1()
            .width(150.0),
    );
    let bytes = doc.render().expect("should render");
    let raw = String::from_utf8_lossy(&bytes);
    assert!(raw.contains("/Title (Donaudampfschifffahrtsgesellschaft im Jahr 1829)"));
}

#[test]
fn a_header_text_taller_than_its_band_shows_the_lines_that_fit() {
    let mut doc = document().header(Header::new(20.0, |_| Text::new("Zeile A\nZeile B").into()));
    doc.add(Text::new("Inhalt"));
    let (bytes, warnings) = doc.render_with_diagnostics().expect("should render");
    assert!(warnings.iter().any(|w| w.kind == LayoutWarningKind::HeaderFooterOverflow));
    let text = support::pdftotext(&bytes).unwrap();
    assert!(text.contains("Zeile A") && !text.contains("Zeile B"), "got: {text}");
}

#[test]
fn rich_text_puts_no_space_before_punctuation() {
    let normal = TextStyle::default();
    let bold = TextStyle::default().font(FontKey::SANS_BOLD);
    let mut doc = document();
    doc.add(Text::rich([
        Span::new("Betrag: ", normal),
        Span::new("100,00", bold),
        Span::new(", zahlbar (", normal),
        Span::new("sofort", bold),
        Span::new(").", normal),
    ]));
    let text = support::pdftotext(&doc.render().expect("should render")).unwrap();
    assert!(text.contains("Betrag: 100,00, zahlbar (sofort)."), "got: {text}");
}

#[test]
fn windows_line_breaks_and_tabs_draw_nothing() {
    let mut doc = document();
    doc.add(Text::new("Max Mustermann\r\nMusterweg 1\r\nSpalte\tB"));
    let (bytes, warnings) = doc.render_with_diagnostics().expect("should render");
    assert!(warnings.is_empty(), "unexpected warnings: {warnings:?}");
    let mut plain = document();
    plain.add(Text::new("Max Mustermann\nMusterweg 1\nSpalte B"));
    assert_eq!(bytes, plain.render().expect("should render"));
}

#[test]
fn a_single_custom_font_is_enough_for_a_list() {
    let brand = FontKey::custom("Brand Sans (Neu)");
    let mut fonts = FontRegistry::empty();
    fonts.register(brand, REGULAR).expect("valid font");
    let mut doc = document();
    doc.add(Text::new("Titel").font(brand));
    doc.add(List::new().bullet(Text::new("Punkt").font(brand)));
    let bytes = doc.render_with_fonts(&fonts).expect("should render");
    // The key's spaces and parentheses must not break the PDF either.
    let (ok, log) = support::qpdf_check(&bytes).unwrap();
    assert!(ok, "qpdf check failed: {log}");
}

#[test]
fn an_unregistered_font_is_an_error_not_a_panic() {
    let mut fonts = FontRegistry::empty();
    fonts.register(FontKey::custom("brand"), REGULAR).expect("valid font");
    let mut doc = document();
    doc.add(Text::new("Text in der Standardschrift"));
    assert!(matches!(
        doc.render_with_fonts(&fonts),
        Err(RenderError::MissingFont(FontKey::SANS_REGULAR))
    ));
}
