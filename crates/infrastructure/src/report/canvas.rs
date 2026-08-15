//! Low-level PDF drawing: page geometry, color and unit primitives, and the flowing `Canvas`.

use std::mem;

use printpdf::{
    BuiltinFont, Color, Line, LinePoint, Mm, Op, PaintMode, PdfDocument, PdfFontHandle, PdfPage,
    PdfSaveOptions, Point, Polygon, PolygonRing, Pt, Rgb, TextItem, WindingOrder,
};

// A4 in millimetres, origin bottom-left.
const PAGE_W: f64 = 210.0;
const PAGE_H: f64 = 297.0;
pub(super) const MARGIN: f64 = 18.0;
pub(super) const CONTENT_W: f64 = PAGE_W - 2.0 * MARGIN;
const BOTTOM: f64 = MARGIN;
const TOP: f64 = PAGE_H - MARGIN;

fn rgb(r: f32, g: f32, b: f32) -> Rgb {
    Rgb {
        r,
        g,
        b,
        icc_profile: None,
    }
}

// printpdf's `Mm`/`Pt` wrap `f32`; our layout math is `f64`, so convert at the edge.
#[allow(clippy::cast_possible_truncation)]
fn mm(v: f64) -> Mm {
    Mm(v as f32)
}

#[allow(clippy::cast_possible_truncation)]
fn pt(v: f64) -> Pt {
    Pt(v as f32)
}

pub(super) fn ink() -> Rgb {
    rgb(0.13, 0.15, 0.18)
}
pub(super) fn muted() -> Rgb {
    rgb(0.45, 0.48, 0.52)
}
pub(super) fn accent() -> Rgb {
    rgb(0.21, 0.45, 0.85)
}
pub(super) fn success() -> Rgb {
    rgb(0.18, 0.6, 0.36)
}
pub(super) fn warning() -> Rgb {
    rgb(0.86, 0.6, 0.12)
}
pub(super) fn danger() -> Rgb {
    rgb(0.83, 0.27, 0.27)
}
pub(super) fn hairline() -> Rgb {
    rgb(0.82, 0.84, 0.87)
}

