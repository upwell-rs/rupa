//! Executors and transaction openers forwarded through references and smart
//! pointers: `&E`, `&mut E`, `Box<E>`, `Rc<E>` and `Arc<E>` run statements and
//! open transactions exactly as `E` does.

#[cfg(feature = "async")]
use std::future::Future;
use std::rc::Rc;
use std::sync::Arc;

use super::Engine;
#[cfg(any(feature = "sync", feature = "async"))]
use super::Outcome;
#[cfg(feature = "async")]
use crate::asynchronous;
#[cfg(any(feature = "sync", feature = "async"))]
use crate::ir::Statement;
#[cfg(any(feature = "sync", feature = "async"))]
use crate::query::Expect;
#[cfg(feature = "sync")]
use crate::sync;
#[cfg(any(feature = "sync", feature = "async"))]
use crate::tx::TxOptions;

macro_rules! forward {
    ($($wrapper:ty),* $(,)?) => {$(
        impl<E: Engine + ?Sized> Engine for $wrapper {
            type Completion = E::Completion;
        }

        #[cfg(feature = "sync")]
        impl<E: sync::Executor + ?Sized> sync::Executor for $wrapper {
            type Dialect = E::Dialect;
            type Error = E::Error;

            fn dialect(&self) -> &E::Dialect {
                (**self).dialect()
            }

            fn execute(&self, statement: &Statement, expect: Expect) -> Result<Outcome, E::Error> {
                (**self).execute(statement, expect)
            }
        }

        #[cfg(feature = "sync")]
        impl<E: sync::Transactional + ?Sized> sync::Transactional for $wrapper {
            type Tx<'t>
                = E::Tx<'t>
            where
                Self: 't;

            fn begin_with(&self, options: TxOptions) -> Result<E::Tx<'_>, E::Error> {
                (**self).begin_with(options)
            }
        }

        #[cfg(feature = "async")]
        impl<E: asynchronous::Executor + ?Sized> asynchronous::Executor for $wrapper
        where
            Self: Send + Sync,
        {
            type Dialect = E::Dialect;
            type Error = E::Error;

            fn dialect(&self) -> &E::Dialect {
                (**self).dialect()
            }

            fn execute(
                &self,
                statement: &Statement,
                expect: Expect,
            ) -> impl Future<Output = Result<Outcome, E::Error>> + Send {
                (**self).execute(statement, expect)
            }
        }

        #[cfg(feature = "async")]
        impl<E: asynchronous::Transactional + ?Sized> asynchronous::Transactional for $wrapper
        where
            Self: Send + Sync,
        {
            type Tx<'t>
                = E::Tx<'t>
            where
                Self: 't;

            fn begin_with(
                &self,
                options: TxOptions,
            ) -> impl Future<Output = Result<E::Tx<'_>, E::Error>> + Send {
                (**self).begin_with(options)
            }
        }
    )*};
}

forward!(&E, &mut E, Box<E>, Rc<E>, Arc<E>);
