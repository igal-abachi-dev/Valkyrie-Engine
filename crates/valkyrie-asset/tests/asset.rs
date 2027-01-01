//! The `.vasset` head and asset names.

use valkyrie_asset::{ALIGN, AssetId, AssetRef, Header, Kind, PartData, PartKind, write};

fn id(n: u64) -> AssetId {
    AssetId::new(n).unwrap()
}

fn mesh() -> Vec<u8> {
    let fine = vec![1_u8; 10_000];
    let coarse = vec![2_u8; 100];
    let parts = [
        PartData { kind: PartKind::Vertices, level: 1, bytes: &fine },
        PartData { kind: PartKind::Indices, level: 0, bytes: &coarse },
        PartData { kind: PartKind::Vertices, level: 0, bytes: &coarse },
    ];
    let bounds = [-1.0, 0.0, -2.0, 1.0, 1.5, 2.0];
    write(Kind::Mesh, id(10), [3; 32], bounds, &[id(30), id(20), id(30)], &parts).unwrap()
}

#[test]
fn a_file_reads_back_as_written_with_the_coarsest_first_and_every_part_aligned() {
    let file = mesh();
    let head = Header::read(&file, file.len() as u64).unwrap();
    assert_eq!((head.kind, head.id, head.key, head.bounds[4]), (Kind::Mesh, id(10), [3; 32], 1.5));
    assert_eq!(head.needs, [id(20), id(30)]);
    let order: Vec<_> = head.parts.iter().map(|p| (p.level, p.kind)).collect();
    assert_eq!(order, [(0, PartKind::Vertices), (0, PartKind::Indices), (1, PartKind::Vertices)]);
    for part in &head.parts {
        assert_eq!(part.offset % ALIGN, 0);
        assert!(part.holds(&file[part.offset as usize..][..part.length as usize]));
    }
    assert_eq!(file.len() as u64 % ALIGN, 0);
    // The first block is all that is needed to know what a file is.
    assert_eq!(Header::read(&file[..ALIGN as usize], file.len() as u64).unwrap(), head);
    // The same input gives the same bytes.
    assert_eq!(file, mesh());
}

#[test]
fn damage_is_found_and_nothing_panics() {
    let file = mesh();
    let size = file.len() as u64;
    let code = |bytes: &[u8], size: u64| Header::read(bytes, size).unwrap_err().code();
    // Any byte of the head changed.
    for at in 0..ALIGN as usize {
        let mut damaged = file.clone();
        damaged[at] ^= 0x41;
        assert!(Header::read(&damaged, size).is_err(), "byte {at}");
    }
    // Cut short, in the head and after it.
    assert_eq!(code(&file[..100], size), "asset.bad_file");
    assert_eq!(code(&file[..ALIGN as usize], size - 1), "asset.bad_file");
    assert_eq!(code(b"glTF", 4), "asset.bad_file");
    let mut newer = file.clone();
    newer[8] = 2;
    assert_eq!(code(&newer, size), "asset.other_format");
    // A part's own damage is found by its checksum.
    let head = Header::read(&file, size).unwrap();
    let part = head.parts[2];
    let mut bytes = file[part.offset as usize..][..part.length as usize].to_vec();
    bytes[77] ^= 1;
    assert!(!part.holds(&bytes));
}

#[test]
fn what_makes_no_sense_is_not_written() {
    let flat = [0.0; 6];
    assert!(write(Kind::Mesh, id(1), [0; 32], flat, &[id(1)], &[]).is_err());
    assert!(write(Kind::Mesh, id(1), [0; 32], [1.0, 0.0, 0.0, -1.0, 0.0, 0.0], &[], &[]).is_err());
    assert!(write(Kind::Mesh, id(1), [0; 32], [f32::NAN; 6], &[], &[]).is_err());
}

#[test]
fn names_outlive_moves_and_refuse_what_is_no_name() {
    let moved: AssetRef = "vehicles/sedan#000000000000002a".parse().unwrap();
    assert_eq!(moved.id, Some(id(42)));
    assert_eq!(moved.to_string(), "vehicles/sedan#000000000000002a");
    for odd in ["", "/x", "x/", "a//b", "../secrets", "a\\b", "Cars/Sedan", "x#12", "x#0000000000000000"] {
        assert_eq!(odd.parse::<AssetRef>().unwrap_err().code(), "asset.bad_name", "{odd}");
    }
}
