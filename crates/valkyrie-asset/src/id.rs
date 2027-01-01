//! How an asset is named.

use std::fmt;
use std::str::FromStr;
use valkyrie_core::{Error, Hasher64, Result};

/// The name of an asset that stays when its file is renamed or moved. It is made once, when the
/// source is first imported, and kept beside the source from then on. Never 0.
///
/// ```
/// let id: valkyrie_asset::AssetId = "3f2a91c07be4d815".parse()?;
/// assert_eq!(id.to_string(), "3f2a91c07be4d815");
/// # Ok::<(), valkyrie_core::Error>(())
/// ```
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct AssetId(u64);

impl AssetId {
    /// From its number; none for 0.
    ///
    /// ```
    /// assert!(valkyrie_asset::AssetId::new(0).is_none());
    /// ```
    pub fn new(number: u64) -> Option<AssetId> {
        (number != 0).then_some(AssetId(number))
    }

    /// The ID for a source imported for the first time: from the name it then has and its bytes,
    /// so that importing the same folder twice gives the same IDs without any randomness.
    ///
    /// ```
    /// use valkyrie_asset::AssetId;
    ///
    /// assert_eq!(AssetId::first("cars/sedan", b"mesh"), AssetId::first("cars/sedan", b"mesh"));
    /// assert_ne!(AssetId::first("cars/sedan", b"mesh"), AssetId::first("cars/coupe", b"mesh"));
    /// ```
    pub fn first(name: &str, source: &[u8]) -> AssetId {
        let mut hash = Hasher64::new();
        // The length keeps ("ab", "c") apart from ("a", "bc").
        hash.write_u64(name.len() as u64);
        hash.write_bytes(name.as_bytes());
        hash.write_bytes(source);
        AssetId(hash.finish().max(1))
    }

    /// Its number.
    ///
    /// ```
    /// assert_eq!(valkyrie_asset::AssetId::new(7).unwrap().get(), 7);
    /// ```
    pub fn get(self) -> u64 {
        self.0
    }
}

impl fmt::Display for AssetId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:016x}", self.0)
    }
}

impl FromStr for AssetId {
    type Err = Error;

    fn from_str(text: &str) -> Result<AssetId> {
        let hex = text.len() == 16 && text.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
        let number = hex.then(|| u64::from_str_radix(text, 16).ok()).flatten().and_then(AssetId::new);
        number.ok_or_else(|| {
            let message = format!("`{text}` is not an asset ID");
            Error::new("asset.bad_name", message, "an ID is 16 small hex digits, not all 0")
        })
    }
}

/// An asset as a scene names it: `cars/sedan#3f2a91c07be4d815`. The ID decides which asset it is;
/// the name is for whoever reads the file, and is brought up to date when the scene is saved. A
/// name without an ID is looked up by the name.
///
/// ```
/// let sedan: valkyrie_asset::AssetRef = "cars/sedan#3f2a91c07be4d815".parse()?;
/// assert_eq!((sedan.name.as_str(), sedan.to_string().len()), ("cars/sedan", 27));
/// assert_eq!("cars/sedan".parse::<valkyrie_asset::AssetRef>()?.id, None);
/// # Ok::<(), valkyrie_core::Error>(())
/// ```
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct AssetRef {
    /// Where its source lies under the game's asset folder, without the ending: parts of small
    /// letters, digits, `_` and `-`, with `/` between.
    pub name: String,
    /// Which asset, when known.
    pub id: Option<AssetId>,
}

impl fmt::Display for AssetRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.id {
            Some(id) => write!(f, "{}#{id}", self.name),
            None => f.write_str(&self.name),
        }
    }
}

impl FromStr for AssetRef {
    type Err = Error;

    fn from_str(text: &str) -> Result<AssetRef> {
        let (name, id) = match text.split_once('#') {
            Some((name, id)) => (name, Some(id.parse()?)),
            None => (text, None),
        };
        let letter = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-';
        if !name.split('/').all(|part| !part.is_empty() && part.bytes().all(letter)) {
            let message = format!("`{text}` does not name an asset");
            let fix = "write it as cars/sedan: small letters, digits, _ and -, with / between";
            return Err(Error::new("asset.bad_name", message, fix));
        }
        Ok(AssetRef { name: name.into(), id })
    }
}
