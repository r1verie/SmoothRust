//! Row heights and where a row sits.

use crate::*;

/// The height (logical px) of a row.
pub(crate) fn row_height(_: &Row) -> i32 {
    ROW_H
}

/// The top (logical px, from the top of the rows) of each row; the last value is the total height.
pub(crate) fn row_tops(rows: &[Row]) -> Vec<i32> {
    let mut tops = Vec::with_capacity(rows.len() + 1);
    let mut y = 0;
    tops.push(0);
    for r in rows {
        y += row_height(r);
        tops.push(y);
    }
    tops
}

/// The top (logical px) of row `i`; the total height when `i` is past the last row.
pub(crate) fn row_top(rows: &[Row], i: usize) -> i32 {
    rows.iter().take(i).map(row_height).sum()
}

/// The row under `y` (device px), scrolled by `scroll` (device px), when the rows start at `top` (device px).
pub(crate) fn row_at(rows: &[Row], y: i32, top: i32, scroll: i32, p: &dyn Fn(i32) -> i32) -> Option<usize> {
    if y < top {
        return None;
    }
    let y = y + scroll - top;
    let i = row_tops(rows).partition_point(|&t| p(t) <= y).checked_sub(1)?;
    (i < rows.len()).then_some(i)
}

/// The most the rows of a page can be scrolled (logical px) in a client area `ch` px high (logical px).
pub(crate) fn max_scroll(rows: &[Row], ch: i32) -> i32 {
    let total: i32 = rows.iter().map(row_height).sum();
    (ROWS_TOP + total + 24 - ch).max(0)
}

