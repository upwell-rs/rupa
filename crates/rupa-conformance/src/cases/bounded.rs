//! Bounded and fixed-length values: `VarChar<N>`, `VarBinary<N>`, `[u8; N]`.

use super::*;
use crate::fixture::{Token, tokens};

async fn tokens_where<E: AsyncExecutor>(e: &E, cond: Expr<bool>) -> Vec<i64> {
    let rows = select::<Token>()
        .filter(cond)
        .order_by(Token::ID.asc())
        .all()
        .execute(e)
        .await
        .expect("bounded values filter and decode");

    rows.into_iter().map(|t| t.id).collect()
}

/// Bounded text, bounded bytes and fixed-length bytes round-trip byte for
/// byte, zeros included, and compare with plain text and bytes, of any
/// length, without wrapping.
pub async fn case_bounded_values_round_trip<E: AsyncExecutor>(e: &E) {
    let seeded = tokens();
    let inserted = insert::<Token>()
        .values(&seeded)
        .affected()
        .execute(e)
        .await
        .expect("bounded values bind");
    let stored = select::<Token>()
        .order_by(Token::ID.asc())
        .all()
        .execute(e)
        .await
        .expect("bounded values decode");

    assert_eq!(inserted, 2);
    assert_eq!(stored, seeded);

    assert_eq!(tokens_where(e, Token::SLUG.eq("héllo-wörld")).await, [1]);
    assert_eq!(
        tokens_where(e, Token::SLUG.eq(String::from("sixteen-chars-ok"))).await,
        [2]
    );
    assert!(
        tokens_where(e, Token::SLUG.eq("longer than the sixteen characters"))
            .await
            .is_empty()
    );
    assert_eq!(
        tokens_where(e, Token::DIGEST.eq([0xde, 0xad, 0, 0])).await,
        [1]
    );
    assert!(
        tokens_where(e, Token::DIGEST.eq([0xde, 0xad, 0, 1]))
            .await
            .is_empty()
    );
    assert_eq!(
        tokens_where(e, Token::SECRET.eq(&[0u8, 1, 2, 3, 4, 5, 6, 0][..])).await,
        [1]
    );
    assert!(
        tokens_where(e, Token::SECRET.eq(&[0u8, 1, 2, 3, 4, 5, 6][..]))
            .await
            .is_empty(),
        "trailing zero bytes are part of the value"
    );
    assert_eq!(tokens_where(e, Token::SALT.eq(vec![7u8, 0])).await, [2]);
    assert_eq!(tokens_where(e, Token::SALT.is_null()).await, [1]);
    assert_eq!(
        tokens_where(e, Token::DIGEST.in_([[1, 2, 3, 4], [9, 9, 9, 9]])).await,
        [2]
    );
}
