//! By-id lookups with borrowed keys: `&str` for text ids, `&[u8]` for byte
//! ids.

use super::*;
use crate::fixture::{Blob, Stack};
use rupa::{BytesTooLong, KeyError, VarBinary};

fn stacks() -> Vec<Stack> {
    ["main", "staging"]
        .into_iter()
        .map(|name| Stack {
            name: name.into(),
            title: format!("the {name} stack"),
        })
        .collect()
}

fn blobs() -> Vec<Blob> {
    [(&[0xde_u8, 0xad, 0, 0][..], 4), (&[1, 2, 3][..], 3)]
        .into_iter()
        .map(|(digest, size)| Blob {
            digest: VarBinary::new(digest).expect("fits"),
            size,
        })
        .collect()
}

async fn seed_keys<E: Executor>(e: &E) {
    let stacks = insert::<Stack>()
        .values(&stacks())
        .affected()
        .execute(e)
        .await
        .expect("seed stacks");
    let blobs = insert::<Blob>()
        .values(&blobs())
        .affected()
        .execute(e)
        .await
        .expect("seed blobs");

    assert_eq!((stacks, blobs), (2, 2));
}

/// `get` and `delete().by_id` take a `&str` for a `String` id and a
/// `&[u8]` for a byte id, and agree with the owned id.
pub async fn case_by_id_with_borrowed_keys<E: Executor>(e: &E) {
    seed_keys(e).await;

    let name: &str = "main";
    let digest: &[u8] = &[0xde, 0xad, 0, 0];
    let main = get::<Stack>(name).execute(e).await.expect("get by &str");
    let owned = get::<Stack>(&String::from(name))
        .execute(e)
        .await
        .expect("get by &String");
    let blob = get::<Blob>(digest).execute(e).await.expect("get by &[u8]");

    assert_eq!(
        main.as_ref().map(|s| s.title.as_str()),
        Some("the main stack")
    );
    assert_eq!(owned, main);
    assert_eq!(blob.map(|b| b.size), Some(4));
    assert_eq!(get::<Stack>("Main").execute(e).await.expect("get"), None);
    assert_eq!(
        get::<Blob>(&digest[..3]).execute(e).await.expect("get"),
        None,
        "a prefix is another key"
    );

    let removed = delete::<Stack>()
        .by_id("staging")
        .affected()
        .execute(e)
        .await
        .expect("delete by &str");
    let removed_blob = delete::<Blob>()
        .by_id(&[1_u8, 2, 3][..])
        .build::<bool>()
        .execute(e)
        .await
        .expect("delete by &[u8]");
    let left = select::<Stack>().all().execute(e).await.expect("select");

    assert_eq!(removed, 1);
    assert!(removed_blob);
    assert_eq!(
        left.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(),
        ["main"]
    );
}

/// A key longer than a bounded id is refused before the query runs, with
/// `ResultError::Key`, and is never truncated to match a row.
pub async fn case_by_id_refuses_a_key_its_id_cannot_hold<E: Executor>(e: &E) {
    seed_keys(e).await;

    let long: &[u8] = &[0xde, 0xad, 0, 0, 0, 0, 0, 0, 0];
    let refused = KeyError::Bytes(BytesTooLong { max: 8, len: 9 });
    let got = get::<Blob>(long).execute(e).await.expect_err("refused");
    let deleted = delete::<Blob>()
        .by_id(long)
        .affected()
        .execute(e)
        .await
        .expect_err("refused");
    let left = select::<Blob>().all().execute(e).await.expect("select");

    assert!(matches!(got.result_error(), Some(ResultError::Key(key)) if *key == refused));
    assert!(matches!(deleted.result_error(), Some(ResultError::Key(key)) if *key == refused));
    assert_eq!(left.len(), 2, "a refused delete removes nothing");
}
