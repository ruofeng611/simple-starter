//! 宏误用的编译期诊断（trybuild）。
//!
//! 逐条固定核心宏的错误用法与报错信息，防止诊断退化或误放行。
//! 预期输出存于 `tests/ui/*.stderr`；调整诊断后以 `TRYBUILD=overwrite` 重新生成。

#[test]
fn macro_misuse_reports_diagnostics() {
    let t = trybuild::TestCases::new();
    t.compile_fail("tests/ui/*.rs");
}
