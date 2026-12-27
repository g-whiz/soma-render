#[cfg(unix)]
use std::process::Child;
use std::process::{Command, Output};

#[cfg(unix)]
pub(crate) struct Running(pub(crate) Child);

#[cfg(unix)]
impl Drop for Running {
    fn drop(&mut self) {
        for error in [self.0.kill().err(), self.0.wait().err()]
            .into_iter()
            .flatten()
        {
            eprintln!("the program cannot be stopped: {error}");
        }
    }
}

pub(crate) fn soma(arguments: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_soma"));
    command.args(arguments);
    command
}

pub(crate) fn transcript(output: &Output) -> String {
    format!(
        "status: {}\n--- stdout\n{}--- stderr\n{}--- end\n",
        output.status.code().unwrap(),
        String::from_utf8(output.stdout.clone()).unwrap(),
        String::from_utf8(output.stderr.clone()).unwrap(),
    )
}

#[cfg(target_os = "linux")]
pub(crate) fn full_device() -> std::fs::File {
    std::fs::File::options()
        .write(true)
        .open("/dev/full")
        .unwrap()
}

#[cfg(unix)]
pub(crate) fn interrupt(process: &Child, signal: &str) {
    let mut kill = Command::new("kill");
    let sent = kill
        .args(["-s", signal, &process.id().to_string()])
        .status();
    assert!(sent.unwrap().success());
}
