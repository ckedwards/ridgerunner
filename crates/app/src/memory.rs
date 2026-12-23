//! When a hidden page is dropped to free its memory, as browsers drop tabs
//! left unused: after half an hour hidden, or sooner when the machine runs
//! low. The page most recently shown is kept, and so is one with something
//! typed into it, which a reload would lose.

use std::time::Duration;

/// How long a page stays loaded while hidden.
pub const IDLE: Duration = Duration::from_secs(30 * 60);

/// The pages to drop, by index, of pages given as how long each has been
/// hidden (`None` while on screen) and whether something was typed into it.
/// `low` is whether memory is: then the page hidden longest goes, if none
/// has been hidden half an hour.
pub fn pages_to_drop(pages: &[(Option<Duration>, bool)], low: bool) -> Vec<usize> {
    let shown = pages.iter().any(|(hidden, _)| hidden.is_none());
    let latest = (!shown)
        .then(|| (0..pages.len()).min_by_key(|&i| pages[i].0))
        .flatten();
    let candidates: Vec<(usize, Duration)> = (pages.iter().enumerate())
        .filter(|&(i, &(_, typed))| !typed && Some(i) != latest)
        .filter_map(|(i, &(hidden, _))| hidden.map(|h| (i, h)))
        .collect();
    let idle: Vec<usize> = (candidates.iter())
        .filter(|&&(_, h)| h >= IDLE)
        .map(|&(i, _)| i)
        .collect();
    if !idle.is_empty() || !low {
        return idle;
    }
    (candidates.iter().max_by_key(|&&(_, h)| h))
        .map(|&(i, _)| vec![i])
        .unwrap_or_default()
}

/// Whether the machine is low on memory: less than a tenth of it available.
/// Only Linux is asked; elsewhere hidden pages go only by time.
pub fn low() -> bool {
    #[cfg(target_os = "linux")]
    {
        std::fs::read_to_string("/proc/meminfo").is_ok_and(|info| low_in(&info))
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}

/// Whether `/proc/meminfo`'s text says memory is low.
#[cfg(any(target_os = "linux", test))]
fn low_in(meminfo: &str) -> bool {
    let field = |name: &str| {
        (meminfo.lines())
            .find_map(|line| line.strip_prefix(name)?.strip_prefix(':'))
            .and_then(|rest| rest.split_whitespace().next()?.parse::<u64>().ok())
    };
    match (field("MemTotal"), field("MemAvailable")) {
        (Some(total), Some(available)) => available < total / 10,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: Duration = Duration::from_secs(60);

    #[test]
    fn a_page_hidden_half_an_hour_goes_unless_typed_into() {
        let pages = [
            (None, false),
            (Some(31 * MIN), false),
            (Some(45 * MIN), true),
            (Some(5 * MIN), false),
        ];
        assert_eq!(pages_to_drop(&pages, false), vec![1]);
    }

    #[test]
    fn the_page_last_shown_stays_when_none_is_on_screen() {
        let pages = [(Some(40 * MIN), false), (Some(35 * MIN), false)];
        assert_eq!(pages_to_drop(&pages, false), vec![0]);
    }

    #[test]
    fn low_memory_drops_the_page_hidden_longest() {
        let pages = [
            (None, false),
            (Some(2 * MIN), false),
            (Some(9 * MIN), false),
            (Some(20 * MIN), true),
        ];
        assert_eq!(pages_to_drop(&pages, true), vec![2]);
        assert_eq!(pages_to_drop(&pages, false), Vec::<usize>::new());
    }

    #[test]
    fn memory_is_low_under_a_tenth_available() {
        let info = |available: u64| {
            format!("MemTotal:       16000000 kB\nMemFree: 1 kB\nMemAvailable:   {available} kB\n")
        };
        assert!(low_in(&info(1_500_000)));
        assert!(!low_in(&info(1_700_000)));
        assert!(!low_in("MemTotal: 100 kB\n"));
    }
}
