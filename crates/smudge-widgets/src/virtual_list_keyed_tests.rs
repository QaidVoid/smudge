mod scrolling {
    use std::cell::Cell;
    use std::rc::Rc;

    use smudge_core::element::Element;
    use smudge_core::geometry::{Point, Rect};
    use smudge_core::input::InputEvent;
    use smudge_core::reactive::{RenderEffect, RwSignal, prelude::*};
    use smudge_core::semantics::Role;
    use smudge_core::style::px;
    use smudge_core::widget::panel;
    use smudge_test::Harness;

    use crate::{ListScroll, ScrollExt, ScrollView, virtual_list_keyed_with_scroll};

    fn fixed_list(
        items: RwSignal<Rc<[u64]>>,
        reveal: Option<RwSignal<Option<u64>>>,
        scroll: &ListScroll,
    ) -> Element<ScrollView> {
        virtual_list_keyed_with_scroll(
            move || items.get(),
            |item| *item,
            40.0,
            |item| {
                panel()
                    .height(px(40.0))
                    .role(Role::Group)
                    .accessible_label(format!("Key {item}"))
            },
            reveal,
            scroll,
        )
        .height(px(480.0))
    }

    fn row_bounds(harness: &mut Harness, key: u64) -> Rect {
        let label = format!("Key {key}");
        harness
            .app()
            .semantics_nodes()
            .into_iter()
            .find(|node| node.label.as_deref() == Some(label.as_str()))
            .expect("the requested row is mounted")
            .bounds
    }

    #[test]
    fn rows_that_replace_the_marker_row_at_the_top_move_nothing_in_view() {
        let marker = 1_000;
        let items = RwSignal::new(Rc::<[u64]>::from(
            std::iter::once(marker).chain(10..40).collect::<Vec<_>>(),
        ));
        let scroll = ListScroll::new();
        let list = {
            let items = items.clone();
            let scroll = scroll.clone();
            move || fixed_list(items.clone(), None, &scroll)
        };
        let mut harness = Harness::new(640.0, 480.0, 1.0, list);
        harness.frame();
        harness.settle();
        let before = row_bounds(&mut harness, 10);

        items.set(Rc::from(
            std::iter::once(marker + 1).chain(0..40).collect::<Vec<_>>(),
        ));
        harness.frame();
        harness.settle();

        assert_eq!(row_bounds(&mut harness, 10), before);
    }

    #[test]
    fn wheel_scrolling_updates_the_handle_and_tracked_readers() {
        let items = RwSignal::new(Rc::from((0..100).collect::<Vec<u64>>()));
        let scroll = ListScroll::new();
        let observed_offset = Rc::new(Cell::new(-1.0));
        let observed_viewport = Rc::new(Cell::new(-1.0));
        let offset_reads = Rc::new(Cell::new(0));
        let mut harness = Harness::new(640.0, 480.0, 1.0, {
            let scroll = scroll.clone();
            let observed_offset = Rc::clone(&observed_offset);
            let observed_viewport = Rc::clone(&observed_viewport);
            let offset_reads = Rc::clone(&offset_reads);
            move || {
                let reader = scroll.clone();
                RenderEffect::new(move || {
                    observed_offset.set(reader.offset());
                    offset_reads.set(offset_reads.get() + 1);
                });
                let reader = scroll.clone();
                RenderEffect::new(move || observed_viewport.set(reader.viewport()));
                fixed_list(items, None, &scroll)
            }
        });
        assert_eq!(scroll.viewport(), 0.0);
        assert_eq!(observed_viewport.get(), 0.0);
        harness.frame();
        harness.settle();
        assert_eq!(scroll.viewport(), 480.0);
        assert_eq!(observed_viewport.get(), 480.0);
        assert_eq!(scroll.offset(), 0.0);
        let reads_before = offset_reads.get();

        harness.move_to(Point { x: 320.0, y: 240.0 });
        harness.event(InputEvent::Wheel {
            delta: Point { x: 0.0, y: 125.0 },
        });
        harness.frame();
        harness.settle();

        assert_eq!(scroll.offset(), 125.0);
        assert_eq!(observed_offset.get(), 125.0);
        assert!(offset_reads.get() > reads_before);
        let row = row_bounds(&mut harness, 3);
        assert_eq!(row.y0, -5.0);
        assert_eq!(row.y1, 35.0);

        let reads_settled = offset_reads.get();
        harness.frame();
        harness.frame();
        assert_eq!(offset_reads.get(), reads_settled);
    }

    #[test]
    fn fraction_seek_mounts_its_target_in_one_frame_and_keeps_its_anchor() {
        let items: Rc<[u64]> = Rc::from((0..1000).collect::<Vec<_>>());
        let scroll = ListScroll::new();
        let mut harness = Harness::new(640.0, 480.0, 1.0, {
            let scroll = scroll.clone();
            move || {
                virtual_list_keyed_with_scroll(
                    move || Rc::clone(&items),
                    |item| *item,
                    40.0,
                    |item| {
                        panel()
                            .height(px(80.0))
                            .role(Role::Group)
                            .accessible_label(format!("Key {item}"))
                    },
                    None,
                    &scroll,
                )
                .height(px(480.0))
            }
        });
        harness.frame();
        harness.settle();
        let before_extent = scroll.extent();
        let wanted = 0.75 * (before_extent - scroll.viewport());
        assert!(harness.app().semantics_nodes().iter().all(|node| {
            node.label
                .as_deref()
                .and_then(|label| label.strip_prefix("Key "))
                .and_then(|key| key.parse::<u64>().ok())
                .is_none_or(|key| key < 500)
        }));

        scroll.seek_fraction(0.75);
        harness.frame();

        assert_eq!(scroll.offset(), wanted);
        let target = harness
            .app()
            .semantics_nodes()
            .into_iter()
            .find_map(|node| {
                let key = node
                    .label
                    .as_deref()?
                    .strip_prefix("Key ")?
                    .parse::<u64>()
                    .ok()?;
                (node.bounds.y0 <= 0.0 && node.bounds.y1 > 0.0).then_some((key, node.bounds))
            })
            .expect("the distant fraction target covers the viewport top in the seek frame");
        assert!(target.0 > 500);
        assert_eq!(target.1.height(), 80.0);

        for _ in 0..3 {
            harness.frame();
            assert_eq!(row_bounds(&mut harness, target.0), target.1);
        }
        harness.settle();
        assert!(scroll.extent() > before_extent);
        assert!(scroll.offset() > wanted);
        assert_eq!(row_bounds(&mut harness, target.0), target.1);
    }

    #[test]
    fn offsets_and_fractions_clamp_invalid_values_to_the_scrollable_range() {
        let items = RwSignal::new(Rc::from((0..100).collect::<Vec<u64>>()));
        let scroll = ListScroll::new();
        let mut harness = Harness::new(640.0, 480.0, 1.0, {
            let scroll = scroll.clone();
            move || fixed_list(items, None, &scroll)
        });
        harness.frame();
        harness.settle();
        assert_eq!(scroll.extent(), 4000.0);
        let max = 3520.0;

        for (requested, expected) in [
            (-10.0, 0.0),
            (40_000.0, max),
            (f32::NAN, 0.0),
            (f32::INFINITY, max),
            (f32::NEG_INFINITY, 0.0),
            (125.0, 125.0),
        ] {
            scroll.seek(requested);
            harness.frame();
            assert_eq!(scroll.offset(), expected, "offset request {requested:?}");
            if expected == 0.0 {
                assert_eq!(row_bounds(&mut harness, 0).y0, 0.0);
            } else if expected == max {
                assert_eq!(row_bounds(&mut harness, 99).y1, 480.0);
            }
        }

        for (requested, expected) in [
            (-0.25, 0.0),
            (2.0, max),
            (f32::NAN, 0.0),
            (f32::INFINITY, max),
            (f32::NEG_INFINITY, 0.0),
            (0.25, 880.0),
            (1.0, max),
            (0.0, 0.0),
        ] {
            scroll.seek_fraction(requested);
            harness.frame();
            assert_eq!(scroll.offset(), expected, "fraction request {requested:?}");
            if expected == 0.0 {
                assert_eq!(row_bounds(&mut harness, 0).y0, 0.0);
            } else if expected == max {
                assert_eq!(row_bounds(&mut harness, 99).y1, 480.0);
            } else {
                assert_eq!(row_bounds(&mut harness, 22).y0, 0.0);
            }
        }
    }

    #[test]
    fn only_the_last_seek_in_a_frame_applies_across_request_kinds() {
        let items = RwSignal::new(Rc::from((0..100).collect::<Vec<u64>>()));
        let scroll = ListScroll::new();
        let mut harness = Harness::new(640.0, 480.0, 1.0, {
            let scroll = scroll.clone();
            move || fixed_list(items, None, &scroll)
        });
        harness.frame();
        harness.settle();

        scroll.seek_fraction(1.0);
        scroll.seek(800.0);
        harness.frame();
        assert_eq!(scroll.offset(), 800.0);
        assert_eq!(row_bounds(&mut harness, 20).y0, 0.0);

        scroll.seek(1200.0);
        scroll.seek_fraction(0.25);
        harness.frame();
        assert_eq!(scroll.offset(), 880.0);
        assert_eq!(row_bounds(&mut harness, 22).y0, 0.0);

        scroll.seek(100.0);
        scroll.seek(1600.0);
        harness.frame();
        assert_eq!(scroll.offset(), 1600.0);
        assert_eq!(row_bounds(&mut harness, 40).y0, 0.0);
    }

    #[test]
    fn startup_seeks_wait_for_measurement_and_only_the_last_request_applies() {
        let items = RwSignal::new(Rc::from((0..100).collect::<Vec<u64>>()));
        let scroll = ListScroll::new();
        scroll.seek(800.0);
        scroll.seek_fraction(0.25);
        scroll.seek(1200.0);
        scroll.seek_fraction(0.75);
        let mut harness = Harness::new(640.0, 480.0, 1.0, {
            let scroll = scroll.clone();
            move || fixed_list(items, None, &scroll)
        });
        assert_eq!(scroll.viewport(), 0.0);
        harness.frame();
        harness.frame();

        assert_eq!(scroll.offset(), 2640.0);
        assert_eq!(row_bounds(&mut harness, 66).y0, 0.0);
        harness.settle();
        assert_eq!(scroll.offset(), 2640.0);
    }

    #[test]
    fn seeks_while_empty_stay_pending_until_items_arrive_and_last_seek_wins() {
        let items: RwSignal<Rc<[u64]>> = RwSignal::new(Rc::from([]));
        let scroll = ListScroll::new();
        let mut harness = Harness::new(640.0, 480.0, 1.0, {
            let scroll = scroll.clone();
            let items = items.clone();
            move || fixed_list(items, None, &scroll)
        });
        harness.frame();
        harness.settle();
        assert_eq!(scroll.extent(), 0.0);
        scroll.seek_fraction(0.25);
        harness.frame();
        scroll.seek(1600.0);
        harness.frame();
        scroll.seek_fraction(0.75);
        for _ in 0..3 {
            harness.frame();
            assert_eq!(scroll.offset(), 0.0);
        }

        items.set(Rc::from((0..100).collect::<Vec<_>>()));
        harness.frame();

        assert_eq!(scroll.offset(), 2640.0);
        assert_eq!(row_bounds(&mut harness, 66).y0, 0.0);
        harness.settle();
        assert_eq!(scroll.offset(), 2640.0);
    }

    #[test]
    fn seeking_away_releases_following_and_seeking_the_end_does_not_reenable_it() {
        let items = RwSignal::new(Rc::from((0..100).collect::<Vec<u64>>()));
        let following = RwSignal::new(true);
        let scroll = ListScroll::new();
        let mut harness = Harness::new(640.0, 480.0, 1.0, {
            let scroll = scroll.clone();
            let items = items.clone();
            let following = following.clone();
            move || fixed_list(items, None, &scroll).follow_end(following)
        });
        harness.frame();
        harness.settle();
        assert!(following.get());
        assert_eq!(row_bounds(&mut harness, 99).y1, 480.0);

        scroll.seek(800.0);
        harness.frame();
        assert!(!following.get());
        assert_eq!(scroll.offset(), 800.0);
        assert_eq!(row_bounds(&mut harness, 20).y0, 0.0);
        items.set(Rc::from((0..120).collect::<Vec<_>>()));
        for _ in 0..3 {
            harness.frame();
            assert!(!following.get());
            assert_eq!(scroll.offset(), 800.0);
            assert_eq!(row_bounds(&mut harness, 20).y0, 0.0);
        }

        scroll.seek_fraction(1.0);
        harness.frame();
        harness.settle();
        assert!(!following.get());
        assert_eq!(scroll.offset(), 4320.0);
        assert_eq!(row_bounds(&mut harness, 119).y1, 480.0);
        items.set(Rc::from((0..140).collect::<Vec<_>>()));
        harness.frame();
        harness.settle();
        assert!(!following.get());
        assert_eq!(scroll.offset(), 4320.0);
        assert_eq!(row_bounds(&mut harness, 119).y1, 480.0);
    }

    #[test]
    fn seeking_the_end_preserves_existing_following_after_an_append() {
        let items = RwSignal::new(Rc::from((0..100).collect::<Vec<u64>>()));
        let following = RwSignal::new(true);
        let scroll = ListScroll::new();
        let mut harness = Harness::new(640.0, 480.0, 1.0, {
            let scroll = scroll.clone();
            let items = items.clone();
            let following = following.clone();
            move || fixed_list(items, None, &scroll).follow_end(following)
        });
        harness.frame();
        harness.settle();

        scroll.seek_fraction(1.0);
        harness.frame();
        assert!(following.get());
        assert_eq!(row_bounds(&mut harness, 99).y1, 480.0);
        items.set(Rc::from((0..120).collect::<Vec<_>>()));
        harness.frame();
        harness.settle();

        assert!(following.get());
        assert_eq!(scroll.offset(), 4320.0);
        assert_eq!(row_bounds(&mut harness, 119).y1, 480.0);
    }

    #[test]
    fn extent_growth_from_taller_measurements_notifies_tracked_readers() {
        let items: Rc<[u64]> = Rc::from((0..100).collect::<Vec<_>>());
        let height = RwSignal::new(40.0);
        let scroll = ListScroll::new();
        let observed_extent = Rc::new(Cell::new(-1.0));
        let extent_reads = Rc::new(Cell::new(0));
        let mut harness = Harness::new(640.0, 480.0, 1.0, {
            let scroll = scroll.clone();
            let height = height.clone();
            let observed_extent = Rc::clone(&observed_extent);
            let extent_reads = Rc::clone(&extent_reads);
            move || {
                let reader = scroll.clone();
                RenderEffect::new(move || {
                    observed_extent.set(reader.extent());
                    extent_reads.set(extent_reads.get() + 1);
                });
                virtual_list_keyed_with_scroll(
                    move || Rc::clone(&items),
                    |item| *item,
                    40.0,
                    move |item| {
                        let height = height.clone();
                        panel()
                            .height(move || px(height.get()))
                            .role(Role::Group)
                            .accessible_label(format!("Key {item}"))
                    },
                    None,
                    &scroll,
                )
                .height(px(480.0))
            }
        });
        harness.frame();
        harness.settle();
        assert_eq!(scroll.extent(), 4000.0);
        assert_eq!(observed_extent.get(), 4000.0);
        let reads_before = extent_reads.get();

        height.set(80.0);
        harness.frame();
        assert_eq!(row_bounds(&mut harness, 0).height(), 80.0);
        harness.frame();
        harness.settle();

        let grown = scroll.extent();
        assert!(grown > 4000.0);
        assert!(grown < 8000.0);
        assert_eq!(observed_extent.get(), grown);
        assert!(extent_reads.get() > reads_before);
        assert_eq!(scroll.viewport(), 480.0);
        assert_eq!(scroll.offset(), 0.0);

        scroll.seek_fraction(1.0);
        harness.frame();
        harness.settle();
        assert!(scroll.extent() > grown);
        assert_eq!(observed_extent.get(), scroll.extent());
    }

    #[test]
    fn simultaneous_reveal_runs_after_seek_and_preserves_reveal_behavior() {
        let items = RwSignal::new(Rc::from((0..100).collect::<Vec<u64>>()));
        let reveal = RwSignal::new(None);
        let scroll = ListScroll::new();
        let mut harness = Harness::new(640.0, 480.0, 1.0, {
            let scroll = scroll.clone();
            let reveal = reveal.clone();
            move || fixed_list(items, Some(reveal), &scroll)
        });
        harness.frame();
        harness.settle();

        for (seek, key, expected) in [
            (800.0, 70, 2360.0),
            (3520.0, 20, 800.0),
            (800.0, 22, 800.0),
            (1200.0, 1000, 1200.0),
        ] {
            scroll.seek(seek);
            reveal.set(Some(key));
            harness.frame();

            assert_eq!(scroll.offset(), expected);
            assert_eq!(reveal.get(), None);
            if key < 100 {
                let target = row_bounds(&mut harness, key);
                assert_eq!(target.height(), 40.0);
                assert!(target.y0 >= 0.0 && target.y1 <= 480.0);
            }
        }
    }
}

