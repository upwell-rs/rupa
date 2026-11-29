use std::any::TypeId;

use super::{ApplyClaim, applied};

fn key(url: &str) -> (TypeId, String) {
    (TypeId::of::<ApplyClaim>(), url.to_owned())
}

#[test]
fn a_refused_claim_leaves_the_holder_s_claim_in_place() {
    let url = "test://refused-claim";
    let held = ApplyClaim::claim(key(url));

    let refused = ApplyClaim::claim(key(url));

    assert!(held.is_some(), "the first claim is taken");
    assert!(
        refused.is_none(),
        "a second claim is refused while one is held"
    );
    assert!(
        applied().contains(&key(url)),
        "the refusal leaves the holder's key"
    );
    assert!(
        ApplyClaim::claim(key(url)).is_none(),
        "a third claim is still refused"
    );
}

#[test]
fn a_dropped_claim_lets_a_later_claim_apply_and_a_kept_one_does_not() {
    let dropped = "test://dropped-claim";
    let kept = "test://kept-claim";

    drop(ApplyClaim::claim(key(dropped)));
    ApplyClaim::claim(key(kept))
        .expect("the first claim is taken")
        .keep();

    assert!(
        ApplyClaim::claim(key(dropped)).is_some(),
        "a dropped claim frees the target"
    );
    assert!(
        ApplyClaim::claim(key(kept)).is_none(),
        "a kept claim holds it for the process"
    );
}
