//! Fresh-consumer canary: use the public API as a new dependant would.

use gallus::contract::compile_width_predicate;

fn main() {
    let compiled = compile_width_predicate("width 240 to 720 px");
    assert!(compiled.is_ok(), "expected a width range, got {compiled:?}");
}
