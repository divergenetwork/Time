//! A page of a list: `count` items, `after` one and `before` another.
//!
//! The rules:
//!
//! 1. **A list is in its order**, and a page is the items strictly
//!    between `after` and `before`, either absent.
//! 2. **Forward by default**: the first `count` items after `after`.
//!    With `before` and no `after`, the last `count` items before
//!    `before`, so a list is read backward a page at a time.
//! 3. **`count` is 1 to [`MOST`]**; [`DEFAULT`] where absent.
//! 4. **A page says whether there is more** before it and after it.

/// The most a page holds: rule 3.
pub const MOST: usize = 1000;

/// What a page holds where `count` is absent: rule 3.
pub const DEFAULT: usize = 100;

/// A page, and whether there is more on each side of it: rule 4.
#[derive(Debug, PartialEq, Eq)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub more_before: bool,
    pub more_after: bool,
}

/// `count`, checked: rule 3.
pub fn count(count: Option<usize>) -> Result<usize, String> {
    match count {
        None => Ok(DEFAULT),
        Some(count) if (1..=MOST).contains(&count) => Ok(count),
        Some(count) => Err(format!("`count` is from 1 to {MOST}, and {count} is not")),
    }
}

/// The page of `items`, which are in the order of `key`: rules 1, 2
/// and 4.
pub fn page<T, K: Ord>(items: Vec<T>, key: impl Fn(&T) -> K, after: Option<&K>, before: Option<&K>, count: usize) -> Page<T> {
    let total = items.len();
    let start = after.map_or(0, |after| items.partition_point(|item| key(item) <= *after));
    let end = before.map_or(total, |before| items.partition_point(|item| key(item) < *before)).max(start);
    let (from, to) = if before.is_some() && after.is_none() { (end.saturating_sub(count).max(start), end) } else { (start, (start + count).min(end)) };
    let items: Vec<T> = items.into_iter().skip(from).take(to - from).collect();
    Page { items, more_before: from > 0, more_after: to < total }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(after: Option<i64>, before: Option<i64>, count: usize) -> Page<i64> {
        page(vec![1, 2, 3, 4, 5], |id| *id, after.as_ref(), before.as_ref(), count)
    }

    #[test]
    fn forward_and_back() {
        assert_eq!(of(None, None, 2), Page { items: vec![1, 2], more_before: false, more_after: true });
        assert_eq!(of(Some(2), None, 2), Page { items: vec![3, 4], more_before: true, more_after: true });
        assert_eq!(of(None, Some(4), 2), Page { items: vec![2, 3], more_before: true, more_after: true });
        assert_eq!(of(Some(1), Some(4), 10), Page { items: vec![2, 3], more_before: true, more_after: true });
        assert!(count(Some(0)).is_err() && count(Some(1001)).is_err() && count(None) == Ok(DEFAULT));
    }
}
