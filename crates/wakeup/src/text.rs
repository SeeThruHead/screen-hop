use serde::{Deserialize, Serialize};

pub const MAX_CHARS: usize = 1000;
pub const MAX_LINES: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum WakeTextError {
    #[error("a wake-up needs some text")]
    Empty,
    #[error("a wake-up is at most {MAX_CHARS} characters; this one has {0}")]
    TooLong(usize),
    #[error("a wake-up is at most {MAX_LINES} lines; this one has {0}")]
    TooManyLines(usize),
    #[error("a wake-up is plain text; character U+{0:04X} is not allowed")]
    NotPlainText(u32),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct WakeText(String);

impl WakeText {
    pub fn parse(text: &str) -> Result<WakeText, WakeTextError> {
        if text.trim().is_empty() {
            return Err(WakeTextError::Empty);
        }
        let length = text.chars().count();
        if length > MAX_CHARS {
            return Err(WakeTextError::TooLong(length));
        }
        let lines = text.split('\n').count();
        if lines > MAX_LINES {
            return Err(WakeTextError::TooManyLines(lines));
        }
        match text.chars().find(|c| !is_plain(*c)) {
            Some(c) => Err(WakeTextError::NotPlainText(u32::from(c))),
            None => Ok(WakeText(text.to_owned())),
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

fn is_plain(c: char) -> bool {
    if c == '\n' {
        return true;
    }
    !(c.is_control() || is_invisible_format(c))
}

fn is_invisible_format(c: char) -> bool {
    matches!(
        c,
        '\u{061C}'
            | '\u{200B}'..='\u{200F}'
            | '\u{2028}'..='\u{202E}'
            | '\u{2060}'..='\u{2069}'
            | '\u{FEFF}'
            | '\u{FFF9}'..='\u{FFFB}'
    )
}

impl TryFrom<String> for WakeText {
    type Error = WakeTextError;
    fn try_from(text: String) -> Result<Self, Self::Error> {
        WakeText::parse(&text)
    }
}

impl From<WakeText> for String {
    fn from(text: WakeText) -> Self {
        text.0
    }
}

impl std::fmt::Display for WakeText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