pub(super) fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_owned()
    } else {
        let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

#[allow(clippy::cast_possible_truncation)]
fn fmt_int(v: f64) -> String {
    format!("{}", v.round() as i64)
}

/// Accumulates page operations with a top-down flow cursor and simple pagination.
pub(super) struct Canvas {
    pages: Vec<Vec<Op>>,
    ops: Vec<Op>,
    pub(super) y: f64,
}

impl Canvas {
    pub(super) fn new() -> Self {
        Self {
            pages: Vec::new(),
            ops: Vec::new(),
            y: TOP,
        }
    }

    fn lp(x: f64, y: f64) -> LinePoint {
        LinePoint {
            p: Point::new(mm(x), mm(y)),
            bezier: false,
        }
    }

    pub(super) fn text(&mut self, x: f64, y: f64, size: f64, color: Rgb, s: &str) {
        self.ops.push(Op::StartTextSection);
        self.ops.push(Op::SetTextCursor {
            pos: Point::new(mm(x), mm(y)),
        });
        self.ops.push(Op::SetFont {
            font: PdfFontHandle::Builtin(BuiltinFont::Helvetica),
            size: pt(size),
        });
        self.ops.push(Op::SetLineHeight { lh: pt(size) });
        self.ops.push(Op::SetFillColor {
            col: Color::Rgb(color),
        });
        self.ops.push(Op::ShowText {
            items: vec![TextItem::Text(s.to_owned())],
        });
        self.ops.push(Op::EndTextSection);
    }

    fn rect(&mut self, x: f64, y: f64, w: f64, h: f64, fill: Rgb) {
        self.ops.push(Op::SetFillColor {
            col: Color::Rgb(fill),
        });
        self.ops.push(Op::DrawPolygon {
            polygon: Polygon {
                rings: vec![PolygonRing {
                    points: vec![
                        Self::lp(x, y),
                        Self::lp(x + w, y),
                        Self::lp(x + w, y + h),
                        Self::lp(x, y + h),
                    ],
                }],
                mode: PaintMode::Fill,
                winding_order: WindingOrder::NonZero,
            },
        });
    }

    pub(super) fn polyline(&mut self, pts: &[(f64, f64)], color: Rgb, thickness: f64) {
        if pts.len() < 2 {
            return;
        }
        self.ops.push(Op::SetOutlineColor {
            col: Color::Rgb(color),
        });
        self.ops.push(Op::SetOutlineThickness { pt: pt(thickness) });
        self.ops.push(Op::DrawLine {
            line: Line {
                points: pts.iter().map(|&(x, y)| Self::lp(x, y)).collect(),
                is_closed: false,
            },
        });
    }

    /// Push the current page and start a fresh one.
    fn page_break(&mut self) {
        let ops = mem::take(&mut self.ops);
        self.pages.push(ops);
        self.y = TOP;
    }

    /// Ensure `needed` mm of vertical space remain, else start a new page.
    /// Returns `true` when a page break fired.
    pub(super) fn ensure(&mut self, needed: f64) -> bool {
        if self.y - needed < BOTTOM {
            self.page_break();
            return true;
        }
        false
    }

    /// Drop the flow cursor by `dy` mm.
    pub(super) fn advance(&mut self, dy: f64) {
        self.y -= dy;
    }

    pub(super) fn finish(mut self, title: &str) -> Vec<u8> {
        if !self.ops.is_empty() {
            self.page_break();
        }
        let pages: Vec<PdfPage> = self
            .pages
            .into_iter()
            .map(|ops| PdfPage::new(mm(PAGE_W), mm(PAGE_H), ops))
            .collect();
        let mut doc = PdfDocument::new(title);
        doc.with_pages(pages)
            .save(&PdfSaveOptions::default(), &mut Vec::new())
    }

    pub(super) fn heading(&mut self, s: &str) {
        self.ensure(12.0);
        self.text(MARGIN, self.y, 20.0, ink(), s);
        self.advance(10.0);
    }

    pub(super) fn subheading(&mut self, s: &str) {
        self.ensure(10.0);
        self.advance(2.0);
        self.text(MARGIN, self.y, 13.0, accent(), s);
        self.advance(6.0);
        self.polyline(
            &[(MARGIN, self.y + 1.0), (MARGIN + CONTENT_W, self.y + 1.0)],
            hairline(),
            0.4,
        );
        self.advance(4.0);
    }

    pub(super) fn caption(&mut self, s: &str) {
        self.ensure(6.0);
        self.text(MARGIN, self.y, 9.0, muted(), s);
        self.advance(5.5);
    }

    /// A simple bar chart inside a fixed box; bars scaled to the max value.
    #[allow(clippy::cast_precision_loss)]
    pub(super) fn bar_chart(
        &mut self,
        data: &[(String, f64)],
        color: &Rgb,
        box_w: f64,
        box_h: f64,
    ) {
        self.ensure(box_h + 8.0);
        let x0 = MARGIN;
        let base = self.y - box_h;
        self.polyline(&[(x0, base), (x0 + box_w, base)], hairline(), 0.5);
        let max = data
            .iter()
            .map(|(_, v)| *v)
            .fold(0.0_f64, f64::max)
            .max(1.0);
        let n = data.len().max(1) as f64;
        let slot = box_w / n;
        let bar_w = slot * 0.55;
        for (i, (label, v)) in data.iter().enumerate() {
            let bx = x0 + i as f64 * slot + (slot - bar_w) / 2.0;
            let bh = box_h * (v / max);
            self.rect(bx, base, bar_w, bh, color.clone());
            self.text(bx, base + bh + 1.5, 7.0, ink(), &fmt_int(*v));
            self.text(
                x0 + i as f64 * slot + 1.0,
                base - 4.0,
                6.5,
                muted(),
                &truncate(label, 9),
            );
        }
        self.advance(box_h + 8.0);
    }

    /// Multi-series line chart inside a fixed box. `series` is (label, points, color).
    #[allow(clippy::cast_precision_loss)]
    pub(super) fn line_chart(
        &mut self,
        series: &[(&str, Vec<f64>, Rgb)],
        x_labels: &[String],
        box_w: f64,
        box_h: f64,
    ) {
        self.ensure(box_h + 12.0);
        let x0 = MARGIN;
        let base = self.y - box_h;
        self.polyline(&[(x0, base), (x0 + box_w, base)], hairline(), 0.5);
        self.polyline(&[(x0, base), (x0, base + box_h)], hairline(), 0.5);
        let max = series
            .iter()
            .flat_map(|(_, pts, _)| pts.iter().copied())
            .fold(0.0_f64, f64::max)
            .max(1.0);
        let n = x_labels.len().max(2);
        let step = box_w / (n - 1) as f64;
        for (_, pts, color) in series {
            let mapped: Vec<(f64, f64)> = pts
                .iter()
                .enumerate()
                .map(|(i, v)| (x0 + i as f64 * step, base + box_h * (v.max(0.0) / max)))
                .collect();
            self.polyline(&mapped, color.clone(), 1.2);
        }
        for (i, label) in x_labels.iter().enumerate() {
            if i % 2 == 0 {
                self.text(x0 + i as f64 * step - 2.0, base - 4.0, 6.0, muted(), label);
            }
        }
        self.advance(box_h + 12.0);
        let mut lx = x0;
        for (name, _, color) in series {
            self.rect(lx, self.y, 3.0, 3.0, color.clone());
            self.text(lx + 4.5, self.y, 7.5, muted(), name);
            lx += 4.5 + (name.len() as f64) * 1.7 + 6.0;
        }
        self.advance(6.0);
    }
}
