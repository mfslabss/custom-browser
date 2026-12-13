//! Page zoom steps for Ctrl (Cmd on a Mac) with +, - and 0.
//!
//! Servo does the zooming itself (`WebView::set_page_zoom`): text and layout grow, as in
//! other browsers. This only picks the next size, from the same list of steps Chrome and
//! Firefox use, so pressing + and then - always comes back to where you were.

/// Zoom levels, as a fraction of normal size.
const LEVELS: [f32; 15] = [
    0.25, 0.33, 0.5, 0.67, 0.75, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0,
];

/// Which way to zoom.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ZoomStep {
    In,
    Out,
    /// Back to normal size.
    Reset,
}

impl ZoomStep {
    /// The zoom level after this step, starting from `current`.
    pub fn apply(self, current: f32) -> f32 {
        // A little slack, so a level Servo hands back slightly rounded still counts.
        const SLACK: f32 = 0.01;
        match self {
            ZoomStep::Reset => 1.0,
            ZoomStep::In => LEVELS
                .into_iter()
                .find(|&level| level > current + SLACK)
                .unwrap_or(LEVELS[LEVELS.len() - 1]),
            ZoomStep::Out => LEVELS
                .into_iter()
                .rev()
                .find(|&level| level < current - SLACK)
                .unwrap_or(LEVELS[0]),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_through_the_levels() {
        assert_eq!(ZoomStep::In.apply(1.0), 1.1);
        assert_eq!(ZoomStep::Out.apply(1.0), 0.9);
        assert_eq!(ZoomStep::Out.apply(ZoomStep::In.apply(1.0)), 1.0);
        assert_eq!(ZoomStep::Reset.apply(2.5), 1.0);
    }

    #[test]
    fn stops_at_the_ends() {
        assert_eq!(ZoomStep::In.apply(3.0), 3.0);
        assert_eq!(ZoomStep::Out.apply(0.25), 0.25);
    }

    #[test]
    fn snaps_odd_levels_to_the_next_step() {
        assert_eq!(ZoomStep::In.apply(1.03), 1.1);
        assert_eq!(ZoomStep::Out.apply(1.03), 1.0);
    }
}
