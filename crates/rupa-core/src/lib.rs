//! Sans-IO core of RUPA: values, the query IR, the typed builder, and the
//! entity, row and dialect traits. Nothing here touches a connection.
//!
//! Execution comes in two modes with the same names: `sync` (feature
//! `sync`) and `asynchronous` (feature `async`). Each defines its
//! `Executor`, `Transaction`, `Transactional`, `TxConnection`, `Tx`, `Pool`,
//! `OwnedTx`, `Connect`, `SecureTransactional` and `Portal` (streamed
//! results, see [`fetch`]). With neither feature,
//! only the sans-IO layer is built.

#![warn(missing_docs)]

pub mod aggregate;
#[cfg(feature = "async")]
pub mod asynchronous;
pub mod binary;
pub mod builder;
mod byte_forms;
pub mod capability;
#[cfg(feature = "chrono")]
pub mod chrono_text;
pub mod column;
pub mod config;
pub mod connection;
pub mod cursor;
pub mod custom;
#[cfg(feature = "decimal")]
pub mod decimal;
pub mod dialect;
/// Entities: tables, their ids and row decoding.
pub mod entity;
#[cfg(feature = "dynamic")]
mod erased;
/// Error types shared by the core and drivers.
pub mod error;
pub mod exec;
pub mod expr;
pub mod fetch;
pub mod filter;
pub mod ir;
pub mod join;
pub mod key;
pub mod lock;
pub mod model;
pub mod order;
pub mod page;
pub mod pool;
#[cfg(any(feature = "sync", feature = "async"))]
mod portal;
pub mod prepared;
pub mod query;
#[cfg(all(feature = "dynamic", feature = "async"))]
pub mod registry;
pub mod repo;
pub mod row;
pub mod schema;
pub mod scope;
pub mod security;
pub mod sem;
pub mod subquery;
#[cfg(feature = "sync")]
pub mod sync;
pub mod tx;
pub mod value;
pub mod varchar;

#[doc(hidden)]
pub use column::__private;

/// The crates whose types rupa-core implements traits for, so
/// dialect modules in other crates can name them under the same features.
/// Not public API.
#[doc(hidden)]
pub mod __deps {
    pub use bytes;
    #[cfg(feature = "chrono")]
    pub use chrono;
    #[cfg(feature = "uuid")]
    pub use uuid;
}

