use soma_render_usd::{Diagnostic, Error, Limits, ReadOptions, ReadOutcome};

fn assert_send_sync<T: Send + Sync + 'static>() {}

#[test]
fn public_types_are_send_and_sync() {
    assert_send_sync::<Diagnostic>();
    assert_send_sync::<Error>();
    assert_send_sync::<Limits>();
    assert_send_sync::<ReadOptions>();
    assert_send_sync::<ReadOutcome>();
}
