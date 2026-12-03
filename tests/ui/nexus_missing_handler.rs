//! A program whose row still holds an effect cannot run.
use ordofp::HList;
use ordofp::nexus::nucleus::{Programma, Scriptor, Status};

struct Count;
struct Log;

fn main() {
    let program: Programma<'_, HList![Status<Count, u8>, Scriptor<Log, u8>], u8> =
        Status::<Count, u8>::gets(|n: &u8| *n);
    // The log is handled; the state is not, so `run` is unavailable.
    let _ = Scriptor::<Log, u8>::handle(program).run();
}
