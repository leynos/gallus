//! Lease exclusivity and rollback tests.

use std::sync::atomic::Ordering;

use cap_std::{ambient_authority, fs::Dir};

use super::*;

#[test]
fn an_existing_socket_directory_rolls_back_the_case_directory() {
    let root = TempDir::new().expect("the scratch root should exist");
    let runner = FakeRunner::new(Mode::WellFormed(well_formed()));
    let adapter = adapter(runner, &root);
    let generation = 1;
    let serial = adapter.serial.load(Ordering::Relaxed);
    let unique = format!(
        "{}-{}-{generation}-{serial}",
        std::process::id(),
        adapter.id
    );
    let case_name = format!("case-{unique}");
    let runtime_name = format!("gallus-{unique}");
    let temp = Dir::open_ambient_dir(std::env::temp_dir(), ambient_authority())
        .expect("the temporary directory should open");
    if temp.exists(&runtime_name) {
        temp.remove_dir_all(&runtime_name)
            .expect("a stale test socket directory should be removable");
    }
    temp.create_dir(&runtime_name)
        .expect("the test should create the colliding socket directory");
    let failure = adapter
        .lease(generation)
        .expect_err("an existing socket directory must reject the lease");
    assert!(
        matches!(
            failure,
            MeasurementFailure::Unavailable(ref detail)
                if detail.contains("exclusive socket directory")
        ),
        "the collision must be an unavailable runtime: {failure:?}"
    );
    assert!(
        !root.path().join(&case_name).exists(),
        "the case directory must be removed when the socket directory is unavailable"
    );
    temp.remove_dir_all(&runtime_name)
        .expect("the test socket directory should be removable");
}

#[test]
fn a_case_directory_is_created_exclusively() {
    let root = TempDir::new().expect("the scratch root should exist");
    let runner = FakeRunner::new(Mode::WellFormed(well_formed()));
    let adapter = adapter(runner, &root);
    let generation = 1;
    let serial = adapter.serial.load(Ordering::Relaxed);
    let unique = format!(
        "{}-{}-{generation}-{serial}",
        std::process::id(),
        adapter.id
    );
    let case_name = format!("case-{unique}");
    let scratch = Dir::open_ambient_dir(root.path(), ambient_authority())
        .expect("the scratch root should open");
    scratch
        .create_dir(&case_name)
        .expect("the test should create the colliding case directory");
    let failure = adapter
        .lease(generation)
        .expect_err("an existing case directory must reject the lease");
    assert!(
        matches!(
            failure,
            MeasurementFailure::Unavailable(ref detail)
                if detail.contains("exclusive case directory")
        ),
        "the collision must be an unavailable runtime: {failure:?}"
    );
}
