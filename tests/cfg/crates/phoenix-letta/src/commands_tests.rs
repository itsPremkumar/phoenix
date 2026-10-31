// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-letta\src\commands.rs
// original inline module name: tests

    use super::*;

    struct EchoShell;

    impl ShellRunner for EchoShell {
        fn run(&self, command: &str) -> LettaResult<String> {
            Ok(format!("<{command}>"))
        }
