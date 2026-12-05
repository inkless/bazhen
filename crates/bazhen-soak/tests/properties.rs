//! What holds of the slope fit and the percentile over any readings.

use std::cmp::Ordering;

use bazhen_soak::judge::{percentile, theil_sen};
use proptest::prelude::*;

/// Points on the line `y = slope * x + offset`, at distinct whole x.
fn line() -> impl Strategy<Value = (i32, Vec<(f64, f64)>)> {
    (
        -100..100_i32,
        -100..100_i32,
        prop::collection::btree_set(0..1_000_i32, 5..40),
    )
        .prop_map(|(slope, offset, xs)| {
            let points = xs
                .into_iter()
                .map(|x| (f64::from(x), f64::from(slope * x + offset)))
                .collect();
            (slope, points)
        })
}

fn count(n: usize) -> f64 {
    u32::try_from(n).map_or(f64::INFINITY, f64::from)
}

proptest! {
    #[test]
    fn fits_the_slope_of_points_on_a_line_whichever_one_is_moved_off_it(
        (slope, mut points) in line(),
        moved in any::<prop::sample::Index>(),
        to in -1e9..1e9_f64,
    ) {
        prop_assert_eq!(theil_sen(&points).partial_cmp(&f64::from(slope)), Some(Ordering::Equal));
        let at = moved.index(points.len());
        points[at].1 = to;
        prop_assert_eq!(theil_sen(&points).partial_cmp(&f64::from(slope)), Some(Ordering::Equal));
    }

    #[test]
    fn takes_the_reading_at_the_nearest_rank(
        values in prop::collection::vec(-1e6..1e6_f64, 1..200),
        p in 1..=100_u32,
    ) {
        let found = percentile(&values, f64::from(p));
        let share = f64::from(p) / 100.0 * count(values.len());
        let at_most = count(values.iter().filter(|v| **v <= found).count());
        let below = count(values.iter().filter(|v| **v < found).count());
        prop_assert!(values.contains(&found));
        prop_assert!(at_most >= share, "{at_most} of {} at most {found}", values.len());
        prop_assert!(below < share, "{below} of {} below {found}", values.len());
    }
}
