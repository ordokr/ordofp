//! Flagship batch importer workflow combining `OrdoFP`'s core modules:
//!
//! 1. **Accumulating validation** (`Validated` / `NonEmptyErrors`): validates
//!    independent fields and keeps every error for each rejected record.
//! 2. **Checked domain reconstruction** (`TryFrom`): enforces cross-field
//!    invariants (`start <= end`) only after field parsing succeeds.
//! 3. **Composable total lenses** (`TotalLens::then`): updates a nested field
//!    and preserves the original record when validation fails.
//! 4. **Ownership-aware persistent state** (`OrdMap::insert_owned` and
//!    `OrdSet::insert_owned`): keeps an immutable pre-import snapshot while
//!    updating the working state in place when uniquely owned.
//! 5. **Explicit persistence sink**: writes accepted records through a small
//!    trait so the same importer runs against in-memory or real storage.

use ordofp::optics::AspectusTotalis;
use ordofp::pfds::{OrdMap, OrdSet};
use ordofp::vernacular::{Lens, Validated};

#[derive(Clone, Debug, PartialEq, Eq)]
struct RawRecord<'a> {
    id: &'a str,
    start: &'a str,
    end: &'a str,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum ImportError {
    EmptyId,
    InvalidStart,
    InvalidEnd,
    StartAfterEnd { start: u32, end: u32 },
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Window {
    start: u32,
    end: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct WindowDraft {
    window: Window,
}

/// Domain record whose private fields guarantee `window.start <= window.end`.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Record {
    id: String,
    window: Window,
}

impl Record {
    fn id(&self) -> &str {
        &self.id
    }

    const fn start(&self) -> u32 {
        self.window.start
    }

    const fn end(&self) -> u32 {
        self.window.end
    }
}

impl TryFrom<(String, WindowDraft)> for Record {
    type Error = ImportError;

    fn try_from((id, draft): (String, WindowDraft)) -> Result<Self, Self::Error> {
        if draft.window.start > draft.window.end {
            return Err(ImportError::StartAfterEnd {
                start: draft.window.start,
                end: draft.window.end,
            });
        }
        Ok(Self {
            id,
            window: draft.window,
        })
    }
}

fn parse_id(raw: &str) -> Validated<ImportError, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        Validated::invalid(ImportError::EmptyId)
    } else {
        Validated::valid(trimmed.to_owned())
    }
}

fn parse_u32(raw: &str, on_err: ImportError) -> Validated<ImportError, u32> {
    raw.trim()
        .parse::<u32>()
        .map_or_else(|_| Validated::invalid(on_err), Validated::valid)
}

fn validate_record(raw: &RawRecord<'_>) -> Validated<ImportError, Record> {
    let fields = parse_id(raw.id).map3(
        parse_u32(raw.start, ImportError::InvalidStart),
        parse_u32(raw.end, ImportError::InvalidEnd),
        |id, start, end| {
            (
                id,
                WindowDraft {
                    window: Window { start, end },
                },
            )
        },
    );

    match fields {
        Validated::Valid(pair) => {
            Record::try_from(pair).map_or_else(Validated::invalid, Validated::valid)
        }
        Validated::Invalid(errors) => Validated::Invalid(errors),
    }
}

fn window_lens() -> impl AspectusTotalis<WindowDraft, Window> {
    Lens::new(
        |d: &WindowDraft| d.window.clone(),
        |_d, window| WindowDraft { window },
    )
}

fn end_lens() -> impl AspectusTotalis<Window, u32> {
    Lens::new(
        |w: &Window| w.end,
        |w, end| Window {
            start: w.start,
            end,
        },
    )
}

fn adjust_end(record: &Record, new_end: u32) -> Result<Record, ImportError> {
    let draft = WindowDraft {
        window: record.window.clone(),
    };
    let composed = window_lens().then(end_lens());
    let updated = composed
        .modify_result(&draft, |_| Ok::<u32, ImportError>(new_end))
        .expect("infallible replacement");
    Record::try_from((record.id.clone(), updated))
}

