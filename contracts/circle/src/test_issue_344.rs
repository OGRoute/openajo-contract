#![cfg(test)]
//! #344: failures are structured errors that say where and for whom, and the
//! production code has no raw panics.

use crate::errors::Error;
use crate::test_utils::{create_full_circle, setup, CONTRIB, DEPOSIT, PERIOD};
use soroban_sdk::testutils::Logs;

/// The contract error a `try_*` call failed with, decoded back into our enum.
fn failed_with<T, C, I>(
    result: Result<Result<T, C>, Result<soroban_sdk::Error, I>>,
) -> Option<Error> {
    match result {
        Err(Ok(e)) => Error::try_from(e).ok(),
        _ => None,
    }
}

/// Every diagnostic log line of the environment, as one string.
fn logs(f: &crate::test_utils::Fixture) -> std::string::String {
    f.env.logs().all().join("\n")
}

#[test]
fn a_rejected_contribution_logs_the_function_the_circle_and_the_member() {
    let f = setup();
    let id = create_full_circle(&f);
    let a = &f.members[0];
    f.client.contribute(&id, a);

    let result = f.client.try_contribute(&id, a);
    assert_eq!(failed_with(result), Some(Error::AlreadyPaid));

    let log = logs(&f);
    assert!(log.contains("contract error"), "{log}");
    assert!(
        log.contains("the member has already paid this cycle"),
        "{log}"
    );
    assert!(log.contains("validate_not_paid"), "the function: {log}");
    assert!(log.contains(&std::format!("{id}")), "the circle id: {log}");
    // The member is logged by address.
    let mut buf = [0u8; 56];
    a.to_string().copy_into_slice(&mut buf);
    let strkey = core::str::from_utf8(&buf).unwrap();
    assert!(log.contains(strkey), "the member's address: {log}");
}

#[test]
fn an_unknown_circle_logs_its_id() {
    let f = setup();
    let result = f.client.try_get_circle(&4242);
    assert_eq!(failed_with(result), Some(Error::NotFound));
    let log = logs(&f);
    assert!(log.contains("read_circle"), "{log}");
    assert!(log.contains("4242"), "{log}");
    assert!(log.contains("no circle with this id"), "{log}");
}

#[test]
fn a_non_member_is_named_in_the_log() {
    let f = setup();
    let id = create_full_circle(&f);
    let stranger = crate::test_utils::funded_member(&f);

    let result = f.client.try_contribute(&id, &stranger);
    assert_eq!(failed_with(result), Some(Error::NotMember));
    let log = logs(&f);
    assert!(log.contains("read_member"), "{log}");
    assert!(
        log.contains("the address is not a member of this circle"),
        "{log}"
    );
}

#[test]
fn an_overflowing_contribution_is_refused_at_creation() {
    let f = setup();
    let a = &f.members[0];
    // #29: a contribution whose settlement pot (`contribution * size`) would
    // overflow i128 is refused at creation, so no circle can be built that
    // would later trap forever in `settle_cycle`. This guard also bounds
    // prepayment (cycles <= size), so the overflow is reported here with a
    // structured error rather than ever reaching a raw panic downstream.
    let result = f.client.try_create_circle(
        a,
        &f.token.address,
        &(i128::MAX / 2),
        &DEPOSIT,
        &3,
        &PERIOD,
        &None,
        &0,
        &false,
        &false,
        &0u32,
    );
    assert_eq!(failed_with(result), Some(Error::BadParams));
    let log = logs(&f);
    assert!(log.contains("validate_create_params"), "{log}");
    assert!(log.contains("a parameter is invalid"), "{log}");
}

#[test]
fn a_period_that_overflows_the_schedule_is_refused_at_creation() {
    let f = setup();
    let a = &f.members[0];
    let result = f.client.try_create_circle(
        a,
        &f.token.address,
        &CONTRIB,
        &DEPOSIT,
        &3,
        &u64::MAX,
        &None,
        &0,
        &false,
        &false,
        &0u32,
    );
    // #21: `period_secs` is now capped at `MAX_PERIOD_SECS`, so an absurd period
    // is refused by `validate_create_params` before the schedule arithmetic can
    // overflow — the cap makes the overflow unreachable from creation.
    assert_eq!(failed_with(result), Some(Error::BadParams));
    assert!(logs(&f).contains("validate_create_params"));
}

#[test]
fn the_overflow_error_has_the_next_free_code() {
    assert_eq!(Error::Overflow.code(), 28);
    assert_eq!(Error::from_code(28), Some(Error::Overflow));
}

/// The production sources contain no `unwrap()`, `expect(`, `panic!` or bare
/// `panic_with_error!`: every failure goes through `errors::fail`, which names
/// the error code. Tests live in their own files and are not scanned.
#[test]
fn production_code_has_no_raw_panics() {
    let sources: [(&str, &str); 12] = [
        ("circle/lib.rs", include_str!("lib.rs")),
        ("circle/settlement.rs", include_str!("settlement.rs")),
        ("circle/storage.rs", include_str!("storage.rs")),
        ("circle/validation.rs", include_str!("validation.rs")),
        ("circle/events.rs", include_str!("events.rs")),
        ("circle/types.rs", include_str!("types.rs")),
        ("circle/errors.rs", include_str!("errors.rs")),
        (
            "reputation/lib.rs",
            include_str!("../../reputation/src/lib.rs"),
        ),
        (
            "reputation/events.rs",
            include_str!("../../reputation/src/events.rs"),
        ),
        (
            "reputation/types.rs",
            include_str!("../../reputation/src/types.rs"),
        ),
        (
            "reputation/errors.rs",
            include_str!("../../reputation/src/errors.rs"),
        ),
        (
            "ttl-helpers/lib.rs",
            include_str!("../../ttl-helpers/src/lib.rs"),
        ),
    ];
    let forbidden = [
        ".unwrap()",
        ".expect(",
        "panic!(",
        "unreachable!(",
        "todo!(",
        "unimplemented!(",
    ];
    let mut offences = std::vec::Vec::new();
    for (name, text) in sources {
        // Only the part before any inline test module is production code.
        let production = text.split("#[cfg(test)]").next().unwrap_or(text);
        for (n, line) in production.lines().enumerate() {
            let code = line.split("//").next().unwrap_or("");
            if forbidden.iter().any(|f| code.contains(f)) {
                offences.push(std::format!("{name}:{}: {}", n + 1, line.trim()));
            }
            // `panic_with_error!` is only allowed inside `fail` itself.
            if code.contains("panic_with_error!(") && !name.ends_with("errors.rs") {
                offences.push(std::format!("{name}:{}: {}", n + 1, line.trim()));
            }
        }
    }
    assert!(
        offences.is_empty(),
        "raw panics in production code:\n{}",
        offences.join("\n")
    );
}
