//! Conditional account validation as an inspectable `Consilium` (Plan).
//!
//! Business accounts must have a registration on file; personal accounts must
//! not trigger that lookup at all. One plan is analysed (no handler, nothing
//! performed), then run under two interpreters: a file-backed registry for
//! the application and an in-memory one for tests.
//!
//! Run with `cargo run --example plan_account --features plan`.

use std::collections::BTreeMap;
use std::path::PathBuf;

use ordofp::plan::{Consilium, Necessitas, Petitio, Responsor};

/// Look up an account's kind.
struct AccountKind(&'static str);
/// Look up a business registration number.
struct Registration(&'static str);
/// Record an audit line.
struct Audit(&'static str);

impl Petitio for AccountKind {
    type Responsum = String;
    fn genus(&self) -> &'static str {
        "account.kind"
    }
    fn descriptio(&self) -> String {
        self.0.into()
    }
}
impl Petitio for Registration {
    type Responsum = Option<String>;
    fn genus(&self) -> &'static str {
        "registry.lookup"
    }
    fn descriptio(&self) -> String {
        self.0.into()
    }
}
impl Petitio for Audit {
    type Responsum = ();
    fn genus(&self) -> &'static str {
        "audit.write"
    }
    fn descriptio(&self) -> String {
        self.0.into()
    }
}

/// Validate `id`: business accounts need a registration, personal ones not.
fn validate<'a, H>(id: &'static str) -> Consilium<'a, H, Result<(), String>>
where
    H: Responsor<AccountKind> + Responsor<Registration> + Responsor<Audit> + 'a,
{
    let is_business = Consilium::perform(AccountKind(id)).map(|kind| kind == "business");
    let business_check = Consilium::perform(Registration(id)).map(move |reg| {
        reg.filter(|r| !r.is_empty())
            .map(|_| ())
            .ok_or_else(|| format!("{id}: business account without a registration"))
    });
    is_business
        .if_then_else(business_check, Consilium::pure(Ok(())))
        .zip(Consilium::perform(Audit(id)))
        .map(|(verdict, ())| verdict)
}

/// The test interpreter: everything in memory, every request recorded.
#[derive(Default)]
struct InMemory {
    kinds: BTreeMap<&'static str, &'static str>,
    registry: BTreeMap<&'static str, &'static str>,
    log: Vec<String>,
}
impl Responsor<AccountKind> for InMemory {
    fn respond(&mut self, r: AccountKind) -> String {
        self.log.push(format!("kind {}", r.0));
        self.kinds.get(r.0).copied().unwrap_or("personal").into()
    }
}
impl Responsor<Registration> for InMemory {
    fn respond(&mut self, r: Registration) -> Option<String> {
        self.log.push(format!("lookup {}", r.0));
        self.registry.get(r.0).map(|s| (*s).into())
    }
}
impl Responsor<Audit> for InMemory {
    fn respond(&mut self, r: Audit) {
        self.log.push(format!("audit {}", r.0));
    }
}

/// The application interpreter: kinds and registrations are files.
struct FileRegistry {
    root: PathBuf,
    audit: Vec<String>,
}
impl FileRegistry {
    fn read(&self, dir: &str, id: &str) -> Option<String> {
        std::fs::read_to_string(self.root.join(dir).join(id))
            .ok()
            .map(|s| s.trim().to_owned())
    }
}
impl Responsor<AccountKind> for FileRegistry {
    fn respond(&mut self, r: AccountKind) -> String {
        self.read("kinds", r.0).unwrap_or_else(|| "personal".into())
    }
}
impl Responsor<Registration> for FileRegistry {
    fn respond(&mut self, r: Registration) -> Option<String> {
        self.read("registry", r.0)
    }
}
impl Responsor<Audit> for FileRegistry {
    fn respond(&mut self, r: Audit) {
        self.audit.push(r.0.into());
    }
}

