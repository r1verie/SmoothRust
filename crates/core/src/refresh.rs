//! Refresh rates of a screen: which ones to offer, and which one is meant.

/// As many as fit next to each other.
const MOST: usize = 6;

/// What Windows lists, each once and the lowest first. 59 stands for 59.94 Hz, 119 for 119.88: next to
/// 60 and 120 they only confuse, unless one of them is on.
pub fn offered(mut rates: Vec<u32>, now: u32) -> Vec<u32> {
    rates.push(now);
    // 0 and 1 mean "whatever the hardware does".
    rates.retain(|r| *r > 1);
    rates.sort_unstable();
    rates.dedup();
    let all = rates.clone();
    rates.retain(|r| *r == now || !all.contains(&(r + 1)));
    // The lowest, the highest and the one that is on always stay.
    while rates.len() > MOST {
        let i = if rates[1] == now { 2 } else { 1 };
        rates.remove(i);
    }
    rates
}

/// The rate to set when `wanted` is asked for: the highest that is not above it. 0 asks for the highest of all.
pub fn pick(wanted: u32, rates: &[u32]) -> Option<u32> {
    let top = rates.iter().copied().max();
    if wanted == 0 {
        return top;
    }
    rates.iter().copied().filter(|r| *r <= wanted).max().or(rates.iter().copied().min())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn doubles_go_unless_they_are_on() {
        let all = vec![119, 120, 165, 180, 200, 59, 60, 60];
        assert_eq!(offered(all.clone(), 200), [60, 120, 165, 180, 200]);
        assert_eq!(offered(all, 59), [59, 60, 120, 165, 180, 200]);
        assert_eq!(offered(vec![0, 1], 0), [0u32; 0]);
    }
    #[test]
    fn a_long_list_keeps_its_ends_and_the_one_that_is_on() {
        let v = offered(vec![24, 30, 50, 60, 75, 100, 120, 144, 240], 30);
        assert_eq!(v.len(), 6);
        assert!([24, 30, 240].iter().all(|r| v.contains(r)));
    }
    #[test]
    fn what_a_screen_cannot_do_becomes_the_next_best() {
        let v = [60, 120, 240];
        assert_eq!([pick(0, &v), pick(60, &v), pick(165, &v), pick(48, &v)], [Some(240), Some(60), Some(120), Some(60)]);
        assert_eq!(pick(60, &[]), None);
    }
}
