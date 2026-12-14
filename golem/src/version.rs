//! Supported game versions and their packet id tables.
pub use crate::version_gen::*;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
#[repr(u8)]
pub enum Version {
    /// 26.1, 26.1.1, 26.1.2 (protocol 775)
    V26_1 = 0,
    /// 26.2 (protocol 776)
    V26_2 = 1,
    /// 26.3 (protocol 777)
    V26_3 = 2,
}

impl Version {
    pub const ALL: [Version; 3] = [Version::V26_1, Version::V26_2, Version::V26_3];
    #[inline]
    pub fn idx(self) -> usize {
        self as usize
    }
    #[inline]
    pub fn protocol(self) -> i32 {
        PROTOCOL_VERSIONS[self as usize]
    }
    pub fn name(self) -> &'static str {
        VERSION_NAMES[self as usize]
    }
    pub fn from_protocol(p: i32) -> Option<Version> {
        Version::ALL.into_iter().find(|v| v.protocol() == p)
    }
    pub fn parse(s: &str) -> Option<Version> {
        match s {
            "26.1" | "26.1.1" | "26.1.2" => Some(Version::V26_1),
            "26.2" => Some(Version::V26_2),
            "26.3" => Some(Version::V26_3),
            _ => None,
        }
    }
}
