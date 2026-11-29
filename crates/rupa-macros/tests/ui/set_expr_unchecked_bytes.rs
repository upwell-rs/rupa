use rupa::prelude::*;
use rupa::VarBinary;

#[derive(Debug, Entity, Updatable)]
#[entity(table = "tokens")]
pub struct Token {
    #[id]
    id: i64,
    digest: [u8; 4],
    secret: VarBinary<8>,
}

fn main() {
    let bytes: &[u8] = &[0; 9];

    let _ = Token::DIGEST.eq(bytes);
    let _ = Token::SECRET.eq(bytes);
    let _ = update::<Token>().set_expr(Token::DIGEST, bytes);
    let _ = update::<Token>().set_expr(Token::SECRET, bytes.to_vec());
}
