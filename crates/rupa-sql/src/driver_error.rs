//! The error enum every SQL driver declares, written once.

/// Declares a SQL driver's error type: the database's own error (`Db`) next
/// to the variants every driver shares (rendering, result shaping,
/// transaction misuse, pool checkout), with `thiserror` impls, `From`
/// conversions, [`ExecError`](rupa_core::exec::ExecError) and a conversion
/// into [`rupa_core::DatabaseError`].
///
/// Driver-specific variants may follow `Db`; each wraps a typed error that is
/// displayed transparently and constructed explicitly (no `From` conversion).
///
/// An optional `outcome_unknown = |e: &Db| ..;` after the enum says which
/// `Db` errors lost the database's answer (IO, protocol), for
/// [`ExecError::outcome_unknown`](rupa_core::exec::ExecError::outcome_unknown);
/// without it every `Db` error does. The shared variants are raised before
/// anything is sent or after the answer arrived, so they never do; extra
/// variants always do.
///
/// An optional `kind = |e: &Db| ..;` after that maps `Db` errors onto
/// [`ErrorKind`](rupa_core::ErrorKind) for
/// [`ExecError::kind`](rupa_core::exec::ExecError::kind), usually through
/// [`error_kind`](crate::error_kind); without it they are `Other`. The shared
/// variants map themselves: a result error and a transaction error by their
/// own `kind()`, a pool checkout failure by
/// [`CheckoutError::kind_of`](rupa_core::pool::CheckoutError::kind_of), the
/// rest to `Other`; extra variants are `Other`.
///
/// Optional `constraint = |e: &Db| ..;`, `table = ..;` and `column = ..;`
/// after that, in this order, borrow those details from `Db` errors for
/// [`ExecError::constraint`](rupa_core::exec::ExecError::constraint) and its
/// siblings; without them, and for every other variant, they are `None`.
///
/// An optional `from = |e: Db| ..;` last turns a `Db` error into the error
/// it stands for, such as a [`Fields`](rupa_core::custom::FieldMismatch) a
/// parameter's encoder found; without it a `Db` error stays one.
///
/// The calling crate must depend on `thiserror`.
///
/// ```ignore
/// rupa_sql::driver_error! {
///     /// Everything that can go wrong running a statement on SQLite.
///     pub enum SqliteError {
///         /// SQLite reported an error.
///         Db(rusqlite::Error),
///     }
///     outcome_unknown = |e: &rusqlite::Error| !matches!(e, rusqlite::Error::SqliteFailure(..));
///     kind = |e: &rusqlite::Error| match e {
///         rusqlite::Error::SqliteFailure(e, _) => rupa_sql::error_kind::sqlite(e.extended_code),
///         _ => rupa_core::ErrorKind::Other,
///     };
/// }
/// ```
#[macro_export]
#[doc(hidden)]
macro_rules! driver_error {
    (@detail $detail:ident, $db:ty) => {};
    (@detail $detail:ident, $db:ty, $read:expr) => {
        fn $detail(&self) -> ::std::option::Option<&str> {
            let read: fn(&$db) -> ::std::option::Option<&str> = $read;

            match self {
                Self::Db(e) => read(e),
                #[allow(unreachable_patterns)]
                _ => ::std::option::Option::None,
            }
        }
    };
    (
        $(#[$meta:meta])*
        $vis:vis enum $name:ident {
            $(#[$db_meta:meta])*
            Db($db:ty)
            $(, $(#[$extra_meta:meta])* $extra:ident($extra_ty:ty))* $(,)?
        }
        $(outcome_unknown = $outcome_unknown:expr;)?
        $(kind = $kind:expr;)?
        $(constraint = $constraint:expr;)?
        $(table = $table:expr;)?
        $(column = $column:expr;)?
        $(from = $from:expr;)?
    ) => {
        $(#[$meta])*
        #[derive(Debug, ::thiserror::Error)]
        #[non_exhaustive]
        $vis enum $name {
            /// The statement could not be rendered in the driver's dialect.
            #[error("rendering failed: {0}")]
            Render(#[from] $crate::RenderError),
            $(#[$db_meta])*
            #[error("{0}")]
            Db(#[source] $db),
            /// The rows did not fit the query's result type.
            #[error("{0}")]
            Result(#[from] $crate::__private::rupa_core::ResultError),
            /// The transaction API was misused.
            #[error("{0}")]
            Tx(#[from] $crate::__private::rupa_core::TxError),
            /// A value the driver cannot bind, e.g. a type whose cargo feature
            /// (`chrono`, `uuid`) the driver was built without.
            #[error("cannot bind {0}")]
            Bind(::std::string::String),
            /// A composite value whose Rust type declares other fields than
            /// the database's type has; nothing was sent. Boxed, so the
            /// error stays small; the source is the box.
            #[error("cannot bind a composite value")]
            Fields(
                #[source]
                ::std::boxed::Box<$crate::__private::rupa_core::custom::FieldMismatch>,
            ),
            /// A script that cannot be split into statements exactly; nothing
            /// of it was sent.
            #[error("{0}")]
            Script(#[from] $crate::script::SplitError),
            /// No pooled connection could be obtained (e.g. a timeout).
            #[error("connection pool: {0}")]
            Pool(#[source] ::std::boxed::Box<dyn ::std::error::Error + ::std::marker::Send + ::std::marker::Sync>),
            $(
                $(#[$extra_meta])*
                #[error(transparent)]
                $extra($extra_ty),
            )*
        }

        impl $crate::__private::rupa_core::exec::ExecError for $name {
            fn result_error(&self) -> ::std::option::Option<&$crate::__private::rupa_core::ResultError> {
                match self {
                    Self::Result(e) => ::std::option::Option::Some(e),
                    _ => ::std::option::Option::None,
                }
            }

            fn outcome_unknown(&self) -> bool {
                match self {
                    #[allow(unused_variables)]
                    Self::Db(e) => {
                        $(
                            let classify: fn(&$db) -> bool = $outcome_unknown;

                            return classify(e);
                        )?
                        #[allow(unreachable_code)]
                        true
                    }
                    Self::Render(_)
                    | Self::Result(_)
                    | Self::Tx(_)
                    | Self::Bind(_)
                    | Self::Fields(_)
                    | Self::Script(_)
                    | Self::Pool(_) => false,
                    #[allow(unreachable_patterns)]
                    _ => true,
                }
            }

            fn kind(&self) -> $crate::__private::rupa_core::ErrorKind {
                match self {
                    #[allow(unused_variables)]
                    Self::Db(e) => {
                        $(
                            let classify: fn(&$db) -> $crate::__private::rupa_core::ErrorKind = $kind;

                            return classify(e);
                        )?
                        #[allow(unreachable_code)]
                        $crate::__private::rupa_core::ErrorKind::Other
                    }
                    Self::Result(e) => e.kind(),
                    Self::Tx(e) => e.kind(),
                    Self::Pool(e) => $crate::__private::rupa_core::pool::CheckoutError::kind_of(&**e),
                    Self::Render(_) | Self::Bind(_) | Self::Fields(_) | Self::Script(_) => {
                        $crate::__private::rupa_core::ErrorKind::Other
                    }
                    #[allow(unreachable_patterns)]
                    _ => $crate::__private::rupa_core::ErrorKind::Other,
                }
            }

            $crate::driver_error!(@detail constraint, $db $(, $constraint)?);
            $crate::driver_error!(@detail table, $db $(, $table)?);
            $crate::driver_error!(@detail column, $db $(, $column)?);
        }

        impl ::std::convert::From<$db> for $name {
            fn from(e: $db) -> Self {
                $(
                    let from: fn($db) -> Self = $from;

                    return from(e);
                )?
                #[allow(unreachable_code)]
                Self::Db(e)
            }
        }

        impl ::std::convert::From<$name> for $crate::__private::rupa_core::DatabaseError {
            fn from(e: $name) -> Self {
                Self::new(e)
            }
        }
    };
}