mod revealing {
    use std::rc::Rc;

    use smudge_core::geometry::Point;
    use smudge_core::input::InputEvent;
    use smudge_core::reactive::{RwSignal, prelude::*};
    use smudge_core::semantics::Role;
    use smudge_core::style::px;
    use smudge_core::widget::panel;
    use smudge_test::Harness;

    use crate::{ScrollExt, virtual_list_keyed_revealing};

    #[test]
    fn revealing_a_tall_row_aligns_its_top_when_above_and_bottom_when_below() {
        let items: Rc<[u64]> = Rc::from([0, 1, 2]);
        let reveal = RwSignal::new(None);
        let request = reveal.clone();
        let mut harness = Harness::new(640.0, 480.0, 1.0, move || {
            virtual_list_keyed_revealing(
                move || Rc::clone(&items),
                |item| *item,
                800.0,
                |item| {
                    panel()
                        .height(px(800.0))
                        .role(Role::Group)
                        .accessible_label(format!("Key {item}"))
                },
                request,
            )
            .height(px(480.0))
        });
        harness.frame();
        harness.settle();

        for (outside, above) in [(2, true), (0, false)] {
            reveal.set(Some(outside));
            harness.frame();
            harness.settle();
            let before = harness
                .app()
                .semantics_nodes()
                .into_iter()
                .find(|node| node.label.as_deref() == Some("Key 1"))
                .expect("the tall row stays mounted outside the viewport");
            if above {
                assert!(before.bounds.y1 <= 0.0);
            } else {
                assert!(before.bounds.y0 >= 480.0);
            }

            reveal.set(Some(1));
            harness.frame();

            let target = harness
                .app()
                .semantics_nodes()
                .into_iter()
                .find(|node| node.label.as_deref() == Some("Key 1"))
                .expect("the revealed tall row is mounted");
            assert_eq!(target.bounds.height(), 800.0);
            if above {
                assert_eq!(target.bounds.y0, 0.0);
            } else {
                assert_eq!(target.bounds.y1, 480.0);
            }
            assert_eq!(reveal.get(), None);
        }

        harness.move_to(Point { x: 320.0, y: 240.0 });
        harness.event(InputEvent::Wheel {
            delta: Point { x: 0.0, y: -160.0 },
        });
        harness.frame();
        harness.settle();
        let before = harness
            .app()
            .semantics_nodes()
            .into_iter()
            .find(|node| node.label.as_deref() == Some("Key 1"))
            .expect("the tall row covers the viewport after scrolling");
        assert!(before.bounds.y0 < 0.0);
        assert!(before.bounds.y1 > 480.0);

        reveal.set(Some(1));
        harness.frame();

        let target = harness
            .app()
            .semantics_nodes()
            .into_iter()
            .find(|node| node.label.as_deref() == Some("Key 1"))
            .expect("the revealed tall row stays mounted");
        assert_eq!(target.bounds.height(), 800.0);
        assert_eq!(target.bounds.y0, 0.0);
        assert_eq!(reveal.get(), None);
    }

