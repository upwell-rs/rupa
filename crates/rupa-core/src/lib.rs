//! Sans-IO core of RUPA: values, the query IR, the typed builder, and the
//! entity, row and dialect traits. Nothing here touches a connection.

#![warn(missing_docs)]

pub mod binary;
pub mod builder;
pub mod capability;
#[cfg(feature = "chrono")]
pub mod chrono_text;
pub mod column;
pub mod config;
pub mod connection;
#[cfg(feature = "decimal")]
pub mod decimal;
pub mod dialect;
/// Entities: tables, their ids and row decoding.
pub mod entity;
#[cfg(feature = "dynamic")]
pub mod erased;
/// Error types shared by the core and drivers.
pub mod error;
pub mod exec;
pub mod expr;
pub mod ir;
pub mod join;
pub mod key;
pub mod lock;
pub mod pool;
pub mod query;
#[cfg(all(feature = "dynamic", feature = "async"))]
pub mod registry;
pub mod repo;
pub mod row;
pub mod schema;
pub mod security;
pub mod sem;
pub mod tx;
pub mod value;
pub mod varchar;

#[doc(hidden)]
pub use column::__private;

/// The optional crates whose types rupa-core implements traits for, so
/// dialect modules in other crates can name them under the same features.
/// Not public API.
#[doc(hidden)]
pub mod __deps {
    #[cfg(feature = "chrono")]
    pub use chrono;
    #[cfg(feature = "uuid")]
    pub use uuid;
}

/// Paths used by `rupa-macros` output. Not public API.
#[doc(hidden)]
pub mod __macro_support {
    pub use crate::__private::*;
    pub use crate::builder::upsert_entity;
    pub use crate::builder::{delete, get, insert, raw, select, update};
    pub use crate::capability::{Deletable, Gettable, Insertable, Keyed, NoKey, Updatable, key_of};
    pub use crate::column::ReadAs;
    pub use crate::column::{
        Column, ColumnMeta, Encoding, Generated, JsonCodec, JsonKind, Kinded, NullableJsonCodec,
        Reference, Scalar, ScalarCodec, StorageKind, Stored,
    };
    #[cfg(feature = "async")]
    pub use crate::connection::complete_dyn_awaited;
    pub use crate::connection::{
        Connection, DynConnection, OpenTransaction, RepoOn, TxEnd, complete, complete_dyn,
    };
    pub use crate::dialect::{Capability, CapabilityMarker, Dialect, DslAvailable, Supports, caps};
    pub use crate::entity::{Entity, FromRow, IdValues, KeyReference, Relation, UniqueKey};
    pub use crate::error::ResultError;
    pub use crate::error::{DatabaseError, DslError};
    #[cfg(feature = "async")]
    pub use crate::exec::Awaited;
    pub use crate::exec::ExecError;
    #[cfg(feature = "async")]
    pub use crate::exec::block::block_in_place;
    pub use crate::exec::{Immediate, now};
    pub use crate::expr::{Expr, IntoExpr};
    pub use crate::expr::{ExprOps, IntoCondition};
    pub use crate::ir::{BinOp, DslFnDef, ExprNode, TableRef};
    pub use crate::ir::{ColumnRef, SourceId};
    pub use crate::join::{
        Admits, At, Fwd, JoinPart, JoinTo, Joined, Opt, PartOf, Plain, Referenced, RefersTo,
        RefersToKey, Rel, Rev, key_relation_on, relation_on, source_col,
    };
    pub use crate::query::Query;
    pub use crate::repo::DynRepository;
    pub use crate::row::Row;
    pub use crate::tx::TxOptions;
    pub use crate::value::Value;
    pub use ::std::boxed::Box;
    pub use ::std::clone::Clone;
    pub use ::std::future::Future;
    pub use ::std::marker::Send;
    pub use ::std::option::Option;
    pub use ::std::pin::Pin;
    pub use ::std::result::Result;
    pub use ::std::sync::Arc;
    pub use ::std::vec::Vec;
}

pub use binary::{BytesTooLong, VarBinary};
pub use builder::{delete, excluded, get, insert, raw, select, update};
pub use capability::{Deletable, Gettable, Insertable, Keyed, NoKey, RowKey, Updatable};
pub use column::{
    Column, ColumnMeta, Dynamic, Generated, JsonKind, ReadAs, Reference, Scalar, StorageKind,
};
pub use config::{DbConfig, PoolConfig};
pub use connection::{Connection, DynConnection, OpenTransaction, RepoOn, TxEnd};
#[cfg(feature = "decimal")]
pub use decimal::{Decimal, DecimalError};
pub use dialect::{
    Capability, Dialect, DialectId, DslAvailable, DynDialect, Memory, MySql, Postgres, Sqlite,
    Supports,
};
pub use entity::{Entity, FromRow, IdValues, KeyReference, Relation, UniqueKey};
#[cfg(all(feature = "dynamic", feature = "async"))]
pub use erased::{BoxAsyncExecutor, BoxAsyncTx};
#[cfg(feature = "dynamic")]
pub use erased::{BoxExecutor, BoxTx};
pub use error::{
    ConflictError, ConflictKind, ConnectError, ConnectionKind, ConstraintKind, DatabaseError,
    DecodeError, DslError, ErrorKind, ResultError, RowError, TimeoutKind, TxError,
};
#[cfg(feature = "async")]
pub use exec::{AsyncExecutor, Awaited, Blocking};
pub use exec::{Completion, Engine, ExecError, Executed, Executor, Immediate, Outcome, now};
pub use expr::{
    CastTarget, Expr, ExprOps, IntoCondition, IntoExpr, IntoOperand, JsonPath, bind, json,
};
pub use join::{
    Admits, At, Fwd, Has, Inner, IntoJoined, JoinBuilder, JoinOnto, JoinPart, JoinTo, Joined, Left,
    OffsetRow, Opt, PartOf, PendingJoin, Plain, Referenced, RefersTo, Rel, Rev, Source, Sources,
    Src, source_col,
};
pub use key::{IdArg, KeyError, KeyWriter};
#[cfg(feature = "async")]
pub use pool::{AsyncConnect, AsyncPool, OwnedAsyncTx, SingleConnection};
pub use pool::{Connect, OwnedTx, Pool, PoolStatus, Pooled, SyncConnect};
pub use query::{AffectedResult, Expect, Output, Query, QueryResult, RowsResult, Upserted};
#[cfg(all(feature = "dynamic", feature = "async"))]
pub use registry::{Database, Driver, Registry};
pub use repo::DynRepository;
pub use row::{Row, RowCursor};
#[cfg(feature = "async")]
pub use security::AsyncSecureTransactional;
pub use security::{SecureTransactional, SecureTx, SecurityContext};
#[cfg(feature = "async")]
pub use tx::{AsyncTransaction, AsyncTransactional, AsyncTx, AsyncTxConnection};
pub use tx::{IsolationLevel, Transaction, Transactional, Tx, TxAccess, TxConnection, TxOptions};
pub use value::{Comparable, Json, ScalarColumn, SqlType, Text, Value};
pub use varchar::{TooLong, VarChar};

/// The names most code needs: `use rupa_core::prelude::*`.
pub mod prelude {
    pub use crate::{
        Column, Deletable, Entity, Expr, ExprOps, FromRow, Gettable, Insertable, IntoExpr, Json,
        JsonKind, Query, Relation, Scalar, Updatable, Upserted, bind, delete, excluded, get,
        insert, raw, select, update,
    };
}