fn main() -> std::io::Result<()> {
    // 1. Analysis: no handler exists yet, so nothing can be performed.
    let analysis = validate::<InMemory>("acme").analyze();
    println!("possible operations for one account:");
    for (i, o) in analysis.occurrences.iter().enumerate() {
        let when = match o.necessity {
            Necessitas::Certa => "always".to_owned(),
            Necessitas::Contingens => format!("if #{:?} decides so", o.depends_on),
        };
        println!(
            "  #{i} {} {:>8}  ({when})",
            o.operation.genus, o.operation.descriptio
        );
    }

    // 2. The application interpreter, backed by files.
    let root = std::env::temp_dir().join(format!("ordofp-plan-{}", std::process::id()));
    std::fs::create_dir_all(root.join("kinds"))?;
    std::fs::create_dir_all(root.join("registry"))?;
    std::fs::write(root.join("kinds").join("acme"), "business")?;
    std::fs::write(root.join("kinds").join("shell"), "business")?;
    std::fs::write(root.join("registry").join("acme"), "HRB 1234")?;

    let mut files = FileRegistry {
        root: root.clone(),
        audit: Vec::new(),
    };
    let batch = Consilium::all(["acme", "shell", "alice"].map(validate));
    let (verdicts, trace) = batch.run_traced(&mut files);
    for verdict in &verdicts {
        println!("{verdict:?}");
    }
    println!(
        "{} operations performed, {} audited",
        trace.len(),
        files.audit.len()
    );
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn memory() -> InMemory {
        InMemory {
            kinds: [("acme", "business"), ("shell", "business")].into(),
            registry: [("acme", "HRB 1234")].into(),
            log: Vec::new(),
        }
    }

    #[test]
    fn personal_accounts_never_reach_the_registry() {
        let mut m = memory();
        assert_eq!(validate("alice").run(&mut m), Ok(()));
        assert_eq!(m.log, ["kind alice", "audit alice"]);
    }

    #[test]
    fn business_accounts_are_checked() {
        let mut m = memory();
        assert_eq!(validate("acme").run(&mut m), Ok(()));
        assert!(validate("shell").run(&mut m).is_err());
        assert_eq!(
            m.log,
            [
                "kind acme",
                "lookup acme",
                "audit acme",
                "kind shell",
                "lookup shell",
                "audit shell"
            ]
        );
    }

    #[test]
    fn analysis_marks_the_lookup_conditional_on_the_kind() {
        let analysis = validate::<InMemory>("x").analyze();
        let kinds: Vec<_> = analysis
            .occurrences
            .iter()
            .map(|o| (o.operation.genus, o.necessity))
            .collect();
        assert_eq!(
            kinds,
            [
                ("account.kind", Necessitas::Certa),
                ("registry.lookup", Necessitas::Contingens),
                ("audit.write", Necessitas::Certa),
            ]
        );
    }

    #[test]
    fn both_interpreters_agree() {
        let root = std::env::temp_dir().join(format!("ordofp-plan-test-{}", std::process::id()));
        std::fs::create_dir_all(root.join("kinds")).unwrap();
        std::fs::create_dir_all(root.join("registry")).unwrap();
        std::fs::write(root.join("kinds").join("acme"), "business").unwrap();
        std::fs::write(root.join("kinds").join("shell"), "business").unwrap();
        std::fs::write(root.join("registry").join("acme"), "HRB 1234").unwrap();
        let mut files = FileRegistry {
            root: root.clone(),
            audit: Vec::new(),
        };
        let ids = ["acme", "shell", "alice"];
        let (from_files, files_trace) = Consilium::all(ids.map(validate)).run_traced(&mut files);
        let (from_memory, memory_trace) =
            Consilium::all(ids.map(validate)).run_traced(&mut memory());
        std::fs::remove_dir_all(root).unwrap();
        assert_eq!(from_files, from_memory);
        assert_eq!(files_trace, memory_trace);
    }
}
