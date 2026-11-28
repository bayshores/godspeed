//! Page state, with no look in it.

pub(crate) mod home;

/// Where the window is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Place {
	Home,
	/// The lesson page: the lesson fixture with its writing box, and the plugins and demo above it.
	Lesson,
}
