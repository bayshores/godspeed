//! A tap on the Force Touch trackpad, through `NSHapticFeedbackManager`'s default performer.

use objc2_app_kit::{NSHapticFeedbackManager, NSHapticFeedbackPattern, NSHapticFeedbackPerformanceTime, NSHapticFeedbackPerformer as _};

/// Taps the trackpad with the alignment pattern, the system's own feel for a thing falling into
/// place, the next time the screen is updated, so the tap lands with the frame that shows the snap. A Mac with no Force Touch trackpad, or with its haptic feedback turned off in System
/// Settings, does nothing, and AppKit reports no error either way.
pub(crate) fn snap() {
	NSHapticFeedbackManager::defaultPerformer().performFeedbackPattern_performanceTime(NSHapticFeedbackPattern::Alignment, NSHapticFeedbackPerformanceTime::DrawCompleted);
}
