/// Errors from reading targets or applying the transposition.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum TransposeError {
    /// A percentage or temperature target does not parse as a number. The
    /// dialog raises here, while bad time targets are ignored.
    #[error("{field} '{text}' is not a number")]
    InvalidNumber {
        /// Which field held the text.
        field: &'static str,
        /// The text as entered.
        text: String,
    },
    /// An event index does not point at a sample of the profile.
    #[error("event index {index} is not a sample of the profile")]
    EventOutOfRange {
        /// The index taken from `timeindex`.
        index: i64,
    },
}
