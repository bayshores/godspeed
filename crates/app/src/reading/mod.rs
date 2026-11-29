//! Reading the teacher's text: GPUI Kit's Markdown view with the math, source marks and find the
//! lesson page needs.

mod cite;
mod find;
mod math_nodes;
mod teacher_text;

pub(crate) use math_nodes::math_line;
pub(crate) use teacher_text::{FoundAgain, SourceOpened, TeacherText, reveal_in};