    #[test]
    fn revealing_a_tall_row_at_the_viewport_top_does_not_scroll() {
        let items: Rc<[u64]> = Rc::from([0, 1, 2]);
        let reveal = RwSignal::new(None);
        let request = reveal.clone();
        let mut harness = Harness::new(640.0, 480.0, 1.0, move || {
            virtual_list_keyed_revealing(
                move || Rc::clone(&items),
                |item| *item,
                800.0,
                |item| {
                    panel()
                        .height(px(800.0))
                        .role(Role::Group)
                        .accessible_label(format!("Key {item}"))
                },
                request,
            )
            .height(px(480.0))
        });
        harness.frame();
        harness.settle();
        let before = harness
            .app()
            .semantics_nodes()
            .into_iter()
            .find(|node| node.label.as_deref() == Some("Key 0"))
            .expect("the first tall row is mounted at the viewport top");
        assert_eq!(before.bounds.y0, 0.0);
        assert_eq!(before.bounds.height(), 800.0);

        reveal.set(Some(0));
        for _ in 0..3 {
            harness.frame();
            let target = harness
                .app()
                .semantics_nodes()
                .into_iter()
                .find(|node| node.label.as_deref() == Some("Key 0"))
                .expect("the revealed tall row stays mounted");
            assert_eq!(target.bounds, before.bounds);
            assert_eq!(reveal.get(), None);
        }
    }

