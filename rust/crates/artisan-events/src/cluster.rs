//! Clustering of special events (`clusterEventsType` and `clusterEvents` in `main.py`).
//!
//! Events of one type that follow each other closely are merged into one:
//! equal-valued repeats are dropped, and events closer than twice the minimum
//! gap are dropped, with the value of the last dropped event carried onto the
//! kept one.
//!
//! The gaps are measured in `index_into_timex` units, as the Python does, and
//! compared with a minimum span that is in seconds (at most 1.0 and three
//! sampling periods). Both are kept as-is so results match Artisan.

use crate::event::EventList;

/// Clusters the events of type `etype`.
///
/// `delay_ms` is the sampling interval in milliseconds (`qmc.delay`). Like
/// the Python, the list is ordered by time first (see [`EventList::order`]).
/// An empty list is left untouched.
///
/// ```
/// use artisan_events::{cluster::cluster_events_type, EventList, SpecialEvent};
/// let mut ev = EventList::from_events(vec![
///     SpecialEvent::new(10, 0, 2.0, "a"),
///     SpecialEvent::new(11, 0, 3.0, "b"),
///     SpecialEvent::new(40, 0, 4.0, "c"),
/// ]);
/// cluster_events_type(&mut ev, 0, 1000);
/// let kept: Vec<&str> = ev.iter().map(|e| e.description.as_str()).collect();
/// assert_eq!(kept, ["a", "c"]);
/// ```
pub fn cluster_events_type(events: &mut EventList, etype: i64, delay_ms: i64) {
    if events.is_empty() {
        return;
    }
    events.order();

    // pass 1: smallest gap between consecutive events, where the later event is of type `etype`
    let mut min_span: Option<f64> = None;
    let mut prev: Option<usize> = None;
    {
        let list = events.as_slice();
        for (i, se) in list.iter().enumerate() {
            if se.etype == etype {
                if let Some(p) = prev {
                    let diff = (se.index_into_timex - list[p].index_into_timex) as f64;
                    min_span = Some(min_span.map_or(diff, |m| if diff < m { diff } else { m }));
                }
            }
            prev = Some(i);
        }
    }
    let Some(span) = min_span else {
        return;
    };
    let min_span = span.min(1.0).min(delay_ms as f64 / 1000.0 * 3.0);

    // pass 2: mark events for removal and fold values into the kept events
    let mut remove: Vec<usize> = Vec::new();
    let mut last_of_type: Option<usize> = None;
    let mut last_kept: Option<usize> = None;
    {
        let list = events.as_mut_slice();
        for j in 0..list.len() {
            if list[j].etype == etype {
                if let Some(last) = last_of_type {
                    if list[last].value == list[j].value {
                        remove.push(j);
                    } else {
                        let diff = (list[j].index_into_timex - list[last].index_into_timex) as f64;
                        if diff < 2.0 * min_span {
                            remove.push(j);
                            if let Some(kept_idx) = last_kept {
                                list[kept_idx].value = list[j].value;
                            }
                        } else {
                            last_kept = Some(j);
                        }
                    }
                }
                last_of_type = Some(j);
            }
        }
    }
    events.remove_positions(&remove);
}

/// Clusters the events of each type in `types`, in the given order.
///
/// `clusterEvents` passes all four types, or only those whose quantifier is
/// active.
pub fn cluster_events(events: &mut EventList, delay_ms: i64, types: &[i64]) {
    for &etype in types {
        cluster_events_type(events, etype, delay_ms);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::SpecialEvent;

    fn values(ev: &EventList) -> Vec<(i64, i64, f64, String)> {
        ev.iter()
            .map(|e| (e.index_into_timex, e.etype, e.value, e.description.clone()))
            .collect()
    }

    #[test]
    fn first_event_is_never_a_kept_marker() {
        let mut ev = EventList::from_events(vec![
            SpecialEvent::new(10, 0, 2.0, "a"),
            SpecialEvent::new(11, 0, 3.0, "b"),
            SpecialEvent::new(12, 0, 3.0, "c"),
            SpecialEvent::new(14, 0, 5.0, "d"),
            SpecialEvent::new(40, 1, 2.0, "e"),
            SpecialEvent::new(41, 0, 4.0, "f"),
            SpecialEvent::new(90, 0, 4.0, "g"),
        ]);
        cluster_events_type(&mut ev, 0, 1000);
        let names: Vec<&str> = ev.iter().map(|e| e.description.as_str()).collect();
        assert_eq!(names, ["a", "d", "e", "f"]);
    }

    #[test]
    fn carries_dropped_value_onto_kept_event() {
        // drop2 is 1 index after drop1, so it is removed and its value 9.0 lands on drop1, the last kept event
        let mut ev = EventList::from_events(vec![
            SpecialEvent::new(0, 2, 1.0, "x"),
            SpecialEvent::new(20, 2, 2.0, "keep"),
            SpecialEvent::new(40, 2, 3.0, "drop1"),
            SpecialEvent::new(41, 2, 9.0, "drop2"),
        ]);
        cluster_events_type(&mut ev, 2, 1000);
        assert_eq!(
            values(&ev),
            vec![
                (0, 2, 1.0, "x".into()),
                (20, 2, 2.0, "keep".into()),
                (40, 2, 9.0, "drop1".into())
            ]
        );
    }

    #[test]
    fn empty_and_single_type_lists_are_unchanged() {
        let mut empty = EventList::new();
        cluster_events_type(&mut empty, 0, 1000);
        assert!(empty.is_empty());

        let mut only_other = EventList::from_events(vec![
            SpecialEvent::new(1, 1, 2.0, "a"),
            SpecialEvent::new(2, 1, 2.0, "b"),
        ]);
        cluster_events_type(&mut only_other, 0, 1000);
        assert_eq!(only_other.len(), 2);
    }

    #[test]
    fn cluster_events_runs_each_type() {
        let mut ev = EventList::from_events(vec![
            SpecialEvent::new(10, 0, 2.0, "a"),
            SpecialEvent::new(11, 0, 2.0, "a2"),
            SpecialEvent::new(50, 1, 4.0, "b"),
            SpecialEvent::new(51, 1, 4.0, "b2"),
        ]);
        cluster_events(&mut ev, 1000, &[0, 1]);
        let names: Vec<&str> = ev.iter().map(|e| e.description.as_str()).collect();
        assert_eq!(names, ["a", "b"]);
    }
}
