//! The `.vasset` file.
//!
//! All numbers are little-endian. The head takes whole blocks of [`ALIGN`] bytes:
//!
//! | At | Bytes | What |
//! |---|---|---|
//! | 0 | 8 | `VASSET`, then bytes 26 and 10, which a text copy would break |
//! | 8 | 4 | format version |
//! | 12 | 4 | bytes of the head, a multiple of 4,096 |
//! | 16 | 4 | kind |
//! | 20 | 4 | how many assets this one needs |
//! | 24 | 4 | how many parts it has |
//! | 28 | 4 | 0 |
//! | 32 | 8 | ID |
//! | 40 | 8 | bytes of the whole file |
//! | 48 | 32 | cook key: a hash of the sources, settings and importer, to skip what has not changed |
//! | 80 | 24 | bounds: least x, y, z, then most, in m |
//! | 104 | 8 | checksum of the head, taken with these 8 bytes 0 |
//! | 112 | 8 each | the needed assets' IDs, in order |
//! | then | 32 each | the parts: kind (2), level (2), 0 (4), place (8), length (8), checksum (8) |
//!
//! The parts follow, each at a multiple of 4,096, the coarsest level first. Checksums are the
//! engine's [`Hasher64`](valkyrie_core::Hasher64): they find damage, not tampering.

use crate::AssetId;
use valkyrie_core::{Error, Hasher64, Result};

/// Every part and the head start at, and the head fills, a multiple of this many bytes.
pub const ALIGN: u64 = 4096;
/// The version of the format this build writes, and the only one it reads.
pub const FORMAT_VERSION: u32 = 1;
/// The most bytes a head may take.
pub const HEAD_LIMIT: u64 = 1 << 20;

const MAGIC: [u8; 8] = *b"VASSET\x1a\n";
const FIXED: usize = 112;
const PART: usize = 32;
const SUM_AT: usize = 104;

/// What an asset is.
///
/// ```
/// assert_eq!(valkyrie_asset::Kind::Mesh as u32, 1);
/// ```
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Kind {
    /// Triangles cut into clusters, at several levels of detail.
    Mesh = 1,
    /// A picture in a form the card reads, with its smaller sizes.
    Texture = 2,
    /// How a surface looks: numbers, and the textures it needs.
    Material = 3,
    /// Boxes, capsules, convex pieces or, for the fixed world, triangles, for physics.
    Collision = 4,
    /// Bones and how they hang together.
    Skeleton = 5,
    /// How bones move over time.
    Clip = 6,
}

impl Kind {
    const ALL: [Kind; 6] = [Kind::Mesh, Kind::Texture, Kind::Material, Kind::Collision, Kind::Skeleton, Kind::Clip];
}

/// What a part of a file holds.
///
/// ```
/// assert_eq!(valkyrie_asset::PartKind::Vertices as u16, 1);
/// ```
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum PartKind {
    /// Vertices, as the card reads them.
    Vertices = 1,
    /// Corners of triangles.
    Indices = 2,
    /// Which triangles belong together, and where they are.
    Clusters = 3,
    /// The texels of one size of a texture.
    Texels = 4,
    /// Collision shapes.
    Shapes = 5,
    /// Named numbers: a material, a skeleton or a clip.
    Table = 6,
}

impl PartKind {
    const ALL: [PartKind; 6] = [
        PartKind::Vertices,
        PartKind::Indices,
        PartKind::Clusters,
        PartKind::Texels,
        PartKind::Shapes,
        PartKind::Table,
    ];
}

/// One part, as the head lists it.
///
/// ```
/// use valkyrie_asset::{Part, PartKind};
///
/// let part = Part { kind: PartKind::Texels, level: 0, offset: 4096, length: 8, checksum: 0 };
/// assert!(!part.holds(b"12345678"));
/// ```
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Part {
    /// What it holds.
    pub kind: PartKind,
    /// Which level of detail, from 0, the coarsest.
    pub level: u16,
    /// Where it starts in the file, in bytes: a multiple of [`ALIGN`].
    pub offset: u64,
    /// Its length in bytes, without what fills the file up to the next part.
    pub length: u64,
    /// Of its bytes.
    pub checksum: u64,
}

impl Part {
    /// Whether these are its bytes, undamaged.
    ///
    /// ```
    /// use valkyrie_asset::{Kind, PartData, PartKind, write};
    ///
    /// let data = PartData { kind: PartKind::Table, level: 0, bytes: b"rough=1" };
    /// let file = write(Kind::Material, "1111111111111111".parse()?, [0; 32], [0.0; 6], &[], &[data])?;
    /// let head = valkyrie_asset::Header::read(&file, file.len() as u64)?;
    /// let part = head.parts[0];
    /// assert!(part.holds(&file[part.offset as usize..][..part.length as usize]));
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    pub fn holds(&self, bytes: &[u8]) -> bool {
        bytes.len() as u64 == self.length && checksum(bytes) == self.checksum
    }
}

