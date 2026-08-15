//! PDF report rendering via printpdf (low-level Op API, built-in fonts only).

mod canvas;
mod labels;
mod print_pdf;

pub use print_pdf::PrintPdfReportRenderer;
