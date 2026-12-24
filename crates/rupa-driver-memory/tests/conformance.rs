use rupa_conformance::{
    Blob, Blocking, Consignment, ConsignmentItem, Document, DomainOrder, Entry, File, Grant,
    Harness, Item, Label, Note, Order, Price, Review, Setting, Stack, StatusNote, SyncHarness,
    Tagged, Token,
};
use rupa_driver_memory::{AsyncMemoryDb, MemoryDb};

struct AsyncMemory(AsyncMemoryDb);

impl Harness for AsyncMemory {
    type Exec = AsyncMemoryDb;

    async fn reset(&mut self) {
        self.0 = AsyncMemoryDb::new();
        self.0
            .register::<Item>()
            .register::<Note>()
            .register::<Review>()
            .register::<Token>()
            .register::<Document>()
            .register::<Price>()
            .register::<Setting>()
            .register::<Stack>()
            .register::<Blob>()
            .register::<File>()
            .register::<Entry>()
            .register::<Order>()
            .register::<StatusNote>()
            .register::<DomainOrder>()
            .register::<Grant>()
            .register::<Tagged>()
            .register::<Consignment>()
            .register::<ConsignmentItem>()
            .register::<Label>()
            .foreign_keys::<Label>();
    }

    fn exec(&mut self) -> &mut AsyncMemoryDb {
        &mut self.0
    }
}

struct SyncMemory(Blocking<MemoryDb>);

impl Harness for SyncMemory {
    type Exec = Blocking<MemoryDb>;

    async fn reset(&mut self) {
        self.0 = Blocking(MemoryDb::new());
        self.0
            .0
            .register::<Item>()
            .register::<Note>()
            .register::<Review>()
            .register::<Token>()
            .register::<Document>()
            .register::<Price>()
            .register::<Setting>()
            .register::<Stack>()
            .register::<Blob>()
            .register::<File>()
            .register::<Entry>()
            .register::<Order>()
            .register::<StatusNote>()
            .register::<DomainOrder>()
            .register::<Grant>()
            .register::<Tagged>()
            .register::<Consignment>()
            .register::<ConsignmentItem>()
            .register::<Label>()
            .foreign_keys::<Label>();
    }

    fn exec(&mut self) -> &mut Blocking<MemoryDb> {
        &mut self.0
    }
}

/// The sync database itself, for the cases `Blocking` cannot run.
struct SyncMemoryDb(MemoryDb);

impl SyncHarness for SyncMemoryDb {
    type Exec = MemoryDb;

    fn reset(&mut self) {
        self.0 = MemoryDb::new();
        self.0
            .register::<Note>()
            .register::<Item>()
            .register::<Review>()
            .register::<Label>()
            .foreign_keys::<Label>();
    }

    fn exec(&mut self) -> &mut MemoryDb {
        &mut self.0
    }
}

#[test]
fn conformance_async() {
    pollster::block_on(rupa_conformance::run(
        &mut AsyncMemory(AsyncMemoryDb::new()),
    ));
}

#[test]
fn rows_async() {
    pollster::block_on(rupa_conformance::run_rows(&mut AsyncMemory(
        AsyncMemoryDb::new(),
    )));
}

#[test]
fn rows_sync() {
    rupa_conformance::run_rows_sync(&mut SyncMemoryDb(MemoryDb::new()));
}

#[test]
fn conformance_sync() {
    let mut h = SyncMemory(Blocking(MemoryDb::new()));
    pollster::block_on(rupa_conformance::run(&mut h));
    pollster::block_on(rupa_conformance::run_transactions(&mut h));
}

#[test]
fn locks_async() {
    let a = AsyncMemoryDb::new();
    let b = a.clone();

    pollster::block_on(async {
        rupa_conformance::run_locks(&a, &b).await;
        rupa_conformance::lock_waits(&a, &b, || async {}).await;
        rupa_conformance::cancelled_lock(&a, a.clone()).await;
    });
}

#[test]
fn locks_sync() {
    let a = Blocking(MemoryDb::new());
    let b = Blocking(a.0.clone());

    pollster::block_on(rupa_conformance::run_locks(&a, &b));
    rupa_conformance::lock_waits_sync(&a.0, &b.0);
}
