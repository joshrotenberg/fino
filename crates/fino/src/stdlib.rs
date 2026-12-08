//! Sources shipped with the runner and the Rust library.

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub(crate) enum Module {
    Fs,
    FsTypes,
    Path,
    PathTypes,
}

impl Module {
    pub(crate) fn named(spec: &str) -> Option<Self> {
        match spec {
            "@fino/fs" => Some(Self::Fs),
            "@fino/fs-types" => Some(Self::FsTypes),
            "@fino/path" => Some(Self::Path),
            "@fino/path-types" => Some(Self::PathTypes),
            _ => None,
        }
    }

    pub(crate) fn path(self) -> &'static str {
        match self {
            Self::Fs => "@fino/fs.clj",
            Self::FsTypes => "@fino/fs-types.luau",
            Self::Path => "@fino/path.clj",
            Self::PathTypes => "@fino/path-types.luau",
        }
    }

    pub(crate) fn source(self) -> &'static str {
        match self {
            Self::Fs => include_str!("../stdlib/fs.clj"),
            Self::FsTypes => include_str!("../stdlib/fs-types.luau"),
            Self::Path => include_str!("../stdlib/path.clj"),
            Self::PathTypes => include_str!("../stdlib/path-types.luau"),
        }
    }
}
