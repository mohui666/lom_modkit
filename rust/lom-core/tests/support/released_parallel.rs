/// The 1.5.14 Windows fixture embeds the complete helper with CRLF.
/// Only that template follows the checkout. Compare every other byte,
/// including all generated line endings outside the helper, verbatim.
pub fn assert_reexport(actual: &[u8], released: &[u8]) {
    let local = include_str!("../../data/parallel.lua");
    let windows = local.replace("\r\n", "\n").replace('\n', "\r\n");
    let expected = std::str::from_utf8(released)
        .unwrap()
        .replacen(&windows, local, 1);
    assert_eq!(std::str::from_utf8(actual).unwrap(), expected);
}