    #[test]
    fn revealing_before_the_first_frame_waits_for_the_viewport_measurement() {
        let items: Rc<[u64]> = Rc::from((0..10_000).collect::<Vec<_>>());
        let reveal = RwSignal::new(None);
        reveal.set(Some(7000));
        let request = reveal.clone();
        let mut harness = Harness::new(640.0, 480.0, 1.0, move || {
            virtual_list_keyed_revealing(
                move || Rc::clone(&items),
                |item| *item,
                40.0,
                |item| {
                    panel()
                        .height(px(40.0))
                        .role(Role::Group)
                        .accessible_label(format!("Key {item}"))
                },
                request,
            )
            .height(px(480.0))
        });
        harness.frame();
        assert_eq!(reveal.get(), Some(7000));
        harness.frame();

        let target = harness
            .app()
            .semantics_nodes()
            .into_iter()
            .find(|node| node.label.as_deref() == Some("Key 7000"))
            .expect("the initial request mounts its row after the viewport measures");
        assert_eq!(target.bounds.height(), 40.0);
        assert!(target.bounds.y0 >= 0.0 && target.bounds.y1 <= 480.0);
        assert_eq!(reveal.get(), None);
    }

    #[test]
    fn revealing_the_last_key_keeps_following_and_the_last_row_at_the_bottom() {
        let items: Rc<[u64]> = Rc::from((0..100).collect::<Vec<_>>());
        let reveal = RwSignal::new(None);
        let request = reveal.clone();
        let following = RwSignal::new(true);
        let follow = following.clone();
        let mut harness = Harness::new(640.0, 480.0, 1.0, move || {
            virtual_list_keyed_revealing(
                move || Rc::clone(&items),
                |item| *item,
                40.0,
                |item| {
                    panel()
                        .height(px(40.0))
                        .role(Role::Group)
                        .accessible_label(format!("Key {item}"))
                },
                request,
            )
            .height(px(480.0))
            .follow_end(follow)
        });
        harness.frame();
        harness.settle();
        assert!(following.get());

        reveal.set(Some(99));
        for _ in 0..3 {
            harness.frame();
            assert!(following.get());
            let last = harness
                .app()
                .semantics_nodes()
                .into_iter()
                .find(|node| node.label.as_deref() == Some("Key 99"))
                .expect("the following view keeps its last row mounted");
            assert_eq!(last.bounds.height(), 40.0);
            assert_eq!(last.bounds.y1, 480.0);
            assert_eq!(reveal.get(), None);
        }
    }

