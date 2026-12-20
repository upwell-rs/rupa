//! Streamed results on MySQL through sqlx: the shared `rows_*` cases, on a
//! real server, one executor, pools and a single connection.

use crate::common::MySqlServer;
use crate::{MYSQL_FAILS, RECURSIVE_MANY, Sqlx, loads_on_a_pool, on_pools, on_single, shared};
use rupa_conformance::MYSQL_DDL;
use rupa_driver_sqlx::sqlx;

#[tokio::test]
async fn rows() {
    let server = MySqlServer::start().await;
    let url = server.url.as_str();
    let mut h = Sqlx {
        exec: server.connect().await,
        ddl: MYSQL_DDL,
    };

    h.exec
        .script("SET SESSION cte_max_recursion_depth = 1000000")
        .await
        .expect("deep recursion");
    shared(&mut h, RECURSIVE_MANY, MYSQL_FAILS).await;
    on_pools::<sqlx::MySql>(url, MYSQL_DDL).await;
    loads_on_a_pool::<sqlx::MySql>(url, MYSQL_DDL).await;
    on_single::<sqlx::MySql>(url, &[MYSQL_DDL]).await;
}
