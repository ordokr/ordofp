//! A handler cannot resume a continuation twice.
use std::convert::Infallible;

use ordofp::nexus::nucleus::{Effectus, Progressus, Resumptio, Tractator};

/// Ask for a fresh number.
struct Fresh;

enum FreshOp<'a, K> {
    Next(Resumptio<'a, u32, K>),
}

impl<'a> Effectus<'a> for Fresh {
    type Op<K: 'a> = FreshOp<'a, K>;

    fn map_k<K: 'a, L: 'a>(op: FreshOp<'a, K>, f: Box<dyn FnOnce(K) -> L + 'a>) -> FreshOp<'a, L> {
        match op {
            FreshOp::Next(k) => FreshOp::Next(k.map(f)),
        }
    }
}

struct Twice;

impl<'a> Tractator<'a> for Twice {
    type Effectus = Fresh;
    type Exitus<A: 'a> = A;
    type Causa = Infallible;

    fn respond<K: 'a>(&mut self, op: FreshOp<'a, K>) -> Progressus<K, Infallible> {
        match op {
            FreshOp::Next(k) => {
                let _first = k.resume(1);
                // Running the rest of the program a second time is rejected.
                Progressus::Perge(k.resume(2))
            }
        }
    }

    fn finish<A: 'a>(self, value: A) -> A {
        value
    }

    fn abort<A: 'a>(self, reason: Infallible) -> A {
        match reason {}
    }
}

fn main() {}
