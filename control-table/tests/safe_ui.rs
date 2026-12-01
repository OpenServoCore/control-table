//! One compile-fail case per hole the shared-access API closes. Each case
//! names, in its first comment, the hole and the error that must refuse it.

#[test]
fn safe_api_compile_fail() {
    let t = trybuild::TestCases::new();
    t.compile_fail("tests/ui_safe/*.rs");
}