/// Paths used by `rupa-macros` output. Not public API.
#[doc(hidden)]
pub mod __macro_support {
    pub use crate::__private::*;
    pub use crate::aggregate::rows::{FinishRows, RowsOf, SortBy, SortRows};
    pub use crate::aggregate::{avg, count, count_all, count_distinct, max, min, sum};
    #[cfg(feature = "async")]
    pub use crate::builder::upsert_entity;
    pub use crate::builder::{delete, get, get_slots, insert, raw, select, update};
    pub use crate::capability::{
        CanDelete, CanGet, CanInsert, CanUpdateColumns, Insertable, Keyed, NoKey, Updatable,
        insert_row, shape_key, update_row,
    };
    pub use crate::column::ReadAs;
    pub use crate::column::{
        Column, ColumnMeta, Encoding, Generated, JsonKind, Kinded, Reference, Scalar, ScalarCodec,
        StorageKind, Stored,
    };
    #[cfg(feature = "async")]
    pub use crate::connection::PortalConnection;
    pub use crate::connection::complete_static;
    pub use crate::connection::{
        Connection, DynConnection, DynPortal, OpenTransaction, RepoOn, TxEnd,
    };
    #[cfg(feature = "sync")]
    pub use crate::connection::{
        complete_dyn, complete_now, complete_static_dyn, complete_static_now,
    };
    #[cfg(feature = "async")]
    pub use crate::connection::{complete_dyn_awaited, complete_static_dyn_awaited};
    pub use crate::cursor::{
        CursorRows, FixedColumn, GroupKey, JoinShape, RelationEdge, RelationKey, Side,
        SourceColumn, SourceKeys, cursor_unique, fixed_width, unique_order,
    };
    pub use crate::custom::{
        ArrayElement, Composite, CompositeField, CompositeValue, CustomType, EnumLabel, EnumValue,
        TypeName,
    };
    pub use crate::dialect::{
        Capability, CapabilityMarker, Dialect, DslAvailable, DynDialect, Supports, caps,
    };
    pub use crate::entity::{Entity, FromRow, IdValues, KeyReference, Relation, UniqueKey};
    pub use crate::error::ResultError;
    pub use crate::error::{DatabaseError, DecodeError, DslError};
    #[cfg(feature = "async")]
    pub use crate::exec::Awaited;
    pub use crate::exec::ExecError;
    #[cfg(feature = "sync")]
    pub use crate::exec::{Immediate, now};
    pub use crate::expr::{Expr, IntoExpr, IntoOperand};
    pub use crate::expr::{ExprOps, IntoCondition, in_items};
    #[cfg(feature = "async")]
    pub use crate::fetch::Stream;
    pub use crate::fetch::{Batch, Rows};
    pub use crate::filter::{Conditions, Filter, JoinFilter, within, within_join};
    pub use crate::ir::{BinOp, DslConstant, DslFnDef, ExprNode, JoinKind, TableRef};
    pub use crate::ir::{ColumnRef, SourceId};
    pub use crate::join::{
        Admits, At, Fwd, JoinPart, JoinTo, Opt, PartOf, Plain, Referenced, RefersTo, RefersToKey,
        Rel, Rev, key_relation_on, relation_on, source_col,
    };
    pub use crate::join::{Has, Sources, Src};
    pub use crate::key::{IdArg, KeyError, KeyRefs, KeyWriter, entity_key, get_key};
    pub use crate::model::{
        Aliased, BatchLoads, GroupsHaving, Handles, LoadField, Loaded, Model, ModelAggregate,
        ModelColumn, ModelSelect, Part, Plan, QueryFilter, QueryHaving, Reach, RowField,
        aggregate_field, from_source, join_on, link, link_via, one_child, onto, onto_via,
        presence_check, present,
    };
    pub use crate::prepared::RowRefs;
    pub use crate::prepared::{Bind, Placeholder, StaticQuery, StaticStatement};
    pub use crate::query::Query;
    pub use crate::repo::{DynRepository, ErrInto, RepoIter};
    #[cfg(feature = "async")]
    pub use crate::repo::{
        RepoFuture, RepoStream, open_stream, open_stream_dyn, open_stream_inline,
        open_stream_inline_dyn, stream, stream_dyn,
    };
    #[cfg(feature = "sync")]
    pub use crate::repo::{open_rows, open_rows_dyn, rows, rows_dyn};
    pub use crate::row::Row;
    pub use crate::row::scalar::first as scalar_row;
    pub use crate::scope::{Free, InJoin, Merge, Merged};
    #[cfg(feature = "sync")]
    pub use crate::sync::Portal as SyncPortal;
    pub use crate::tx::TxOptions;
    pub use crate::value::{Comparable, Ordered, ScalarColumn, SqlType, Value, ValueRef};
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

pub use aggregate::{
    Averageable, CountAll, Countable, MinMax, Summable, avg, count, count_all, count_distinct, max,
    min, sum,
};
pub use binary::{BytesTooLong, VarBinary};
pub use builder::{ExcludedJson, delete, excluded, get, insert, raw, select, update};
pub use capability::{
    CanDelete, CanGet, CanInsert, CanUpdateColumns, Insertable, Keyed, NoKey, RowKey, Updatable,
};
pub use column::{
    Column, ColumnMeta, Dynamic, Generated, JsonKind, ReadAs, Reference, Scalar, SetExpr, SetValue,
    StorageKind,
};
pub use config::{DbConfig, PoolConfig};
#[cfg(feature = "async")]
pub use connection::PortalConnection;
pub use connection::{Connection, DynConnection, DynPortal, OpenTransaction, RepoOn, TxEnd};
pub use cursor::{Cursor, CursorError, CursorPage};
pub use custom::{
    ArrayElement, ArrayValue, Composite, CompositeField, CompositeValue, CustomKind, CustomType,
    EnumLabel, EnumValue, FieldMismatch, LabelBits, LabelSet, SetBits, TypeName, UnknownBit,
    UnknownLabel,
};
#[cfg(feature = "decimal")]
pub use decimal::{Decimal, DecimalError};
pub use dialect::{
    Capability, Dialect, DialectId, DslAvailable, DynDialect, Memory, MySql, Postgres, Sqlite,
    Supports,
};
pub use entity::{Entity, FromRow, IdValues, KeyReference, Relation, UniqueKey};
pub use error::{
    Clause, ConflictError, ConflictKind, ConnectError, ConnectionKind, ConstraintKind,
    DatabaseError, DecodeError, DecodeReason, DslError, ErrorKind, ResultError, RowError,
    RowSource, SourceError, TimeoutKind, TxError,
};
#[cfg(feature = "async")]
pub use exec::Awaited;
pub use exec::{Buffered, Engine, ExecError, Execute, Outcome, Pending, Step, Streamed};
#[cfg(feature = "sync")]
pub use exec::{Immediate, now};
pub use expr::collection::{ArrayColumn, Collection, CollectionOps};
pub use expr::{
    CastTarget, Expr, ExprOps, InList, IntoCondition, IntoExpr, IntoOperand, JsonPath, bind, json,
};
pub use fetch::Batch;
pub use filter::{Filter, JoinFilter};
pub use join::{
    Admits, At, Fwd, Has, Inner, JoinBuilder, JoinCondition, JoinHaving, JoinOnto, JoinPart,
    JoinTo, Left, OffsetRow, Opt, PartOf, PendingJoin, Plain, Referenced, RefersTo, Rel, Rev,
    Source, Sources, Src, source_col,
};
pub use key::{IdArg, KeyError, KeyWriter};
pub use model::{LoadError, Model, ModelAggregate, ModelColumn, ModelSelect};
pub use order::Order;
pub use page::{Page, Paged, PagedError};
pub use pool::{PoolStatus, Pooled};
pub use query::{AffectedResult, Expect, Output, Query, QueryResult, RowsResult, Upserted};
#[cfg(all(feature = "dynamic", feature = "async"))]
pub use registry::{Database, Driver, Registry};
pub use repo::{DynRepository, RepoIter};
#[cfg(feature = "async")]
pub use repo::{RepoFuture, RepoStream};
pub use row::{Row, RowCursor};
pub use scope::{
    Agg, Correlated, CorrelatesWith, Free, InJoin, InJoinWith, Merge, Merged, Outer, Over,
    Projected, ProjectedCorrelated, ProjectedInJoin, RowScope, Unscoped, Within, WithinCorrelated,
    WithinCorrelatedGroup, WithinGroup, WithinJoin, WithinJoinGroup,
};
pub use security::{SecureTx, SecurityContext};
pub use subquery::{
    ColumnQuery, CorrelatedColumn, CorrelatedSelect, ExistsQuery, exists, not_exists, scalar,
};
pub use tx::{IsolationLevel, TxAccess, TxOptions};
pub use value::{Comparable, Json, Ordered, ScalarColumn, SqlType, Text, Value, ValueRef};
pub use varchar::{TooLong, VarChar};

/// The names most code needs: `use rupa_core::prelude::*`.
pub mod prelude {
    pub use crate::exec::Execute as _;
    pub use crate::{
        CollectionOps, Column, Composite, Cursor, CursorPage, Entity, EnumValue, Expr, ExprOps,
        Filter, FromRow, Insertable, IntoExpr, Json, JsonKind, Model, Page, Paged, Query, Relation,
        Scalar, Updatable, Upserted, avg, bind, count, count_all, count_distinct, delete, excluded,
        exists, get, insert, max, min, not_exists, raw, scalar, select, sum, update,
    };
}
