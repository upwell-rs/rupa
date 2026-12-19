//! Tests of the apply options and their builders.

use super::*;
use crate::VersionScheme;

const CHAINED: ApplyOptions = ApplyOptions::new()
    .order(Order::AllowLate)
    .init(Init::FullReplay);

fn version() -> Version {
    VersionScheme::Numbered.parse("7").expect("valid number")
}

#[test]
fn new_is_the_default_options() {
    assert_eq!(ApplyOptions::new(), ApplyOptions::DEFAULT);
    assert_eq!(ApplyOptions::new(), ApplyOptions::default());
}

#[test]
fn order_sets_only_the_order() {
    let options = ApplyOptions::new().order(Order::AllowLate);

    assert_eq!(options.order, Order::AllowLate);
    assert_eq!(options.through, None);
    assert_eq!(options.init, Init::PreferSnapshot);
}

#[test]
fn through_sets_only_the_through_version() {
    let options = ApplyOptions::new().through(version());

    assert_eq!(options.order, Order::Strict);
    assert_eq!(options.through, Some(version()));
    assert_eq!(options.init, Init::PreferSnapshot);
}

#[test]
fn init_sets_only_the_init() {
    let options = ApplyOptions::new().init(Init::FullReplay);

    assert_eq!(options.order, Order::Strict);
    assert_eq!(options.through, None);
    assert_eq!(options.init, Init::FullReplay);
}

#[test]
fn a_chain_sets_all_three() {
    let options = ApplyOptions::new()
        .order(Order::AllowLate)
        .through(version())
        .init(Init::FullReplay);

    assert_eq!(options.order, Order::AllowLate);
    assert_eq!(options.through, Some(version()));
    assert_eq!(options.init, Init::FullReplay);
}

#[test]
fn a_chain_without_a_version_is_const() {
    assert_eq!(CHAINED.order, Order::AllowLate);
    assert_eq!(CHAINED.through, None);
    assert_eq!(CHAINED.init, Init::FullReplay);
}
