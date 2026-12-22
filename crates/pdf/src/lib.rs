//! PDF reading through pdfium on one dedicated thread: text, shape, search, extracts and page images.
//!
//! Every call is a method on [`Pdf`] (`app.pdf`), named after the TypeScript function it replaces:
//! `text`, `pdf_extract`, `pdf_probe`, `pdf_shape`, `pdf_info`, `pdf_search`, `render_pdf_pages`.
//! `ops::parse_page_spec` and `ops::parse_int` are the free functions.

mod info;
mod kept_pages;
mod open;

pub mod ops;
pub mod piece;
pub mod recolor;
pub mod render;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;
pub mod text;
pub mod worker;
mod written;

pub use info::{PdfInfo, may_hold_broken_formulas};
pub use open::LOCKED;
pub use ops::{PdfSearchHit, PdfShape};
pub use piece::{FindWords, Found, Piece};
pub use kept_pages::with_kept_pages;
pub use render::{PageCrop, RenderedPdfPage};
pub use text::WRITTEN_LEAD;
pub use worker::{Pdf, may_open_later};