    #[test]
    fn revealing_a_fully_visible_row_preserves_the_scroll_offset() {
        let items: Rc<[u64]> = Rc::from((0..100).collect::<Vec<_>>());
        let reveal = RwSignal::new(None);
        let request = reveal.clone();
        let mut harness = Harness::new(640.0, 480.0, 1.0, move || {
            virtual_list_keyed_revealing(
                move || Rc::clone(&items),
                |item| *item,
                40.0,
                |item| {
                    panel()
                        .height(px(40.0))
                        .role(Role::Group)
                        .accessible_label(format!("Key {item}"))
                },
                request,
            )
            .height(px(480.0))
        });
        harness.frame();
        harness.settle();
        reveal.set(Some(50));
        harness.frame();
        harness.settle();
        let target = harness
            .app()
            .semantics_nodes()
            .into_iter()
            .find(|node| node.label.as_deref() == Some("Key 48"))
            .expect("the next requested row is already mounted");
        assert!(target.bounds.y0 >= 0.0 && target.bounds.y1 <= 480.0);
        let mut before = None;
        harness.app().visit_nodes(|_, name, rect| {
            if name.contains("ScrollContent") {
                before = Some(rect);
            }
        });
        let before = before.expect("the scroll content is mounted");
        assert!(before.y0 < 0.0);

        reveal.set(Some(48));
        harness.frame();

        let mut after = None;
        harness.app().visit_nodes(|_, name, rect| {
            if name.contains("ScrollContent") {
                after = Some(rect);
            }
        });
        assert_eq!(after, Some(before));
        assert_eq!(reveal.get(), None);
    }

