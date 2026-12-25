use crate::common::{soma, transcript};

#[test]
fn soma_without_a_command_prints_the_help() {
    insta::assert_snapshot!(transcript(&soma(&[]).output().unwrap()));
}

#[test]
fn soma_help_goes_to_standard_output() {
    insta::assert_snapshot!(transcript(&soma(&["--help"]).output().unwrap()));
}

#[test]
fn soma_rejects_an_unknown_command() {
    insta::assert_snapshot!(transcript(&soma(&["gpus"]).output().unwrap()));
}

#[test]
fn devices_rejects_an_argument() {
    insta::assert_snapshot!(transcript(&soma(&["devices", "all"]).output().unwrap()));
}

#[cfg(target_os = "linux")]
#[test]
fn soma_help_reports_that_standard_output_is_full() {
    let output = soma(&["--help"]).stdout(full_device()).output().unwrap();
    insta::assert_snapshot!(transcript(&output));
}

#[cfg(target_os = "linux")]
#[test]
fn soma_with_a_usage_error_exits_with_2_when_standard_error_is_full() {
    let output = soma(&["gpus"]).stderr(full_device()).output().unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(output.stdout, b"");
}

#[cfg(target_os = "linux")]
fn full_device() -> std::fs::File {
    std::fs::File::options()
        .write(true)
        .open("/dev/full")
        .unwrap()
}
