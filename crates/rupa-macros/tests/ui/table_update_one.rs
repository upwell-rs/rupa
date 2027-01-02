rupa::table!(Accounts = "accounts" {
    #[id]
    id: i64,
    nick: String,
});

/// A patch without an id: it applies to a filter, never to one row.
#[derive(rupa::Updatable)]
#[updatable(entity = Accounts)]
struct Rename {
    nick: Option<String>,
}

fn main() {
    let _ = rupa::update::<Accounts>().values(&Rename { nick: None });
}
