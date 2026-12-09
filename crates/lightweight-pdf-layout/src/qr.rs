//! `Qr` layout: encodes the data into a module matrix and sizes the
//! square. Drawing (one filled rectangle per run of dark modules) is the
//! facade's job.

use crate::geometry::{Constraints, Rect, Size};
use crate::layoutable::{LayoutCtx, LayoutResult, Layoutable};
use crate::render_node::RenderNode;
use crate::warnings::{LayoutWarning, LayoutWarningKind};
use lightweight_pdf_core::{Qr, QrEcc};
use qrcodegen::{QrCode, QrCodeEcc, QrSegment, Version};
use std::sync::Arc;

/// Encodes `qr.data` at exactly `qr.ecc` (no silent level boost). `None`
/// when the data does not fit the largest QR version at that level.
fn encode(qr: &Qr) -> Option<QrCode> {
    let ecc = match qr.ecc {
        QrEcc::Low => QrCodeEcc::Low,
        QrEcc::Medium => QrCodeEcc::Medium,
        QrEcc::Quartile => QrCodeEcc::Quartile,
        QrEcc::High => QrCodeEcc::High,
    };
    let segments = QrSegment::make_segments(&qr.data);
    QrCode::encode_segments_advanced(&segments, ecc, Version::MIN, Version::MAX, None, false).ok()
}

/// Side length in points: the requested size, shrunk to the box.
fn side(qr: &Qr, max_width: f32, max_height: f32) -> f32 {
    let mut side = qr.size.max(0.0);
    if max_width.is_finite() {
        side = side.min(max_width.max(0.0));
    }
    if max_height.is_finite() {
        side = side.min(max_height.max(0.0));
    }
    side
}

impl Layoutable for Qr {
    fn measure(&self, _ctx: &LayoutCtx, constraints: Constraints) -> Size {
        let s = side(self, constraints.max_width, constraints.max_height);
        Size { width: s, height: s }
    }

    fn layout(&self, _ctx: &LayoutCtx, area: Rect, warnings: &mut Vec<LayoutWarning>, page: usize) -> LayoutResult {
        let Some(code) = encode(self) else {
            warnings.push(LayoutWarning {
                kind: LayoutWarningKind::ContentOverflow,
                page,
                element_hint: "Qr: data too long for a QR code at this error-correction level".to_string(),
            });
            return LayoutResult::Fit(RenderNode::Empty);
        };
        let dim = code.size() as usize;
        let mut modules = Vec::with_capacity(dim * dim);
        for y in 0..dim as i32 {
            for x in 0..dim as i32 {
                modules.push(code.get_module(x, y));
            }
        }
        let s = side(self, area.width, area.height);
        let node = RenderNode::Qr {
            area: Rect {
                x: area.x,
                y: area.y,
                width: s,
                height: s,
            },
            modules: Arc::from(modules),
            dim,
            quiet: self.quiet_zone as usize,
            color: self.color,
            background: self.common.background,
            alt: self.alt.clone(),
        };
        LayoutResult::Fit(node)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::font_resolver::{FontMetrics, FontResolver};
    use lightweight_pdf_core::FontKey;

    struct M;
    impl FontMetrics for M {
        fn advance(&self, _ch: char) -> f32 {
            500.0
        }
        fn ascent(&self) -> f32 {
            800.0
        }
        fn descent(&self) -> f32 {
            -200.0
        }
    }
    struct R;
    impl FontResolver for R {
        fn metrics(&self, _key: FontKey) -> &dyn FontMetrics {
            &M
        }
    }

    fn run(qr: &Qr, w: f32, h: f32) -> (RenderNode, Vec<LayoutWarning>) {
        let ctx = LayoutCtx::new(&R);
        let mut warnings = Vec::new();
        let area = Rect {
            x: 10.0,
            y: 20.0,
            width: w,
            height: h,
        };
        match qr.layout(&ctx, area, &mut warnings, 0) {
            LayoutResult::Fit(n) => (n, warnings),
            LayoutResult::Split { .. } => panic!("qr never splits"),
        }
    }

    #[test]
    fn square_of_requested_size_with_a_version_1_matrix() {
        let (node, warnings) = run(&Qr::new("HELLO").size(80.0), 500.0, 500.0);
        assert!(warnings.is_empty());
        let RenderNode::Qr {
            area, dim, quiet, modules, ..
        } = node
        else {
            panic!("expected Qr node");
        };
        assert_eq!((area.x, area.y, area.width, area.height), (10.0, 20.0, 80.0, 80.0));
        assert_eq!((dim, quiet, modules.len()), (21, 4, 21 * 21));
        // Finder pattern: top-left module is dark.
        assert!(modules[0]);
    }

    #[test]
    fn shrinks_to_the_available_box() {
        let (node, _) = run(&Qr::new("x").size(200.0), 120.0, 50.0);
        let RenderNode::Qr { area, .. } = node else { panic!() };
        assert_eq!((area.width, area.height), (50.0, 50.0));
    }

    #[test]
    fn higher_error_correction_needs_a_bigger_matrix() {
        let data = "https://example.com/a/rather/long/path?with=query&and=more";
        let dim = |ecc| match run(&Qr::new(data).ecc(ecc), 500.0, 500.0).0 {
            RenderNode::Qr { dim, .. } => dim,
            _ => panic!(),
        };
        assert!(dim(QrEcc::High) > dim(QrEcc::Low));
    }

    #[test]
    fn oversized_data_warns_and_draws_nothing() {
        let (node, warnings) = run(&Qr::new("a".repeat(8000)), 500.0, 500.0);
        assert!(matches!(node, RenderNode::Empty));
        assert_eq!(warnings.len(), 1);
        assert_eq!(warnings[0].kind, LayoutWarningKind::ContentOverflow);
    }

    #[test]
    fn measure_is_the_square_side() {
        let c = Constraints {
            max_width: 60.0,
            max_height: f32::INFINITY,
        };
        let s = Qr::new("x").size(100.0).measure(&LayoutCtx::new(&R), c);
        assert_eq!((s.width, s.height), (60.0, 60.0));
    }
}
