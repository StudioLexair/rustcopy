//! Verification levels, shared by the plan, the engine and the command line.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verify {
    /// Trust the write.
    None,
    /// After the copy, compare size and modification time with the source.
    Quick,
    /// After the copy, read the destination back and compare it with the source byte by byte.
    Full,
}

impl Verify {
    pub fn word(self) -> &'static str {
        match self {
            Verify::None => "none",
            Verify::Quick => "quick",
            Verify::Full => "full",
        }
    }
}