/// A part to be written.
///
/// ```
/// let part = valkyrie_asset::PartData { kind: valkyrie_asset::PartKind::Texels, level: 1, bytes: &[0; 16] };
/// assert_eq!(part.bytes.len(), 16);
/// ```
#[derive(Clone, Copy, Debug)]
pub struct PartData<'a> {
    /// What it holds.
    pub kind: PartKind,
    /// Which level of detail, from 0, the coarsest.
    pub level: u16,
    /// Its bytes.
    pub bytes: &'a [u8],
}

/// What the head of a file says.
///
/// ```
/// use valkyrie_asset::{Header, Kind, write};
///
/// let file = write(Kind::Mesh, "1111111111111111".parse()?, [7; 32], [-1.0, 0.0, -2.0, 1.0, 1.5, 2.0], &[], &[])?;
/// let head = Header::read(&file, file.len() as u64)?;
/// assert_eq!((head.kind, head.bounds[4], head.parts.len()), (Kind::Mesh, 1.5, 0));
/// # Ok::<(), valkyrie_core::Error>(())
/// ```
#[derive(Clone, PartialEq, Debug)]
pub struct Header {
    /// What the asset is.
    pub kind: Kind,
    /// Which asset.
    pub id: AssetId,
    /// A hash of what it was cooked from.
    pub key: [u8; 32],
    /// The box around it, least x, y, z then most, in m: what is drawn as its stand-in until it
    /// has arrived. All 0 for what has no place.
    pub bounds: [f32; 6],
    /// The assets it cannot do without, in order, each once.
    pub needs: Vec<AssetId>,
    /// Its parts, the coarsest level first and in the order they lie in the file.
    pub parts: Vec<Part>,
}

fn checksum(bytes: &[u8]) -> u64 {
    let mut hash = Hasher64::new();
    hash.write_u64(bytes.len() as u64);
    hash.write_bytes(bytes);
    hash.finish()
}

fn bad(message: impl Into<String>) -> Error {
    Error::new("asset.bad_file", message, "cook the asset again with `valk cook`")
}

fn up(length: u64) -> u64 {
    length.div_ceil(ALIGN) * ALIGN
}

