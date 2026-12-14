use super::*;
#[test]
fn reads_multi_byte_frames_and_rejects_truncation() {
    assert_eq!(stack_sizes(&[5, 0, 0, 0, 0xb0, 1]).unwrap()[&4], 176);
    for bad in [
        &[][..],
        &[0, 0, 0],
        &[0, 0, 0, 0, 0x80],
        &[0, 0, 0, 0, 4, 0, 0, 0, 0, 8],
    ] {
        assert!(stack_sizes(bad).is_err());
    }
}
