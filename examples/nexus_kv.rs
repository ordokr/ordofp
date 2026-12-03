//! A user-defined effect under two interpreters (Nexus `nucleus`).
//!
//! `Store` is a key-value request with explicit response types. One transfer
//! program runs under a file-backed interpreter for the application and a
//! deterministic in-memory interpreter for tests; both must produce the same
//! result and the same operation trace. Both handlers are borrowed (`&mut`),
//! so their data and traces stay inspectable after the run.
//!
//! Run with `cargo run --example nexus_kv --features nexus`.

use std::collections::BTreeMap;
use std::convert::Infallible;
use std::io::ErrorKind;
use std::path::PathBuf;

use ordofp::HList;
use ordofp::nexus::nucleus::{
    Effectus, Erratum, Membrum, Programma, Progressus, Resumptio, Tractator,
};

/// A string key-value store.
struct Store;

/// The operations of [`Store`], each with exactly one continuation.
enum StoreOp<'a, K> {
    /// Read `key`; the response is its value, if any.
    Get(String, Resumptio<'a, Option<String>, K>),
    /// Write `key`; the response is `()`.
    Put(String, String, Resumptio<'a, (), K>),
}

impl<'a> Effectus<'a> for Store {
    type Op<K: 'a> = StoreOp<'a, K>;

    fn map_k<K: 'a, L: 'a>(op: StoreOp<'a, K>, f: Box<dyn FnOnce(K) -> L + 'a>) -> StoreOp<'a, L> {
        match op {
            StoreOp::Get(key, k) => StoreOp::Get(key, k.map(f)),
            StoreOp::Put(key, value, k) => StoreOp::Put(key, value, k.map(f)),
        }
    }
}

fn get<'a, R, I>(key: &str) -> Programma<'a, R, Option<String>>
where
    R: Membrum<'a, Store, I> + 'a,
{
    let key = key.to_owned();
    Programma::perform::<Store, I>(move |k| StoreOp::Get(key, k))
}

fn put<'a, R, I>(key: &str, value: String) -> Programma<'a, R, ()>
where
    R: Membrum<'a, Store, I> + 'a,
{
    let key = key.to_owned();
    Programma::perform::<Store, I>(move |k| StoreOp::Put(key, value, k))
}

/// Domain failure: not enough funds.
struct Overdrawn;
type Bank = HList![Store, Erratum<Overdrawn, String>];

fn balance<'a>(account: &'static str) -> Programma<'a, Bank, u64> {
    get(account).map(|v| v.and_then(|s| s.parse().ok()).unwrap_or(0))
}

/// Move `amount` from one balance to another; nothing is written when the
/// source lacks the funds. Returns the source's new balance.
fn transfer<'a>(from: &'static str, to: &'static str, amount: u64) -> Programma<'a, Bank, u64> {
    balance(from).and_then(move |available| {
        if available < amount {
            Erratum::<Overdrawn, String>::raise(format!("{from} has {available}, needs {amount}"))
        } else {
            balance(to).and_then(move |target| {
                put(from, (available - amount).to_string())
                    .then(put(to, (target + amount).to_string()))
                    .map(move |()| available - amount)
            })
        }
    })
}

/// Domain errors become values; the store interpreter then supplies the rest.
/// The outer `Result` is the interpreter's own failure (I/O for files).
fn run_with<'a, H>(program: Programma<'a, Bank, u64>, store: H) -> H::Exitus<Result<u64, String>>
where
    H: Tractator<'a, Effectus = Store> + 'a,
{
    Erratum::<Overdrawn, String>::handle(program)
        .handle_with(store)
        .run()
}

/// The test interpreter: a map, every request recorded.
#[derive(Default)]
struct InMemory {
    data: BTreeMap<String, String>,
    trace: Vec<String>,
}

impl<'a> Tractator<'a> for &'a mut InMemory {
    type Effectus = Store;
    type Exitus<A: 'a> = Result<A, String>;
    type Causa = Infallible;

    fn respond<K: 'a>(&mut self, op: StoreOp<'a, K>) -> Progressus<K, Infallible> {
        match op {
            StoreOp::Get(key, k) => {
                self.trace.push(format!("get {key}"));
                Progressus::Perge(k.resume(self.data.get(&key).cloned()))
            }
            StoreOp::Put(key, value, k) => {
                self.trace.push(format!("put {key}={value}"));
                self.data.insert(key, value);
                Progressus::Perge(k.resume(()))
            }
        }
    }

    fn finish<A: 'a>(self, value: A) -> Result<A, String> {
        Ok(value)
    }

    fn abort<A: 'a>(self, reason: Infallible) -> Result<A, String> {
        match reason {}
    }
}

