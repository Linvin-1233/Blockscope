use super::Workers;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicUsize, Ordering};

#[test]
fn repeated_ordered_batches_handle_empty_single_and_partial_work() {
    for threads in [0, 1, 4] {
        let workers = Workers::new(threads);
        let offsets = [7usize, 19, 3];
        for count in [0, 1, 7, 32, 65] {
            let input: Vec<_> = (0..count).rev().collect();
            let expected: Vec<_> = input
                .iter()
                .enumerate()
                .map(|(index, value)| (0..*value).sum::<usize>() + offsets[index % offsets.len()])
                .collect();
            assert_eq!(
                workers.map(input, |index, value| {
                    (0..value).sum::<usize>() + offsets[index % offsets.len()]
                }),
                expected
            );
        }
    }
}

#[test]
fn borrowed_mutations_and_reductions_finish_with_the_batch() {
    let workers = Workers::new(4);
    let mut values: Vec<_> = (0..97usize).collect();
    workers.for_each_mut(&mut values, |value| *value = *value * 3 + 1);
    assert_eq!(values, (0..97usize).map(|v| v * 3 + 1).collect::<Vec<_>>());
    let total = AtomicUsize::new(0);
    workers.for_each(&values, |value| {
        total.fetch_add(*value, Ordering::Relaxed);
    });
    assert_eq!(total.into_inner(), (0..97usize).map(|v| v * 3 + 1).sum());
}

#[test]
fn a_panicking_batch_can_unwind_and_run_another_borrowed_batch() {
    let workers = Workers::new(4);
    let mut values = [0usize; 64];
    let failure = catch_unwind(AssertUnwindSafe(|| {
        workers.for_each_mut(&mut values, |value| {
            *value = 7;
            panic!("cancel this batch");
        });
    }));
    assert!(failure.is_err());
    workers.for_each_mut(&mut values, |value| *value = 11);
    assert_eq!(values, [11; 64]);
    assert_eq!(workers.map(vec![2, 5, 9], |i, v| i + v), vec![2, 6, 11]);
}
