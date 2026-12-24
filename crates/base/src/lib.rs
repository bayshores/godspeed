//! What every part of the server shares: JavaScript-compatible text, number, date and regex
//! behavior, character references, raised and lowered text, formulas and table rows as text, the
//! words of a terminal's output, the app clock, ids, hashes, paths, the event bus, file helpers,
//! locks, the data folder's lock, the environment of the programs it starts, and the panic log of
//! the desktop apps.

pub mod backup;
pub mod base64;
pub mod child_env;
pub mod clock;
pub mod config;
pub mod crash;
pub mod data_lock;
pub mod encoding;
pub mod entities;
pub mod events;
pub mod fsx;
pub mod hash;
pub mod html_attr;
pub mod ids;
pub mod locale;
pub mod locks;
pub mod mathml;
pub mod num;
pub mod office_math;
pub mod posix;
pub mod raised;
pub mod re;
pub mod regexp;
pub mod table;
pub mod tasks;
pub mod terminal_text;
pub mod text;
pub mod time;
