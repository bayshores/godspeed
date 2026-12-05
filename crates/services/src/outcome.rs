//! How a service call ends when it cannot finish: a refusal whose text the learner sees, or an
//! unexpected internal error.

/// Why a service call did not finish.
#[derive(Debug, PartialEq)]
pub enum Stop {
	Refuse(String),
	Throw(String),
}

impl From<String> for Stop {
	fn from(message: String) -> Stop {
		Stop::Throw(message)
	}
}

pub(crate) type Outcome<T> = Result<T, Stop>;

pub(crate) fn refuse<T>(error: impl Into<String>) -> Outcome<T> {
	Err(Stop::Refuse(error.into()))
}
