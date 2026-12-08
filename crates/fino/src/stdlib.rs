//! Sources shipped with the runner and the Rust library.

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub(crate) enum Module {
    Fs,
    FsTypes,
}

impl Module {
    pub(crate) fn named(spec: &str) -> Option<Self> {
        match spec {
            "@fino/fs" => Some(Self::Fs),
            "@fino/fs-types" => Some(Self::FsTypes),
            _ => None,
        }
    }

    pub(crate) fn path(self) -> &'static str {
        match self {
            Self::Fs => "@fino/fs.clj",
            Self::FsTypes => "@fino/fs-types.luau",
        }
    }

    pub(crate) fn source(self) -> &'static str {
        match self {
            Self::Fs => include_str!("../stdlib/fs.clj"),
            Self::FsTypes => include_str!("../stdlib/fs-types.luau"),
        }
    }
}
