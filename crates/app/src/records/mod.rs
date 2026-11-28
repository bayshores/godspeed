//! Typed views of the services' records. The services hand out `gs_json::Json`; each page gets
//! structs holding only the fields some look shows, made here and nowhere else. A missing field
//! reads as empty or `None`, never as a panic.

pub(crate) mod deadlines;
pub(crate) mod feed;
pub(crate) mod progress;
pub(crate) mod spaces;

/// A read from the services: still waiting, its answer, or why it failed.
#[derive(Clone, Debug, Default)]
pub(crate) enum Read<T> {
	#[default]
	Waiting,
	Ready(T),
	Failed(String),
}

impl<T> Read<T> {
	pub(crate) fn ready(&self) -> Option<&T> {
		match self {
			Read::Ready(value) => Some(value),
			Read::Waiting | Read::Failed(_) => None,
		}
	}
}
