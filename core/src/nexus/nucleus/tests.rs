//! Tests for the one-shot kernel: requirement removal, ordering, resource
//! identity, borrowing, stack use, dropped continuations, and agreement with
//! a direct reference model.

use super::*;
use alloc::format;
use alloc::rc::Rc;
use alloc::string::{String, ToString};
use alloc::vec;
use core::cell::Cell;

struct Count;
struct Log;
struct Fail;
struct Env;
struct Left;
struct Right;

type Full = HList![Status<Count, i32>, Scriptor<Log, String>, Erratum<Fail, String>];
type StateFail = HList![Status<Count, i32>, Erratum<Fail, String>];
type OnlyFail = HList![Erratum<Fail, String>];
type Logged = (i32, Vec<String>);
type Countdown = HList![Scriptor<Log, u32>, Status<Count, u64>];
type FailFirst = HList![Erratum<Fail, &'static str>, Status<Count, i32>];

/// Increment the counter and fail once it would exceed `limit`.
fn bump<'a>(limit: i32) -> Programma<'a, Full, i32> {
    Status::<Count, i32>::get().and_then(move |n| {
        if n >= limit {
            Erratum::<Fail, String>::raise(format!("limit {limit}"))
        } else {
            Status::<Count, i32>::put(n + 1)
                .then(Scriptor::<Log, String>::tell(format!("bump {n}")))
                .map(move |()| n + 1)
        }
    })
}

#[test]
fn handling_removes_one_requirement_per_handler_in_any_order() {
    // Each annotation is the row that remains; `run` type-checks only at the end.
    let p: Programma<'_, Full, i32> = bump(9);
    let p: Programma<'_, StateFail, Logged> = Scriptor::<Log, String>::handle(p);
    let p: Programma<'_, OnlyFail, (Logged, i32)> = Status::<Count, i32>::handle(p, 4);
    let p: Programma<'_, HList![], Result<(Logged, i32), String>> =
        Erratum::<Fail, String>::handle(p);
    assert_eq!(p.run(), Ok(((5, vec!["bump 4".to_string()]), 5)));
}

#[test]
fn error_handled_inside_state_keeps_the_state_reached_before_failing() {
    let program = bump(2).then(bump(2)).then(bump(2));
    let ((outcome, log), count) = Status::<Count, i32>::handle(
        Scriptor::<Log, String>::handle(Erratum::<Fail, String>::handle(program)),
        0,
    )
    .run();
    assert_eq!(outcome, Err("limit 2".to_string()));
    assert_eq!(log, ["bump 0", "bump 1"]);
    assert_eq!(count, 2, "state survives the error");
}

#[test]
fn state_handled_inside_error_discards_the_state_on_failure() {
    let program = bump(2).then(bump(2)).then(bump(2));
    let outcome =
        Erratum::<Fail, String>::handle(Scriptor::<Log, String>::handle(
            Status::<Count, i32>::handle(program, 0),
        ))
        .run();
    assert_eq!(outcome, Err("limit 2".to_string()), "no state, no log");

    let finished =
        Erratum::<Fail, String>::handle(Scriptor::<Log, String>::handle(
            Status::<Count, i32>::handle(bump(2), 0),
        ))
        .run();
    assert_eq!(finished, Ok(((1, 1), vec!["bump 0".to_string()])));
}

#[test]
fn two_resources_of_the_same_rust_type_stay_distinct() {
    type Two = HList![Status<Left, i32>, Status<Right, i32>];
    let program: Programma<'_, Two, (i32, i32)> = Status::<Left, i32>::modify(|n| n + 1)
        .then(Status::<Right, i32>::modify(|n| n * 10))
        .then(Status::<Left, i32>::get())
        .and_then(|l| Status::<Right, i32>::get().map(move |r| (l, r)));
    // Handled in the opposite order to declaration: the tag picks the state.
    let ((seen, right), left) =
        Status::<Left, i32>::handle(Status::<Right, i32>::handle(program, 7), 1).run();
    assert_eq!(seen, (2, 70));
    assert_eq!((left, right), (2, 70));
}

#[test]
fn borrowed_captures_and_non_clone_values_are_supported() {
    struct Config {
        names: Vec<String>,
    }
    struct Token(u32); // neither Clone nor Copy
    type Row = HList![Lector<Env, Config>, Status<Count, Token>];

    let local = String::from("local-");
    let borrowed: &str = &local;
    let program: Programma<'_, Row, String> =
        Lector::<Env, Config>::asks(move |c: &Config| format!("{borrowed}{}", c.names.join(",")))
            .and_then(|s| {
                Status::<Count, Token>::modify(|Token(n)| Token(n + 1))
                    .then(Status::<Count, Token>::gets(|t: &Token| t.0))
                    .map(move |n| format!("{s}#{n}"))
            });
    let config = Config {
        names: vec!["a".into(), "b".into()],
    };
    let (text, Token(n)) =
        Status::<Count, Token>::handle(Lector::<Env, Config>::handle(program, config), Token(41))
            .run();
    assert_eq!(text, "local-a,b#42");
    assert_eq!(n, 42);
}

/// Each step is built inside the previous continuation (right-nested), and a
/// forwarding handler sits between the program and the state handler.
fn countdown<'a>(n: u32) -> Programma<'a, Countdown, u32> {
    if n == 0 {
        return Programma::pure(0);
    }
    Status::<Count, u64>::modify(move |s| s + u64::from(n))
        .then(if n.is_multiple_of(50_000) {
            Scriptor::<Log, u32>::tell(n)
        } else {
            Programma::pure(())
        })
        .and_then(move |()| countdown(n - 1))
}

#[test]
fn right_nested_loops_run_in_constant_stack() {
    const N: u32 = 200_000;
    let run = || Status::<Count, u64>::handle(Scriptor::<Log, u32>::handle(countdown(N)), 0).run();
    // A 256 KiB stack is far too small for 200k nested frames.
    let ((value, log), total) = std::thread::Builder::new()
        .stack_size(256 * 1024)
        .spawn(run)
        .expect("spawn")
        .join()
        .expect("no stack overflow");
    assert_eq!(value, 0);
    assert_eq!(log, [200_000, 150_000, 100_000, 50_000]);
    assert_eq!(total, u64::from(N) * u64::from(N + 1) / 2);
}

#[test]
fn an_error_drops_the_rest_of_the_program_once_and_never_runs_it() {
    let ran = Rc::new(Cell::new(false));
    let guard = Rc::new(());
    let (ran2, guard2) = (Rc::clone(&ran), Rc::clone(&guard));
    let program: Programma<'_, FailFirst, ()> =
        Erratum::<Fail, &str>::raise("stop").and_then(move |()| {
            ran2.set(Rc::strong_count(&guard2) > 0);
            Status::<Count, i32>::put(1)
        });
    let (outcome, state) =
        Status::<Count, i32>::handle(Erratum::<Fail, &str>::handle(program), 0).run();
    assert_eq!(outcome, Err("stop"));
    assert_eq!(state, 0);
    assert!(!ran.get(), "continuation after raise never runs");
    assert_eq!(
        Rc::strong_count(&guard),
        1,
        "dropped continuation released its captures"
    );
}

/// Reference model: commands interpreted directly over (state, log).
#[derive(Clone, Copy, Debug)]
enum Cmd {
    Add(i8),
    Set(i8),
    Show,
    FailIfNegative,
}

impl Cmd {
    const fn decode((tag, v): (u8, i8)) -> Self {
        match tag % 4 {
            0 => Self::Add(v),
            1 => Self::Set(v),
            2 => Self::Show,
            _ => Self::FailIfNegative,
        }
    }

    fn program<'a>(self, index: usize) -> Programma<'a, Full, ()> {
        match self {
            Self::Add(v) => Status::<Count, i32>::modify(move |s| s + i32::from(v)),
            Self::Set(v) => Status::<Count, i32>::put(i32::from(v)),
            Self::Show => Status::<Count, i32>::gets(|s: &i32| format!("{s}"))
                .and_then(Scriptor::<Log, String>::tell),
            Self::FailIfNegative => Status::<Count, i32>::get().and_then(move |s| {
                if s < 0 {
                    Erratum::<Fail, String>::raise(format!("negative at {index}"))
                } else {
                    Programma::pure(())
                }
            }),
        }
    }
}

/// Direct semantics: (outcome, log so far, state so far).
fn model(cmds: &[Cmd]) -> (Result<i32, String>, Vec<String>, i32) {
    let (mut state, mut log) = (0_i32, Vec::new());
    for (index, cmd) in cmds.iter().enumerate() {
        match *cmd {
            Cmd::Add(v) => state += i32::from(v),
            Cmd::Set(v) => state = i32::from(v),
            Cmd::Show => log.push(format!("{state}")),
            Cmd::FailIfNegative if state < 0 => {
                return (Err(format!("negative at {index}")), log, state);
            }
            Cmd::FailIfNegative => {}
        }
    }
    (Ok(state), log, state)
}

fn build<'a>(cmds: &[Cmd]) -> Programma<'a, Full, i32> {
    cmds.iter()
        .enumerate()
        .rev()
        .fold(Status::<Count, i32>::get(), |rest, (i, cmd)| {
            cmd.program(i).then(rest)
        })
}

#[test]
fn both_handler_orders_agree_with_the_reference_model() {
    fn prop(raw: Vec<(u8, i8)>) -> bool {
        let cmds: Vec<Cmd> = raw.into_iter().map(Cmd::decode).collect();
        let (expected, log, state) = model(&cmds);

        // Error inside state and log: both survive the failure.
        let ((inner, inner_log), inner_state) = Status::<Count, i32>::handle(
            Scriptor::<Log, String>::handle(Erratum::<Fail, String>::handle(build(&cmds))),
            0,
        )
        .run();
        let error_inside = inner == expected && inner_log == log && inner_state == state;

        // Error outside: a failure discards state and log.
        let outer =
            Erratum::<Fail, String>::handle(Scriptor::<Log, String>::handle(
                Status::<Count, i32>::handle(build(&cmds), 0),
            ))
            .run();
        let error_outside = match (&expected, outer) {
            (Ok(v), Ok(((value, s), l))) => value == *v && s == state && l == log,
            (Err(e), Err(got)) => got == *e,
            _ => false,
        };
        error_inside && error_outside
    }
    quickcheck::quickcheck(prop as fn(Vec<(u8, i8)>) -> bool);
}
