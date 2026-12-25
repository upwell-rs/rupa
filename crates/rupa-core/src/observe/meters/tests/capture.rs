//! A small recorder that keeps what one thread counts and times.

use std::fmt::Write as _;
use std::sync::{Arc, Mutex};

use metrics::{
    Counter, CounterFn, Gauge, Histogram, HistogramFn, Key, KeyName, Metadata, Recorder,
    SharedString, Unit, with_local_recorder,
};

/// What was recorded: each time the series, such as
/// `counter name{label="value"}`, and what was added to it.
type Recorded = Vec<(String, f64)>;

/// A recorder that takes every counter and histogram.
#[derive(Default)]
struct Capture(Arc<Mutex<Recorded>>);

/// One counter or histogram of a [`Capture`].
struct Series {
    name: String,
    recorded: Arc<Mutex<Recorded>>,
}

impl Series {
    fn add(&self, value: f64) {
        self.recorded
            .lock()
            .expect("unpoisoned")
            .push((self.name.clone(), value));
    }
}

impl CounterFn for Series {
    fn increment(&self, value: u64) {
        self.add(f64::from(u32::try_from(value).expect("a small count")));
    }

    fn absolute(&self, _: u64) {
        panic!("rupa's counters only go up by what happened");
    }
}

impl HistogramFn for Series {
    fn record(&self, value: f64) {
        self.add(value);
    }
}

impl Capture {
    fn series(&self, kind: &str, key: &Key, metadata: &Metadata<'_>) -> Arc<Series> {
        let mut labels = String::new();

        assert!(metadata.target().starts_with("rupa::"));

        for label in key.labels() {
            let comma = if labels.is_empty() { "" } else { "," };

            write!(labels, "{comma}{}={:?}", label.key(), label.value()).expect("a string grows");
        }

        Arc::new(Series {
            name: format!("{kind} {}{{{labels}}}", key.name()),
            recorded: Arc::clone(&self.0),
        })
    }
}

impl Recorder for Capture {
    fn describe_counter(&self, _: KeyName, _: Option<Unit>, _: SharedString) {}

    fn describe_gauge(&self, _: KeyName, _: Option<Unit>, _: SharedString) {}

    fn describe_histogram(&self, _: KeyName, _: Option<Unit>, _: SharedString) {}

    fn register_counter(&self, key: &Key, metadata: &Metadata<'_>) -> Counter {
        Counter::from_arc(self.series("counter", key, metadata))
    }

    fn register_gauge(&self, key: &Key, _: &Metadata<'_>) -> Gauge {
        panic!("rupa has no gauges: {key}");
    }

    fn register_histogram(&self, key: &Key, metadata: &Metadata<'_>) -> Histogram {
        Histogram::from_arc(self.series("histogram", key, metadata))
    }
}

/// Runs `run` and returns what this thread recorded meanwhile.
pub(super) fn recorded_during(run: impl FnOnce()) -> Recorded {
    let capture = Capture::default();

    with_local_recorder(&capture, run);

    std::mem::take(&mut capture.0.lock().expect("unpoisoned"))
}

/// The series of `recorded`, in the order they were added to.
pub(super) fn series(recorded: &[(String, f64)]) -> Vec<&str> {
    recorded.iter().map(|(series, _)| series.as_str()).collect()
}
