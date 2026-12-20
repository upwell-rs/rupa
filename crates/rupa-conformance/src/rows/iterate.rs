//! Reading an iterator, named as `poll` names reading a stream.

pub fn next<I: Iterator>(items: &mut I) -> Option<I::Item> {
    items.next()
}

pub fn collect<I: Iterator>(items: I) -> Vec<I::Item> {
    items.collect()
}