    #[test]
    fn revealing_an_unmounted_key_mounts_it_inside_the_viewport_in_one_frame() {
        let items: Rc<[u64]> = Rc::from((0..10_000).collect::<Vec<_>>());
        let reveal = RwSignal::new(None);
        let request = reveal.clone();
        let mut harness = Harness::new(640.0, 480.0, 1.0, move || {
            virtual_list_keyed_revealing(
                move || Rc::clone(&items),
                |item| *item,
                40.0,
                |item| {
                    panel()
                        .height(px(40.0))
                        .role(Role::Group)
                        .accessible_label(format!("Key {item}"))
                },
                request,
            )
            .height(px(480.0))
        });
        harness.frame();
        harness.settle();
        assert!(
            harness
                .app()
                .semantics_nodes()
                .iter()
                .all(|node| node.label.as_deref() != Some("Key 7000"))
        );

        reveal.set(Some(7000));
        harness.frame();

        let target = harness
            .app()
            .semantics_nodes()
            .into_iter()
            .find(|node| node.label.as_deref() == Some("Key 7000"))
            .expect("the requested row mounts in the reveal frame");
        assert_eq!(target.bounds.height(), 40.0);
        assert!(target.bounds.y0 >= 0.0 && target.bounds.y1 <= 480.0);
        assert_eq!(reveal.get(), None);
    }

    #[test]
    fn revealing_a_missing_key_preserves_the_scroll_offset_and_clears_the_request() {
        let items: Rc<[u64]> = Rc::from((0..100).collect::<Vec<_>>());
        let reveal = RwSignal::new(None);
        let request = reveal.clone();
        let mut harness = Harness::new(640.0, 480.0, 1.0, move || {
            virtual_list_keyed_revealing(
                move || Rc::clone(&items),
                |item| *item,
                40.0,
                |item| {
                    panel()
                        .height(px(40.0))
                        .role(Role::Group)
                        .accessible_label(format!("Key {item}"))
                },
                request,
            )
            .height(px(480.0))
        });
        harness.frame();
        harness.settle();
        reveal.set(Some(50));
        harness.frame();
        harness.settle();
        let mut before = None;
        harness.app().visit_nodes(|_, name, rect| {
            if name.contains("ScrollContent") {
                before = Some(rect);
            }
        });
        let before = before.expect("the scroll content is mounted");
        assert!(before.y0 < 0.0);

        reveal.set(Some(1000));
        harness.frame();

        let mut after = None;
        harness.app().visit_nodes(|_, name, rect| {
            if name.contains("ScrollContent") {
                after = Some(rect);
            }
        });
        assert_eq!(after, Some(before));
        assert_eq!(reveal.get(), None);
    }

    #[test]
    fn revealing_above_a_following_end_stops_following_and_keeps_the_row_visible() {
        let items: Rc<[u64]> = Rc::from((0..100).collect::<Vec<_>>());
        let reveal = RwSignal::new(None);
        let request = reveal.clone();
        let following = RwSignal::new(true);
        let follow = following.clone();
        let mut harness = Harness::new(640.0, 480.0, 1.0, move || {
            virtual_list_keyed_revealing(
                move || Rc::clone(&items),
                |item| *item,
                40.0,
                |item| {
                    panel()
                        .height(px(40.0))
                        .role(Role::Group)
                        .accessible_label(format!("Key {item}"))
                },
                request,
            )
            .height(px(480.0))
            .follow_end(follow)
        });
        harness.frame();
        harness.settle();
        let last = harness
            .app()
            .semantics_nodes()
            .into_iter()
            .find(|node| node.label.as_deref() == Some("Key 99"))
            .expect("the following view shows its last row");
        assert_eq!(last.bounds.y1, 480.0);
        assert!(following.get());

        reveal.set(Some(20));
        harness.frame();

        assert!(!following.get());
        assert_eq!(reveal.get(), None);
        for frame in 0..3 {
            let target = harness
                .app()
                .semantics_nodes()
                .into_iter()
                .find(|node| node.label.as_deref() == Some("Key 20"))
                .expect("the revealed row remains mounted");
            assert_eq!(target.bounds.height(), 40.0);
            assert!(target.bounds.y0 >= 0.0 && target.bounds.y1 <= 480.0);
            assert!(!following.get());
            if frame < 2 {
                harness.frame();
            }
        }
    }

    #[test]
    fn revealing_while_empty_keeps_the_request_pending_until_items_arrive() {
        let items: RwSignal<Rc<[u64]>> = RwSignal::new(Rc::from([]));
        let content = items.clone();
        let reveal = RwSignal::new(None);
        let request = reveal.clone();
        let mut harness = Harness::new(640.0, 480.0, 1.0, move || {
            virtual_list_keyed_revealing(
                move || content.get(),
                |item| *item,
                40.0,
                |item| {
                    panel()
                        .height(px(40.0))
                        .role(Role::Group)
                        .accessible_label(format!("Key {item}"))
                },
                request,
            )
            .height(px(480.0))
        });
        harness.frame();
        harness.settle();

        reveal.set(Some(70));
        harness.frame();
        assert_eq!(reveal.get(), Some(70));
        harness.frame();
        assert_eq!(reveal.get(), Some(70));

        items.set(Rc::from((0..100).collect::<Vec<_>>()));
        harness.frame();

        let target = harness
            .app()
            .semantics_nodes()
            .into_iter()
            .find(|node| node.label.as_deref() == Some("Key 70"))
            .expect("the pending reveal mounts its row when the items arrive");
        assert_eq!(target.bounds.height(), 40.0);
        assert!(target.bounds.y0 >= 0.0 && target.bounds.y1 <= 480.0);
        assert_eq!(reveal.get(), None);
    }
}

