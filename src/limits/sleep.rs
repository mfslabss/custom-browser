//! Which tabs to put to sleep. Kept apart from the tabs themselves (in `browser.rs`) so
//! the rules are easy to read and test.

use std::time::{Duration, Instant};

/// What the sleep rules need to know about one tab.
#[derive(Debug, Clone, Copy)]
pub struct TabState {
    /// The tab's page is loaded (it is not asleep already).
    pub awake: bool,
    /// The tab is the one on screen. It never sleeps.
    pub selected: bool,
    /// The page is playing sound or video. It never sleeps, so music keeps playing.
    pub playing: bool,
    /// When the tab was last on screen.
    pub last_seen: Instant,
}

/// The indexes of the tabs to put to sleep now: every tab not seen for `sleep_after`, then
/// the ones seen longest ago until at most `max_awake` stay awake.
pub fn tabs_to_sleep(
    tabs: &[TabState],
    now: Instant,
    max_awake: Option<usize>,
    sleep_after: Option<Duration>,
) -> Vec<usize> {
    let mut asleep = Vec::new();
    // Tabs that may sleep, oldest first.
    let mut candidates: Vec<usize> = (0..tabs.len())
        .filter(|&i| tabs[i].awake && !tabs[i].selected && !tabs[i].playing)
        .collect();
    candidates.sort_by_key(|&i| tabs[i].last_seen);

    if let Some(after) = sleep_after {
        candidates.retain(|&i| {
            let idle = now.saturating_duration_since(tabs[i].last_seen) >= after;
            if idle {
                asleep.push(i);
            }
            !idle
        });
    }
    if let Some(max_awake) = max_awake {
        let awake = tabs.iter().filter(|t| t.awake).count() - asleep.len();
        let extra = awake.saturating_sub(max_awake);
        asleep.extend(candidates.into_iter().take(extra));
    }
    asleep.sort_unstable();
    asleep
}

/// The one tab to put to sleep to bring the browser's memory down, if any: the awake tab
/// seen longest ago that is not on screen and not playing sound or video.
pub fn tab_to_sleep_for_memory(tabs: &[TabState]) -> Option<usize> {
    (0..tabs.len())
        .filter(|&i| tabs[i].awake && !tabs[i].selected && !tabs[i].playing)
        .min_by_key(|&i| tabs[i].last_seen)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab(now: Instant, seen_secs_ago: u64) -> TabState {
        TabState {
            awake: true,
            selected: false,
            playing: false,
            last_seen: now - Duration::from_secs(seen_secs_ago),
        }
    }

    #[test]
    fn oldest_tabs_sleep_past_the_limit() {
        let now = Instant::now();
        let mut tabs = vec![tab(now, 50), tab(now, 10), tab(now, 30), tab(now, 0)];
        tabs[3].selected = true;
        assert_eq!(tabs_to_sleep(&tabs, now, Some(2), None), vec![0, 2]);
        assert_eq!(
            tabs_to_sleep(&tabs, now, Some(4), None),
            Vec::<usize>::new()
        );
        assert_eq!(tabs_to_sleep(&tabs, now, None, None), Vec::<usize>::new());
    }

    #[test]
    fn memory_sleeps_the_oldest_allowed_tab_only() {
        let now = Instant::now();
        let mut tabs = vec![tab(now, 50), tab(now, 90), tab(now, 30), tab(now, 0)];
        tabs[3].selected = true;
        tabs[1].playing = true;
        assert_eq!(tab_to_sleep_for_memory(&tabs), Some(0));
        tabs[0].awake = false;
        assert_eq!(tab_to_sleep_for_memory(&tabs), Some(2));
        tabs[2].awake = false;
        assert_eq!(tab_to_sleep_for_memory(&tabs), None);
    }

    #[test]
    fn idle_tabs_sleep_after_a_while() {
        let now = Instant::now();
        let mut tabs = vec![tab(now, 600), tab(now, 60), tab(now, 900)];
        tabs[1].selected = true;
        let after = Some(Duration::from_secs(300));
        assert_eq!(tabs_to_sleep(&tabs, now, None, after), vec![0, 2]);
    }

    #[test]
    fn selected_playing_and_sleeping_tabs_are_left_alone() {
        let now = Instant::now();
        let mut tabs = vec![tab(now, 900), tab(now, 800), tab(now, 700), tab(now, 0)];
        tabs[0].awake = false;
        tabs[1].playing = true;
        tabs[3].selected = true;
        // Three tabs are awake, one may sleep, and only tab 2 is allowed to.
        assert_eq!(tabs_to_sleep(&tabs, now, Some(1), None), vec![2]);
        let after = Some(Duration::from_secs(60));
        assert_eq!(tabs_to_sleep(&tabs, now, None, after), vec![2]);
    }
}
