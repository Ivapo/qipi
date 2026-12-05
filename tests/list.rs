//! `qipi` with no terminal: it refuses instead of drawing (qp-001 gate A3).

mod common;

use common::World;

#[test]
fn a3_list_with_its_output_piped_exits_1_without_drawing() {
    let world = World::new("a3-list");
    let output = world.qipi().output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(
        output.stdout.is_empty(),
        "nothing drawn: {:?}",
        output.stdout
    );
    let message = String::from_utf8_lossy(&output.stderr);
    assert!(message.contains("needs a terminal"), "{message}");
    assert!(!message.contains('\u{1b}'), "{message}");
}
