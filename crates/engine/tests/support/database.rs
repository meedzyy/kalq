use std::path::Path;

/// Write a self-contained, valid 2-page (1024-byte) SQLite 3 database with:
///   CREATE TABLE items(id INTEGER, name TEXT);
///   INSERT INTO items VALUES (1, 'alpha'), (2, 'beta');
///
/// Built without calling the `sqlite3` CLI or DuckDB's `sqlite` extension so tests remain
/// independent of external tools and of the extension under test.
pub fn write_minimal_sqlite(path: &Path) {
    let mut buf = vec![0u8; 1024];
    let patches: &[(usize, &[u8])] = &[
        (0, b"SQLite format 3\0\x02\x00\x01\x01\x00@  "),
        (27, &[0x02]),
        (31, &[0x02]),
        (43, &[0x01]),
        (47, &[0x04]),
        (59, &[0x01]),
        (95, &[0x02, 0x00, 0x2e, 0x99, 0xb0, 0x0d]),
        (104, &[0x01, 0x01, 0xbf, 0x00, 0x01, 0xbf]),
        (
            447,
            b"?\x01\x06\x17\x17\x17\x01_tableitemsitems\x02CREATE TABLE items(id INTEGER, name TEXT)\x0d",
        ),
        (516, &[0x02, 0x01, 0xec, 0x00, 0x01, 0xf6, 0x01, 0xec]),
        (
            1004,
            b"\x08\x02\x03\x01\x15\x02beta\x08\x01\x03\x09\x17alpha",
        ),
    ];
    for &(offset, bytes) in patches {
        buf[offset..offset + bytes.len()].copy_from_slice(bytes);
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(path, &buf).unwrap();
}
