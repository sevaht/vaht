//! What many of the end-to-end tests do the same way.

use std::process::Output;

use vaht_test_support::HeadlessVaht;

/// The executable cargo built for these tests.
pub(crate) const EXECUTABLE: &str = env!("CARGO_BIN_EXE_vaht");

/// Runs `vaht <arguments>` against `vaht`.
pub(crate) fn message(vaht: &HeadlessVaht, arguments: &[&str]) -> Output {
    std::process::Command::new(EXECUTABLE)
        .args(arguments)
        .env(vaht_ipc::SOCKET_VARIABLE, vaht.ipc_socket())
        .output()
        .expect("vaht runs")
}

/// Runs `vaht config <arguments>`, which must succeed, and returns what it
/// printed.
pub(crate) fn config(vaht: &HeadlessVaht, arguments: &[&str]) -> String {
    let output = message(vaht, &[&["config"], arguments].concat());
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).expect("a command's output is UTF-8")
}

/// Runs the command `command` in `vaht`, as `vaht run` does, and waits
/// until it is carried out.
pub(crate) fn run(vaht: &HeadlessVaht, command: &[&str]) {
    let output = message(vaht, &[&["run"], command].concat());
    assert!(output.status.success(), "{command:?}: {output:?}");
}