/// The bytes of a `.vasset` file. Parts are laid out by level, then kind, then the order given,
/// and the needed assets by ID, so that the same input gives the same bytes.
///
/// Fails when an asset needs itself, when a bound is not a number or lies the wrong way round, or
/// when the head would pass [`HEAD_LIMIT`].
///
/// ```
/// use valkyrie_asset::{ALIGN, Kind, PartData, PartKind, write};
///
/// let texels = PartData { kind: PartKind::Texels, level: 0, bytes: &[255; 64] };
/// let file = write(Kind::Texture, "1111111111111111".parse()?, [0; 32], [0.0; 6], &[], &[texels])?;
/// assert_eq!(file.len() as u64, 2 * ALIGN);
/// # Ok::<(), valkyrie_core::Error>(())
/// ```
pub fn write(
    kind: Kind,
    id: AssetId,
    key: [u8; 32],
    bounds: [f32; 6],
    needs: &[AssetId],
    parts: &[PartData<'_>],
) -> Result<Vec<u8>> {
    let mut needs = needs.to_vec();
    needs.sort_unstable();
    needs.dedup();
    if needs.contains(&id) {
        return Err(bad(format!("asset {id} needs itself")));
    }
    check_bounds(&bounds)?;
    let mut ordered: Vec<&PartData<'_>> = parts.iter().collect();
    ordered.sort_by_key(|p| (p.level, p.kind));
    let head = up((FIXED + needs.len() * 8 + ordered.len() * PART) as u64);
    if head > HEAD_LIMIT {
        return Err(bad("an asset with this many parts and needs has too large a head"));
    }
    let mut at = head;
    let listed: Vec<Part> = ordered
        .iter()
        .map(|p| {
            let offset = at;
            at += up(p.bytes.len() as u64);
            Part { kind: p.kind, level: p.level, offset, length: p.bytes.len() as u64, checksum: checksum(p.bytes) }
        })
        .collect();

    let mut file = Vec::with_capacity(at as usize);
    file.extend_from_slice(&MAGIC);
    for word in [FORMAT_VERSION, head as u32, kind as u32, needs.len() as u32, listed.len() as u32, 0] {
        file.extend_from_slice(&word.to_le_bytes());
    }
    file.extend_from_slice(&id.get().to_le_bytes());
    file.extend_from_slice(&at.to_le_bytes());
    file.extend_from_slice(&key);
    bounds.iter().for_each(|v| file.extend_from_slice(&v.to_le_bytes()));
    file.extend_from_slice(&[0; 8]);
    needs.iter().for_each(|n| file.extend_from_slice(&n.get().to_le_bytes()));
    for part in &listed {
        file.extend_from_slice(&(part.kind as u16).to_le_bytes());
        file.extend_from_slice(&part.level.to_le_bytes());
        file.extend_from_slice(&[0; 4]);
        for long in [part.offset, part.length, part.checksum] {
            file.extend_from_slice(&long.to_le_bytes());
        }
    }
    file.resize(head as usize, 0);
    let sum = checksum(&file);
    file[SUM_AT..SUM_AT + 8].copy_from_slice(&sum.to_le_bytes());
    for (part, data) in listed.iter().zip(ordered) {
        file.resize(part.offset as usize, 0);
        file.extend_from_slice(data.bytes);
    }
    file.resize(at as usize, 0);
    Ok(file)
}

fn check_bounds(bounds: &[f32; 6]) -> Result<()> {
    let fine = bounds.iter().all(|v| v.is_finite()) && (0..3).all(|i| bounds[i] <= bounds[i + 3]);
    fine.then_some(()).ok_or_else(|| bad("the bounds are not a box"))
}

impl Header {
    /// How many bytes [`read`](Header::read) needs, from the first 16 of a file.
    ///
    /// ```
    /// use valkyrie_asset::{Header, Kind, write};
    ///
    /// let file = write(Kind::Clip, "1111111111111111".parse()?, [0; 32], [0.0; 6], &[], &[])?;
    /// assert_eq!(Header::head_bytes(&file)?, 4096);
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    pub fn head_bytes(start: &[u8]) -> Result<u64> {
        if start.len() < 16 || start[..8] != MAGIC {
            return Err(bad("this is not a .vasset file"));
        }
        let version = word(start, 8);
        if version != FORMAT_VERSION {
            let message = format!("the file has format {version}; this engine reads {FORMAT_VERSION}");
            return Err(Error::new(
                "asset.other_format",
                message,
                "cook the asset again with this engine's `valk cook`",
            ));
        }
        let head = u64::from(word(start, 12));
        if head == 0 || !head.is_multiple_of(ALIGN) || head > HEAD_LIMIT {
            return Err(bad(format!("a head of {head} bytes")));
        }
        Ok(head)
    }

    /// Reads a head from the start of a file of `file_bytes` bytes. `start` holds at least
    /// [`head_bytes`](Header::head_bytes) of it. Nothing in a damaged or hostile file makes this
    /// panic or take more memory than the head.
    ///
    /// ```
    /// assert!(valkyrie_asset::Header::read(b"not an asset", 12).is_err());
    /// ```
    pub fn read(start: &[u8], file_bytes: u64) -> Result<Header> {
        let head = Header::head_bytes(start)?;
        let Some(block) = start.get(..head as usize) else {
            return Err(bad("the file ends inside its head"));
        };
        let mut unsummed = block.to_vec();
        unsummed[SUM_AT..SUM_AT + 8].fill(0);
        if checksum(&unsummed) != long(block, SUM_AT) {
            return Err(bad("the head is damaged"));
        }
        let kind = word(block, 16);
        let kind = Kind::ALL.into_iter().find(|&k| k as u32 == kind).ok_or_else(|| bad(format!("kind {kind}")))?;
        let (need_count, part_count) = (word(block, 20) as usize, word(block, 24) as usize);
        let listed = need_count.checked_mul(8).zip(part_count.checked_mul(PART));
        if listed.and_then(|(n, p)| n.checked_add(p)).is_none_or(|used| used > block.len() - FIXED) {
            return Err(bad("the head lists more than it holds"));
        }
        let id = AssetId::new(long(block, 32)).ok_or_else(|| bad("the ID is 0"))?;
        if long(block, 40) != file_bytes {
            return Err(bad(format!("the file has {file_bytes} bytes; its head says {}", long(block, 40))));
        }
        let key = block[48..80].try_into().expect("32 bytes");
        let bounds: [f32; 6] = std::array::from_fn(|i| f32::from_bits(word(block, 80 + 4 * i)));
        check_bounds(&bounds)?;
        let mut needs = Vec::with_capacity(need_count);
        for i in 0..need_count {
            let need = AssetId::new(long(block, FIXED + 8 * i)).ok_or_else(|| bad("a needed ID is 0"))?;
            if need == id || needs.last().is_some_and(|&last| last >= need) {
                return Err(bad("the needed assets are out of order or name itself"));
            }
            needs.push(need);
        }
        let mut parts: Vec<Part> = Vec::with_capacity(part_count);
        let mut free_from = head;
        for i in 0..part_count {
            let row = &block[FIXED + 8 * need_count + PART * i..][..PART];
            let kind = u16::from_le_bytes([row[0], row[1]]);
            let kind = PartKind::ALL.into_iter().find(|&k| k as u16 == kind);
            let part = Part {
                kind: kind.ok_or_else(|| bad("a part of an unknown kind"))?,
                level: u16::from_le_bytes([row[2], row[3]]),
                offset: long(row, 8),
                length: long(row, 16),
                checksum: long(row, 24),
            };
            // Parts follow one another, so none can lie over another or over the head.
            let end = part.offset.checked_add(part.length).filter(|&end| end <= file_bytes);
            let after = parts.last().is_none_or(|last| last.level <= part.level);
            let Some(end) = end.filter(|_| part.offset.is_multiple_of(ALIGN) && part.offset >= free_from && after)
            else {
                return Err(bad("a part is not where a part may lie"));
            };
            free_from = end;
            parts.push(part);
        }
        Ok(Header { kind, id, key, bounds, needs, parts })
    }
}

fn word(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().expect("four bytes"))
}

fn long(bytes: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(bytes[at..at + 8].try_into().expect("eight bytes"))
}
