//! Excel-style error codes and the compile-time error type.

use std::fmt;

/// Excel error codes, numbered like `ERROR.TYPE`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, PartialOrd, Ord)]
pub enum ErrorCode {
    Null = 1,
    Div0 = 2,
    Value = 3,
    Ref = 4,
    Name = 5,
    Num = 6,
    Na = 7,
    GettingData = 8,
    Spill = 9,
    Calc = 14,
}

impl ErrorCode {
    pub const ALL: [ErrorCode; 10] = [
        ErrorCode::Null,
        ErrorCode::Div0,
        ErrorCode::Value,
        ErrorCode::Ref,
        ErrorCode::Name,
        ErrorCode::Num,
        ErrorCode::Na,
        ErrorCode::GettingData,
        ErrorCode::Spill,
        ErrorCode::Calc,
    ];

    /// `ERROR.TYPE` number (also the value stored in `"<col>$err"`).
    pub fn code(self) -> u8 {
        self as u8
    }

    /// Excel literal, e.g. `#DIV/0!`.
    pub fn literal(self) -> &'static str {
        match self {
            ErrorCode::Null => "#NULL!",
            ErrorCode::Div0 => "#DIV/0!",
            ErrorCode::Value => "#VALUE!",
            ErrorCode::Ref => "#REF!",
            ErrorCode::Name => "#NAME?",
            ErrorCode::Num => "#NUM!",
            ErrorCode::Na => "#N/A",
            ErrorCode::GettingData => "#GETTING_DATA",
            ErrorCode::Spill => "#SPILL!",
            ErrorCode::Calc => "#CALC!",
        }
    }

    pub fn from_literal(s: &str) -> Option<ErrorCode> {
        let up = s.to_ascii_uppercase();
        ErrorCode::ALL.iter().copied().find(|c| c.literal() == up)
    }

    pub fn from_code(n: u8) -> Option<ErrorCode> {
        ErrorCode::ALL.iter().copied().find(|c| c.code() == n)
    }

    /// Bit in an error mask.
    pub fn bit(self) -> u16 {
        1u16 << (self as u8)
    }
}

impl fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.literal())
    }
}

/// Byte span in the formula source.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

impl Span {
    pub fn new(start: usize, end: usize) -> Self {
        Span { start, end }
    }
    pub fn join(self, other: Span) -> Span {
        Span::new(self.start.min(other.start), self.end.max(other.end))
    }
}

/// A formula that cannot be compiled.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
#[error("{code} {message} (at {}..{})", span.start, span.end)]
pub struct FormulaError {
    pub code: ErrorCode,
    pub message: String,
    pub span: Span,
}

impl FormulaError {
    pub fn new(code: ErrorCode, message: impl Into<String>, span: Span) -> Self {
        FormulaError {
            code,
            message: message.into(),
            span,
        }
    }
}

pub type Result<T> = std::result::Result<T, FormulaError>;

/// Levenshtein edit distance (case-insensitive), used for "did you mean" hints.
pub fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.to_lowercase().chars().collect();
    let b: Vec<char> = b.to_lowercase().chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut cur = vec![i + 1];
        for (j, cb) in b.iter().enumerate() {
            let sub = prev[j] + usize::from(ca != cb);
            cur.push(sub.min(prev[j + 1] + 1).min(cur[j] + 1));
        }
        prev = cur;
    }
    prev[b.len()]
}

/// Closest candidate to `name` within a distance that scales with its length.
pub fn closest<'a>(name: &str, candidates: impl IntoIterator<Item = &'a str>) -> Option<&'a str> {
    let max = (name.chars().count() / 3).clamp(1, 3);
    candidates
        .into_iter()
        .map(|c| (edit_distance(name, c), c))
        .filter(|(d, _)| *d <= max)
        .min_by_key(|(d, _)| *d)
        .map(|(_, c)| c)
}
