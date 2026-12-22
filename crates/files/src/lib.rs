//! Space files to text: office documents, EPUB books, captions, text sniffing, linked folder walks and fingerprints. The zip reader is also how a plugin zip is unpacked.

mod entities;
mod epub;
mod epub_lines;
pub mod fingerprint;
mod html_names;
mod inflate;
mod ioerr;
mod mathml;
pub mod office;
mod office_math;
mod raised;
mod smart_art;
mod symbol_font;
pub mod text;
pub mod walk;
mod word_lists;
mod word_notes;
pub mod zipfile;
