//! The learner's terminal as a place to read and write a chat (Mac and Linux). The `chat` command,
//! typed in a folder of the learner's own, shows that folder's chat, served by the app already
//! running. So the teacher works beside the code, in the learner's own editor, on the same record
//! the window shows.

pub(crate) mod client;
mod live;
pub(crate) mod out;
mod plain;
pub(crate) mod server;
mod text;
mod tui;
mod wire;
