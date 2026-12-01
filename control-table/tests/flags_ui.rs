//! Compile-fail cases for flags and `as` fields. Each case names, in its
//! first comment, what it refuses and the error that must refuse it.

#[test]
fn flags_compile_fail() {
    let t = trybuild::TestCases::new();
    t.compile_fail("tests/ui_flags/*.rs");
}
