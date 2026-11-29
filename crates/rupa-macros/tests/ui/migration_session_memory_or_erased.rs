// The memory backend and the erased `Database` run no migrations: neither is
// a migration session in either mode.
fn sync_session<S: rupa::migrate::sync::Session>() {}
fn async_session<S: rupa::migrate::asynchronous::Session>() {}
fn main() {
    sync_session::<rupa_driver_memory::MemoryDb>();
    async_session::<rupa_driver_memory::MemoryDb>();
    sync_session::<rupa::Database>();
    async_session::<rupa::Database>();
}
