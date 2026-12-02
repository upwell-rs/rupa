use super::*;

/// `sig` after `lifetimes::unify`, as normalized tokens.
fn unified(sig: TokenStream) -> String {
    let mut sig: FnSignature = syn::parse2(sig).expect("a signature");

    lifetimes::unify(&mut sig);

    quote!(#sig).to_string()
}

fn tokens(expected: TokenStream) -> String {
    expected.to_string()
}

#[test]
fn elided_input_lifetimes_become_rupa() {
    let sig = unified(quote! {
        fn f(&self, a: &str, b: Option<&[u8]>, c: Cow<'_, str>, d: (&i64, &'_ str))
    });

    assert_eq!(
        sig,
        tokens(quote! {
            fn f<'rupa>(&'rupa self, a: &'rupa str, b: Option<&'rupa [u8]>, c: Cow<'rupa, str>, d: (&'rupa i64, &'rupa str))
        })
    );
}

#[test]
fn named_parameters_outlive_rupa() {
    let sig = unified(quote! {
        fn f<'x, 'y>(&'x self, t: &'y i64, s: &'x str)
    });

    assert_eq!(
        sig,
        tokens(quote! {
            fn f<'rupa, 'x: 'rupa, 'y: 'rupa>(&'x self, t: &'y i64, s: &'x str)
        })
    );
}

#[test]
fn fn_types_keep_their_own_lifetimes() {
    let sig = unified(quote! {
        fn f(&self, g: &dyn Fn(&str) -> &str, h: fn(&u8) -> &u8, o: Box<dyn Send + '_>)
    });

    assert_eq!(
        sig,
        tokens(quote! {
            fn f<'rupa>(&'rupa self, g: &'rupa dyn Fn(&str) -> &str, h: fn(&u8) -> &u8, o: Box<dyn Send + 'rupa>)
        })
    );
}

#[test]
fn impl_block_async_fns_return_repo_futures() {
    let ms = quote!(::rupa::__macro_support);
    let item: syn::ItemImpl = syn::parse_quote! {
        impl Users for Fake {
            async fn by_email(&self, email: &str) -> Result<Option<User>, Error> {
                Ok(self.find(email))
            }

            fn describe(&self) -> &'static str {
                "fake"
            }
        }
    };

    assert_eq!(
        implementation::rewrite(item, &ms).to_string(),
        tokens(quote! {
            impl Users for Fake {
                fn by_email<'rupa>(&'rupa self, email: &'rupa str)
                    -> ::rupa::__macro_support::RepoFuture<'rupa, Result<Option<User>, Error> >
                {
                    ::rupa::__macro_support::RepoFuture::new(async move {
                        Ok(self.find(email))
                    })
                }

                fn describe(&self) -> &'static str {
                    "fake"
                }
            }
        })
    );
}

#[test]
fn removed_and_unknown_options_are_refused() {
    let removed = Options::parse(quote!(static_dispatch))
        .err()
        .expect("static_dispatch is refused");
    let unknown = Options::parse(quote!(dyn_compatible))
        .err()
        .expect("an unknown option is refused");

    assert!(
        removed
            .to_string()
            .starts_with("`static_dispatch` was removed")
    );
    assert_eq!(
        unknown.to_string(),
        "unknown `repository` option; expected `crate = path`"
    );
}