#[cfg(all(feature = "hot-reload", target_os = "linux"))]
mod carried {
    use std::cell::RefCell;
    use std::rc::Rc;

    use smudge_core::geometry::Point;
    use smudge_core::hot::probe_of;
    use smudge_core::input::InputEvent;
    use smudge_core::style::px;
    use smudge_core::widget::panel;
    use smudge_test::Harness;

    use crate::virtual_list_keyed::{KeyedList, virtual_list_keyed};

    /// The true height of the row of `key`, a whole number between 20 and
    /// 200 that no estimate of 100 hides.
    fn row_height(key: u64) -> f32 {
        20.0 + (key.wrapping_mul(37) % 181) as f32
    }

    /// A list of 200 rows of their true heights in a 480 pixel window.
    fn build() -> impl Fn() -> smudge_core::element::AnyElement + Clone + 'static {
        build_estimating(100.0)
    }

    /// A list of 200 rows of their true heights in a 480 pixel window, which
    /// gives the rows it has not measured `estimate` pixels.
    fn build_estimating(
        estimate: f32,
    ) -> impl Fn() -> smudge_core::element::AnyElement + Clone + 'static {
        move || {
            use smudge_core::element::IntoElement;
            panel()
                .column()
                .child(
                    virtual_list_keyed(
                        || Rc::from((0..200).collect::<Vec<u64>>().as_slice()),
                        |item| *item,
                        estimate,
                        |item| panel().height(px(row_height(*item))),
                    )
                    .height(px(480.0)),
                )
                .into_any()
        }
    }

    /// Runs a frame, then the frames the list's paint-time reports ask for.
    fn settle(harness: &mut Harness) {
        harness.frame();
        for _ in 0..16 {
            if !harness.woken() {
                return;
            }
            harness.frame();
        }
        panic!("the list never settled");
    }

    /// The probes of every type a keyed list of `u64` items keeps in
    /// signals, apart from its own state when `with_state` is off.
    fn probes(with_state: bool) -> Vec<usize> {
        let mut probes = vec![
            probe_of::<f32>(),
            probe_of::<Option<f32>>(),
            probe_of::<Vec<u64>>(),
            probe_of::<Option<(usize, f32)>>(),
            probe_of::<u64>(),
            probe_of::<Option<crate::scroll::Viewport>>(),
        ];
        if with_state {
            probes.push(probe_of::<Rc<RefCell<KeyedList<u64, u64>>>>());
        }
        probes
    }

    /// Scrolls a list into its middle, remounts it after a patch that kept
    /// `probes`, and answers the layout before and after.
    fn remount_scrolled(probes: Vec<usize>) -> (String, String) {
        let build = build();
        let mut harness = Harness::new(640.0, 480.0, 1.0, build.clone());
        settle(&mut harness);
        harness.move_to(Point { x: 320.0, y: 240.0 });
        for _ in 0..12 {
            harness.event(InputEvent::Wheel {
                delta: Point { x: 0.0, y: 400.0 },
            });
            settle(&mut harness);
        }
        let before = harness.layout_dump();
        // SAFETY: the test never changes a type, so every layout it lists is
        // the one the values hold.
        unsafe { smudge_core::hot::note_kept_types(probes.into_iter().collect()) };
        harness.app().remount(build);
        settle(&mut harness);
        (before, harness.layout_dump())
    }

    /// The height of the list's content, from a layout dump.
    fn content_height(dump: &str) -> f32 {
        let line = dump
            .lines()
            .find(|line| line.trim_start().starts_with("ScrollContent"))
            .expect("the dump shows the scroll content");
        let numbers: Vec<f32> = line
            .split(['[', ']', ','])
            .filter_map(|part| part.trim().parse().ok())
            .collect();
        numbers[3] - numbers[1]
    }

    /// The rows of a layout dump that sit inside the 480 pixel viewport.
    fn visible_rows(dump: &str) -> Vec<String> {
        dump.lines()
            .filter(|line| line.trim_start().starts_with("MeasureRow"))
            .filter(|line| {
                let numbers: Vec<f32> = line
                    .split(['[', ']', ','])
                    .filter_map(|part| part.trim().parse().ok())
                    .collect();
                numbers[3] > 0.0 && numbers[1] < 480.0
            })
            .map(str::to_owned)
            .collect()
    }

    #[test]
    fn a_remount_with_a_new_estimate_gives_it_to_the_rows_never_measured() {
        let mut harness = Harness::new(640.0, 480.0, 1.0, build_estimating(100.0));
        settle(&mut harness);
        harness.move_to(Point { x: 320.0, y: 240.0 });
        for _ in 0..12 {
            harness.event(InputEvent::Wheel {
                delta: Point { x: 0.0, y: 400.0 },
            });
            settle(&mut harness);
        }
        let before = harness.layout_dump();
        // SAFETY: the test never changes a type, so every layout it lists is
        // the one the values hold.
        unsafe { smudge_core::hot::note_kept_types(probes(true).into_iter().collect()) };
        harness.app().remount(build_estimating(20.0));
        settle(&mut harness);
        let after = harness.layout_dump();
        assert_eq!(
            visible_rows(&before),
            visible_rows(&after),
            "the view left the rows it showed"
        );
        // The rows never measured each shrink by 80 pixels.
        assert!(
            content_height(&after) < content_height(&before) - 10_000.0,
            "the carried heights kept the old estimate"
        );
    }

    #[test]
    fn a_remount_reconciles_carried_state_with_the_same_items() {
        use smudge_core::reactive::{RwSignal, prelude::*};

        // The items stay the very same allocation across the remount.
        let items: RwSignal<Rc<[u64]>> = RwSignal::new(Rc::from((0..200).collect::<Vec<u64>>()));
        let build = |estimate: f32, items: RwSignal<Rc<[u64]>>| {
            move || {
                use smudge_core::element::IntoElement;
                let items = items.clone();
                panel()
                    .column()
                    .child(
                        virtual_list_keyed(
                            move || items.get(),
                            |item| *item,
                            estimate,
                            |item| panel().height(px(row_height(*item))),
                        )
                        .height(px(480.0)),
                    )
                    .into_any()
            }
        };
        // An estimate of zero shows no rows and leaves the index empty.
        let mut harness = Harness::new(640.0, 480.0, 1.0, build(0.0, items.clone()));
        settle(&mut harness);
        // SAFETY: the test never changes a type, so every layout it lists is
        // the one the values hold.
        unsafe { smudge_core::hot::note_kept_types(probes(true).into_iter().collect()) };
        harness.app().remount(build(24.0, items));
        settle(&mut harness);
        assert!(
            !visible_rows(&harness.layout_dump()).is_empty(),
            "the carried empty index kept the list empty"
        );
    }

    #[test]
    fn a_remount_after_a_patch_keeps_what_a_shown_row_holds() {
        use smudge_core::reactive::{RwSignal, prelude::*};
        use std::collections::HashMap;

        // Each row keeps a value of its own, as a row's text field would.
        let values: Rc<RefCell<HashMap<u64, RwSignal<u32>>>> =
            Rc::new(RefCell::new(HashMap::new()));
        let build = {
            let values = Rc::clone(&values);
            move || {
                use smudge_core::element::IntoElement;
                let values = Rc::clone(&values);
                panel()
                    .column()
                    .child(
                        virtual_list_keyed(
                            || Rc::from((0..200).collect::<Vec<u64>>().as_slice()),
                            |item| *item,
                            100.0,
                            move |item| {
                                values.borrow_mut().insert(*item, RwSignal::new(0u32));
                                panel().height(px(row_height(*item)))
                            },
                        )
                        .height(px(480.0)),
                    )
                    .into_any()
            }
        };
        let mut harness = Harness::new(640.0, 480.0, 1.0, build.clone());
        settle(&mut harness);
        values.borrow()[&2].set(42);
        let mut kept = probes(true);
        kept.push(probe_of::<u32>());
        // SAFETY: the test never changes a type, so every layout it lists is
        // the one the values hold.
        unsafe { smudge_core::hot::note_kept_types(kept.into_iter().collect()) };
        harness.app().remount(build);
        settle(&mut harness);
        assert_eq!(
            values.borrow()[&2].read(|value| *value),
            42,
            "a shown row lost what it held"
        );
    }

    thread_local! {
        /// What [`Salted`] mixes into its hash, which stands for a patch
        /// that changed the key's hash.
        static SALT: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    }

    /// A key whose hash a patch can change without changing its layout.
    #[derive(Clone, Copy, PartialEq, Eq)]
    struct Salted(u64);

    impl std::hash::Hash for Salted {
        fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
            self.0.hash(state);
            SALT.with(std::cell::Cell::get).hash(state);
        }
    }

    #[test]
    fn a_remount_finds_the_rows_after_the_patch_changed_the_keys_hash() {
        let build = || {
            use smudge_core::element::IntoElement;
            panel()
                .column()
                .child(
                    virtual_list_keyed(
                        || Rc::from((0..200).map(Salted).collect::<Vec<Salted>>()),
                        |item| *item,
                        100.0,
                        |item| panel().height(px(row_height(item.0))),
                    )
                    .height(px(480.0)),
                )
                .into_any()
        };
        let mut harness = Harness::new(640.0, 480.0, 1.0, build);
        settle(&mut harness);
        let before = visible_rows(&harness.layout_dump());
        SALT.with(|salt| salt.set(1));
        let mut kept = probes(true);
        kept.push(probe_of::<Salted>());
        kept.push(probe_of::<Vec<Salted>>());
        kept.push(probe_of::<Rc<RefCell<KeyedList<Salted, Salted>>>>());
        // SAFETY: the test never changes a type's layout, so every layout
        // it lists is the one the values hold.
        unsafe { smudge_core::hot::note_kept_types(kept.into_iter().collect()) };
        harness.app().remount(build);
        settle(&mut harness);
        assert_eq!(
            before,
            visible_rows(&harness.layout_dump()),
            "the rows were lost to the keys' new hash"
        );
    }

    #[test]
    fn a_remount_after_a_patch_keeps_the_rows_the_list_showed() {
        let (before, after) = remount_scrolled(probes(true));
        assert_eq!(before, after, "the list came back elsewhere");
    }

    #[test]
    fn the_offset_alone_brings_the_list_back_against_estimates() {
        // Without its measured heights the list re-aims the carried offset
        // against estimates, which is what carrying its state avoids.
        let (before, after) = remount_scrolled(probes(false));
        assert_ne!(before, after, "the measured heights were carried anyway");
    }
}
