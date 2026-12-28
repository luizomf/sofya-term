//! What the system calls a folder or an argument, for JSON and for a shell. It may be no text at all, and then it's its
//! bytes.

use std::{
    ffi::{OsStr, OsString},
    os::unix::ffi::{OsStrExt as _, OsStringExt as _},
    path::PathBuf,
};

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// As one word for a shell, whichever it is: fish makes something of a backslash between quotes too, so none is there.
#[must_use]
pub fn quote(word: &OsStr) -> OsString {
    let mut quoted = vec![b'\''];
    for byte in word.as_bytes() {
        if b"'\\".contains(byte) { quoted.extend([b'\'', b'\\', *byte, b'\'']) } else { quoted.push(*byte) }
    }
    quoted.push(b'\'');
    OsString::from_vec(quoted)
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum Text {
    Plain(String),
    Bytes(Vec<u8>),
}

impl From<&OsStr> for Text {
    fn from(text: &OsStr) -> Self {
        text.to_str().map_or_else(|| Self::Bytes(text.as_bytes().into()), |text| Self::Plain(text.into()))
    }
}

impl From<Text> for OsString {
    fn from(text: Text) -> Self {
        match text {
            Text::Plain(text) => text.into(),
            Text::Bytes(bytes) => Self::from_vec(bytes),
        }
    }
}

pub mod path {
    use super::{Deserialize, Deserializer, OsString, PathBuf, Serialize as _, Serializer, Text};

    pub fn serialize<S: Serializer>(path: &Option<PathBuf>, to: S) -> Result<S::Ok, S::Error> {
        path.as_ref().map(|path| Text::from(path.as_os_str())).serialize(to)
    }

    pub fn deserialize<'from, D: Deserializer<'from>>(from: D) -> Result<Option<PathBuf>, D::Error> {
        Ok(Option::<Text>::deserialize(from)?.map(|path| OsString::from(path).into()))
    }
}

pub mod words {
    use super::{Deserialize, Deserializer, OsString, Serializer, Text};

    pub fn serialize<S: Serializer>(words: &[OsString], to: S) -> Result<S::Ok, S::Error> {
        to.collect_seq(words.iter().map(|word| Text::from(word.as_os_str())))
    }

    pub fn deserialize<'from, D: Deserializer<'from>>(from: D) -> Result<Vec<OsString>, D::Error> {
        Ok(Vec::<Text>::deserialize(from)?.into_iter().map(OsString::from).collect())
    }
}