/// The application interpreter: one file per key. I/O errors stop the
/// program (its continuation is dropped, not resumed).
struct Files {
    root: PathBuf,
    trace: Vec<String>,
}

impl<'a> Tractator<'a> for &'a mut Files {
    type Effectus = Store;
    type Exitus<A: 'a> = Result<A, String>;
    type Causa = String;

    fn respond<K: 'a>(&mut self, op: StoreOp<'a, K>) -> Progressus<K, String> {
        match op {
            StoreOp::Get(key, k) => {
                self.trace.push(format!("get {key}"));
                match std::fs::read_to_string(self.root.join(&key)) {
                    Ok(value) => Progressus::Perge(k.resume(Some(value.trim().to_owned()))),
                    Err(e) if e.kind() == ErrorKind::NotFound => Progressus::Perge(k.resume(None)),
                    Err(e) => Progressus::Desine(format!("read {key}: {e}")),
                }
            }
            StoreOp::Put(key, value, k) => {
                self.trace.push(format!("put {key}={value}"));
                match std::fs::write(self.root.join(&key), &value) {
                    Ok(()) => Progressus::Perge(k.resume(())),
                    Err(e) => Progressus::Desine(format!("write {key}: {e}")),
                }
            }
        }
    }

    fn finish<A: 'a>(self, value: A) -> Result<A, String> {
        Ok(value)
    }

    fn abort<A: 'a>(self, reason: String) -> Result<A, String> {
        Err(reason)
    }
}

fn workload<'a>() -> Programma<'a, Bank, u64> {
    transfer("alice", "bob", 30).then(transfer("bob", "carol", 500))
}

fn seeded_files(name: &str) -> std::io::Result<Files> {
    let root = std::env::temp_dir().join(format!("ordofp-nexus-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&root)?;
    std::fs::write(root.join("alice"), "100")?;
    std::fs::write(root.join("bob"), "20")?;
    Ok(Files {
        root,
        trace: Vec::new(),
    })
}

fn seeded_memory() -> InMemory {
    InMemory {
        data: [("alice", "100"), ("bob", "20")]
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .into(),
        trace: Vec::new(),
    }
}

fn main() -> std::io::Result<()> {
    let mut files = seeded_files("demo")?;
    let outcome = run_with(workload(), &mut files);
    println!("outcome: {outcome:?}");
    for line in &files.trace {
        println!("  {line}");
    }
    std::fs::remove_dir_all(&files.root)?;

    let mut memory = seeded_memory();
    let agrees = run_with(workload(), &mut memory) == outcome && memory.trace == files.trace;
    println!("in-memory interpreter agrees: {agrees}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_transfer_writes_nothing_and_keeps_earlier_writes() {
        let mut memory = seeded_memory();
        let outcome = run_with(workload(), &mut memory);
        assert_eq!(outcome, Ok(Err("bob has 50, needs 500".to_owned())));
        assert_eq!(memory.data["alice"], "70");
        assert_eq!(memory.data["bob"], "50");
        assert!(!memory.data.contains_key("carol"));
    }

    #[test]
    fn file_and_memory_interpreters_agree_on_results_traces_and_data() {
        let mut files = seeded_files("agree").unwrap();
        let mut memory = seeded_memory();
        let from_files = run_with(workload(), &mut files);
        let from_memory = run_with(workload(), &mut memory);
        let on_disk: BTreeMap<String, String> = memory
            .data
            .keys()
            .map(|k| {
                let v = std::fs::read_to_string(files.root.join(k)).unwrap();
                (k.clone(), v)
            })
            .collect();
        std::fs::remove_dir_all(&files.root).unwrap();

        assert_eq!(from_files, from_memory);
        assert_eq!(files.trace, memory.trace);
        assert_eq!(on_disk, memory.data);
        assert_eq!(
            memory.trace,
            [
                "get alice",
                "get bob",
                "put alice=70",
                "put bob=50",
                "get bob"
            ]
        );
    }

    #[test]
    fn an_interpreter_failure_stops_the_program() {
        let mut files = Files {
            root: std::env::temp_dir().join("ordofp-nexus-missing-dir/nested"),
            trace: Vec::new(),
        };
        let outcome = run_with(transfer("alice", "bob", 0), &mut files);
        // Reads of missing keys succeed as `None`; the first write fails.
        assert!(matches!(&outcome, Err(e) if e.starts_with("write alice")));
        assert_eq!(files.trace, ["get alice", "get bob", "put alice=0"]);
    }
}
