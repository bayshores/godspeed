//! Reading the teacher's text: GPUI Kit's Markdown view with the math, source marks, code-block
//! Copy key and line numbers, C++ highlights and find the lesson page needs.

mod band;
pub(crate) mod cite;
mod code_copy;
mod code_lines;
mod diagram;
pub(crate) mod diagram_render;
mod find;
mod highlight;
mod kept;
mod marks;
mod math_nodes;
mod repair;
mod spans;
mod table_bars;
mod tags;
mod teacher_text;
#[cfg(all(test, target_os = "macos"))]
mod teacher_text_tests;
mod tex_scan;

pub(crate) use code_copy::COPIED_FOR;
pub(crate) use diagram::enlarged_diagram;
pub(crate) use highlight::install_cpp_highlights;
pub(crate) use marks::has_marks;
pub(crate) use math_nodes::{column_width, fitted_math, has_math, math_line, math_line_within, one_line_math, width_sensor};
pub(crate) use find::{Lights, lights, places};
pub(crate) use spans::paragraphs;
pub(crate) use repair::repair_math_for_display;
pub(crate) use tags::has_tags;
pub(crate) use teacher_text::{DiagramOpened, FoundAgain, Reveal, SourceHovered, SourceOpened, TeacherText, reveal_in};