#[derive(Clone, Debug, Default)]
struct Catalog {
    records: OrdMap<String, Record>,
    ids: OrdSet<String>,
}

struct ImportReport {
    catalog: Catalog,
    rejected: Vec<(usize, Vec<ImportError>)>,
}

trait Sink {
    fn persist(&mut self, record: &Record);
}

#[derive(Default)]
struct MemorySink {
    written: Vec<Record>,
}

impl Sink for MemorySink {
    fn persist(&mut self, record: &Record) {
        self.written.push(record.clone());
    }
}

fn import_batch(
    initial: Catalog,
    raw_records: &[RawRecord<'_>],
    sink: &mut impl Sink,
) -> ImportReport {
    let mut catalog = initial;
    let mut rejected = Vec::new();

    for (index, raw) in raw_records.iter().enumerate() {
        match validate_record(raw) {
            Validated::Valid(record) => {
                sink.persist(&record);
                let id = record.id().to_owned();
                catalog.ids = catalog.ids.insert_owned(id.clone());
                catalog.records = catalog.records.insert_owned(id, record);
            }
            Validated::Invalid(errors) => {
                rejected.push((index, errors.to_vec()));
            }
        }
    }

    ImportReport { catalog, rejected }
}

fn main() {
    let rows = [
        RawRecord {
            id: "batch-1",
            start: "10",
            end: "20",
        },
        RawRecord {
            id: "  ",
            start: "bad",
            end: "x",
        },
        RawRecord {
            id: "batch-2",
            start: "30",
            end: "15",
        },
    ];

    let before = Catalog::default();
    let mut sink = MemorySink::default();
    let report = import_batch(before.clone(), &rows, &mut sink);

    println!(
        "accepted={} rejected={} snapshot_len={}",
        report.catalog.ids.len(),
        report.rejected.len(),
        before.ids.len()
    );
    if let Some(rec) = report.catalog.records.get("batch-1") {
        let adjusted = adjust_end(rec, 25).expect("valid end extension");
        println!(
            "adjusted {} -> [{}, {}]",
            adjusted.id(),
            adjusted.start(),
            adjusted.end()
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accumulates_field_errors_and_preserves_snapshot() {
        let rows = [
            RawRecord {
                id: "ok-1",
                start: "1",
                end: "5",
            },
            RawRecord {
                id: " ",
                start: "nope",
                end: "bad",
            },
            RawRecord {
                id: "inverted",
                start: "9",
                end: "3",
            },
        ];
        let snapshot = Catalog::default();
        let mut sink = MemorySink::default();
        let report = import_batch(snapshot.clone(), &rows, &mut sink);

        assert_eq!(snapshot.ids.len(), 0);
        assert_eq!(report.catalog.ids.len(), 1);
        assert!(report.catalog.ids.contains("ok-1"));
        assert_eq!(sink.written.len(), 1);
        assert_eq!(report.rejected.len(), 2);
        assert_eq!(
            report.rejected[0],
            (
                1,
                vec![
                    ImportError::EmptyId,
                    ImportError::InvalidStart,
                    ImportError::InvalidEnd,
                ]
            )
        );
        assert_eq!(
            report.rejected[1],
            (2, vec![ImportError::StartAfterEnd { start: 9, end: 3 }])
        );
    }

    #[test]
    fn composed_optic_update_rejects_inverted_window_without_mutating_source() {
        let rec = Record::try_from((
            "ok-1".to_owned(),
            WindowDraft {
                window: Window { start: 10, end: 20 },
            },
        ))
        .unwrap();

        assert_eq!(
            adjust_end(&rec, 5),
            Err(ImportError::StartAfterEnd { start: 10, end: 5 })
        );
        assert_eq!(rec.end(), 20);

        let updated = adjust_end(&rec, 30).unwrap();
        assert_eq!(updated.start(), 10);
        assert_eq!(updated.end(), 30);
        assert_eq!(rec.end(), 20);
    }
}
