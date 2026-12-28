use proptest::prelude::*;

use super::shell_sort;

proptest! {
    #[test]
    fn the_small_sort_orders_like_the_standard_one(
        mut items in prop::collection::vec((0u16..50, any::<u16>()), 0..300),
    ) {
        let mut expected = items.clone();
        expected.sort_unstable();
        shell_sort(&mut items, |item| *item);
        prop_assert_eq!(items, expected);
    }
}
