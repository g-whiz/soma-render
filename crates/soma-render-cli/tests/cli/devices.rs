#[cfg(target_os = "linux")]
#[test]
fn devices_without_a_driver_reports_that_no_gpu_was_found() {
    let output = crate::common::soma(&["devices"])
        .env("VK_DRIVER_FILES", "/tmp/no-such-driver.json")
        .env_remove("VK_ADD_DRIVER_FILES")
        .output()
        .unwrap();
    let errors = String::from_utf8(output.stderr).unwrap();

    assert_eq!(output.status.code(), Some(3), "{errors}");
    assert_eq!(output.stdout, b"");
    assert_eq!(
        errors.lines().next(),
        Some(
            "error: cannot list the GPUs: no GPU was found, or the driver of the GPU does not load"
        )
    );
}

mod gpu {
    use soma_render::gpu::{AdapterKind, adapters};

    use crate::common::soma;

    #[test]
    fn gpu_devices_prints_one_name_on_each_line_and_marks_software() {
        let output = soma(&["devices"]).output().unwrap();
        let names = String::from_utf8(output.stdout).unwrap();

        assert_eq!(output.status.code(), Some(0));
        let adapters = adapters().unwrap();
        assert_eq!(names.lines().count(), adapters.len());
        for (line, adapter) in names.lines().zip(adapters) {
            assert!(!adapter.name.trim().is_empty(), "{names}");
            let label = match adapter.kind {
                AdapterKind::Hardware => "",
                AdapterKind::Software => " (software renderer)",
            };
            assert_eq!(line, format!("{}{label}", adapter.name));
        }
        assert!(names.ends_with('\n'), "{names}");
        assert_eq!(output.stderr, b"");
    }
}
