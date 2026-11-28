/// **A point a case controls inside a merge**, between the moment the merge reads the
/// claims State for the number it makes and the moment it writes the claim that
/// carries it. The first merge to reach it says so and waits to be released; a later
/// one passes. A case that wants to know whether a second merge can read the State
/// while the first is between its read and its write holds the first here and looks
/// at [`entries`](Self::entries).
#[derive(Default)]
pub struct MergePause {
    /// Said once, by the first merge to reach the point.
    pub entered: tokio::sync::Notify,
    /// Wakes the merge held at the point.
    pub release: tokio::sync::Notify,
    /// How many merges have reached the point.
    pub entries: std::sync::atomic::AtomicUsize,
}
