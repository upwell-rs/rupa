//! Byte fields, `Vec<u8>` and `Bytes` over the same table: both round-trip
//! every value, and both take a value in every form.

use rupa::core::__deps::bytes::Bytes;

use super::*;
use crate::fixture::{File, NewFile, SharedFile};

/// More than fits in one network packet, and no multiple of a buffer's size.
const LARGE: usize = (1 << 20) + 3;

/// Bytes that are empty, hold every byte value, end in zeros, and are large;
/// nullable ones that are absent, empty and present. In the order of `path`.
fn files() -> Vec<File> {
    let file = |path: &str, body: Vec<u8>, preview: Option<Vec<u8>>| File {
        path: path.into(),
        body,
        preview,
    };

    vec![
        file("a-empty", Vec::new(), None),
        file("b-every-byte", (0..=255).collect(), Some(Vec::new())),
        file("c-zeros", vec![0; 3], Some(vec![0xff, 0])),
        file(
            "d-large",
            (0..LARGE).map(|n| (n % 251) as u8).collect(),
            Some(vec![7; LARGE]),
        ),
    ]
}

fn shared(files: &[File]) -> Vec<SharedFile> {
    files
        .iter()
        .map(|file| SharedFile {
            path: file.path.clone().into(),
            body: file.body.clone().into(),
            preview: file.preview.clone().map(Bytes::from),
        })
        .collect()
}

/// Every stored row, as `Vec<u8>` fields and as `Bytes` fields.
async fn stored<E: Executor>(e: &E) -> (Vec<File>, Vec<SharedFile>) {
    let owned = select::<File>()
        .order_by(File::PATH.asc())
        .all()
        .execute(e)
        .await
        .expect("bytes decode into `Vec<u8>`");
    let shared = select::<SharedFile>()
        .order_by(SharedFile::PATH.asc())
        .all()
        .execute(e)
        .await
        .expect("bytes decode into `Bytes`");

    (owned, shared)
}

/// Rows written from either type read back into both, byte for byte: empty
/// is not `NULL`, zeros are kept, and a large value is whole.
pub async fn case_byte_fields_round_trip_as_either_type<E: Executor>(e: &E) {
    let files = files();
    let shared = shared(&files);
    let expected = (files.clone(), shared.clone());

    let inserted = insert::<File>()
        .values(&files)
        .affected()
        .execute(e)
        .await
        .expect("`Vec<u8>` fields bind");

    assert_eq!(inserted, 4);
    assert!(stored(e).await == expected, "written from `Vec<u8>`");

    let removed = delete::<File>()
        .affected()
        .execute(e)
        .await
        .expect("deletes");
    let inserted = insert::<SharedFile>()
        .values(&shared)
        .affected()
        .execute(e)
        .await
        .expect("`Bytes` fields bind");

    assert_eq!((removed, inserted), (4, 4));
    assert!(stored(e).await == expected, "written from `Bytes`");
}

/// How many files match `condition`.
async fn matching<E: Executor>(e: &E, condition: Expr<bool, File>) -> usize {
    select::<File>()
        .filter(condition)
        .all()
        .execute(e)
        .await
        .expect("bytes compare")
        .len()
}

/// Ids, comparisons, `set` and the fields of an insert shape take bytes in
/// the field's own type, the other one, and borrowed.
pub async fn case_byte_fields_take_every_form_of_a_value<E: Executor>(e: &E) {
    let (path, body) = (b"notes".to_vec(), vec![1_u8, 0, 2]);
    let (shared_path, preview) = (Bytes::from(path.clone()), Bytes::from_static(&[0, 9]));
    let written = insert::<SharedFile>()
        .value(&NewFile {
            path: &path,
            body: &body,
            preview: Some(&preview),
        })
        .affected()
        .execute(e)
        .await
        .expect("borrowed bytes bind");
    let expected = Some(File {
        path: path.clone(),
        body: body.clone(),
        preview: Some(preview.to_vec()),
    });

    let by_vec = get::<File>(&path).execute(e).await.expect("get");
    let by_bytes = get::<File>(&shared_path).execute(e).await.expect("get");
    let by_slice = get::<File>(&path[..]).execute(e).await.expect("get");
    let other = get::<SharedFile>(&path).execute(e).await.expect("get");
    let absent = get::<File>(&path[..4]).execute(e).await.expect("get");

    assert_eq!(written, 1);
    assert_eq!(by_vec, expected);
    assert_eq!(by_bytes, expected);
    assert_eq!(by_slice, expected);
    assert_eq!(other.map(|file| file.body.to_vec()), Some(body.clone()));
    assert_eq!(absent, None, "a prefix is another key");

    assert_eq!(matching(e, File::BODY.eq(&body)).await, 1);
    assert_eq!(matching(e, File::BODY.eq(body.clone())).await, 1);
    assert_eq!(matching(e, File::BODY.eq(&body[..2])).await, 0);
    assert_eq!(matching(e, File::PREVIEW.eq(&preview)).await, 1);
    assert_eq!(matching(e, File::PREVIEW.eq(preview)).await, 1);
    assert_eq!(matching(e, File::BODY.eq(Bytes::new())).await, 0);

    let updated = update::<File>()
        .set(File::BODY, &Bytes::new())
        .set(File::PREVIEW, &None)
        .filter(File::PATH.eq(&shared_path))
        .affected()
        .execute(e)
        .await
        .expect("bytes are set");

    assert_eq!(updated, 1);
    assert_eq!(matching(e, File::BODY.eq(Bytes::new())).await, 1);
    assert_eq!(matching(e, File::PREVIEW.is_null()).await, 1);

    let removed = delete::<SharedFile>()
        .by_id(&path)
        .affected()
        .execute(e)
        .await
        .expect("deletes by the other type");

    assert_eq!(removed, 1);
}
