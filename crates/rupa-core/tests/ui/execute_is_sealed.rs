use rupa_core::exec::Execute;
use rupa_core::sync::Executor;

struct Mine;

impl<E: Executor + ?Sized> Execute<E, ()> for Mine {
    fn execute(self, _engine: &E) -> impl Sized {}
}

fn main() {}
